use std::process::Command;

use serde_json::{json, Value};

use crate::handlers::AppState;
use crate::ubus;

const SMS_DB_PATH: &str = "/etc_rw/ztembb/ztesms/sms_db/sms.db";

pub fn sms_list(_state: &AppState, body: &[u8]) -> (u16, Value) {
    let parsed: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => return (400, json!({"ok": false, "error": "invalid JSON"})),
    };
    let mut data = match ubus::call("zwrt_wms", "zte_libwms_get_sms_data", Some(&parsed.to_string())) {
        Ok(data) => data,
        Err(e) => return (503, json!({"ok": false, "error": e})),
    };
    // STD firmware encrypts number/content with a session key; a browser login replaces
    // that key, so one re-key + refetch covers the stale-key case.
    if let Err(first) = crate::sms_crypto::decrypt_messages(&mut data) {
        eprintln!("[sms] decrypt failed ({first}); re-keying");
        if let Err(e) = crate::sms_crypto::rekey() {
            return (503, json!({"ok": false, "error": format!("sms key: {e}")}));
        }
        data = match ubus::call("zwrt_wms", "zte_libwms_get_sms_data", Some(&parsed.to_string())) {
            Ok(data) => data,
            Err(e) => return (503, json!({"ok": false, "error": e})),
        };
        if let Err(e) = crate::sms_crypto::decrypt_messages(&mut data) {
            return (503, json!({"ok": false, "error": format!("sms decrypt: {e}")}));
        }
    }
    crate::sms_store::merge_into(&mut data, &parsed);
    (200, json!({"ok": true, "data": data}))
}

pub fn sms_capacity(_state: &AppState) -> (u16, Value) {
    match ubus::call("zwrt_wms", "zwrt_wms_get_wms_capacity", Some("{}")) {
        Ok(data) => (200, json!({"ok": true, "data": data})),
        Err(e) => (503, json!({"ok": false, "error": e})),
    }
}

pub fn sms_send(_state: &AppState, body: &[u8]) -> (u16, Value) {
    let parsed: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => return (400, json!({"ok": false, "error": "invalid JSON"})),
    };
    match send_request(parsed) {
        Ok(data) => (200, json!({"ok": true, "data": data})),
        Err(SendError::BadNumber) => (400, json!({"ok": false, "error": "invalid phone number"})),
        Err(SendError::Firmware(e)) => (503, json!({"ok": false, "error": e})),
    }
}

pub(crate) enum SendError {
    BadNumber,
    Firmware(String),
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SendError::BadNumber => f.write_str("invalid phone number"),
            SendError::Firmware(e) => f.write_str(e),
        }
    }
}

/// The firmware rejects anything but digits and a leading "+" ("Invalid argument"); numbers
/// picked from Contacts carry spaces, dashes, brackets and invisible direction marks.
/// Several recipients are separated by ";". None when no usable number is left.
pub(crate) fn clean_numbers(raw: &str) -> Option<String> {
    let cleaned: Vec<String> = raw
        .split([';', ','])
        .map(|n| {
            let n = n.trim();
            let plus = n.starts_with('+') || n.starts_with('\u{ff0b}');
            let digits: String = n.chars().filter(|c| c.is_ascii_digit()).collect();
            if plus { format!("+{digits}") } else { digits }
        })
        .filter(|n| n.trim_start_matches('+').len() >= 3)
        .collect();
    (!cleaned.is_empty()).then(|| cleaned.join(";"))
}

/// Sends one `zte_libwms_send_sms` request the way the firmware wants it: cleaned number(s),
/// then — only on firmware that uses field encryption — `number` and `message_body` encrypted
/// with a session key registered just before. Every sender in the agent goes through here
/// (the app's messages, SMS forwarding).
///
/// The STD_PL international firmware refuses a request whose fields are not AES-GCM-encrypted
/// with its current session key. Other variants (国行/B31) have no such scheme and expect the
/// plain factory format — number in the clear, `message_body` as UCS-2 hex, `encode_type`
/// set — and reject an encrypted payload; that is why a B31 can receive SMS (reads pass plain
/// hex through) but, before this, could not send. `field_encryption_available()` probes the
/// firmware once and picks the path; a send the firmware turns down is offered once more in
/// the other format, and the format it accepts is kept (also across reboots).
///
/// Every send leaves a line in the log: how many digits and characters, which format, and
/// what the firmware answered. Never the number or the text.
pub(crate) fn send_request(mut parsed: Value) -> Result<Value, SendError> {
    if let Some(raw) = parsed["number"].as_str() {
        parsed["number"] = Value::String(clean_numbers(raw).ok_or(SendError::BadNumber)?);
    }
    // For the log: who and how much, never the number itself or the text.
    let what = describe_send(&parsed);
    let encrypted = crate::sms_crypto::field_encryption_available();
    let first = match hand_to_firmware(&parsed, encrypted) {
        Ok(answer) => {
            eprintln!("[sms] send {what}, {}: firmware answered {}", format_name(encrypted), short_answer(&answer));
            log_send_result_later();
            return Ok(answer);
        }
        Err(e) => e,
    };
    eprintln!("[sms] send {what}, {}: firmware refused: {first}", format_name(encrypted));
    if !refused_before_sending(&first) {
        return Err(SendError::Firmware(first));
    }
    // The probe for field encryption is a guess from one firmware call. A Hong Kong unit
    // has the certificate call and still refused an encrypted send, so when the firmware
    // turns the message down, offer it once in the other format and keep what it accepts.
    match hand_to_firmware(&parsed, !encrypted) {
        Ok(answer) => {
            eprintln!("[sms] send {what}, {}: firmware answered {}", format_name(!encrypted), short_answer(&answer));
            crate::sms_crypto::set_field_encryption(!encrypted);
            log_send_result_later();
            Ok(answer)
        }
        Err(second) => {
            eprintln!("[sms] send {what}, {}: firmware refused as well: {second}", format_name(!encrypted));
            Err(SendError::Firmware(first))
        }
    }
}

fn format_name(encrypted: bool) -> &'static str {
    if encrypted { "encrypted fields" } else { "plain fields" }
}

/// One `zte_libwms_send_sms` call, with `number` and `message_body` encrypted under a session
/// key registered just before, or left as the app sent them.
fn hand_to_firmware(request: &Value, encrypted: bool) -> Result<Value, String> {
    let mut request = request.clone();
    if encrypted {
        // Register a fresh key right before sending so the firmware decrypts with the key we
        // encrypt with, even if a browser session changed it meanwhile.
        crate::sms_crypto::rekey().map_err(|e| format!("sms key: {e}"))?;
        crate::sms_crypto::encrypt_send_request(&mut request).map_err(|e| format!("sms encrypt: {e}"))?;
    }
    ubus::call("zwrt_wms", "zte_libwms_send_sms", Some(&request.to_string()))
}

/// True when a failed send certainly left the router without sending anything, so the same
/// message may be offered again in the other format. A call that timed out may still have
/// gone through: offering that one again could send the message twice.
pub(crate) fn refused_before_sending(error: &str) -> bool {
    let e = error.to_ascii_lowercase();
    !(e.contains("timed out") || e.contains("timeout") || e.contains("ubus exec") || e.contains("json parse"))
}

/// "to 1 number (11 digits, ends 08), 12 characters": enough to match a log line to a test
/// message without writing down who it went to or what it said.
pub(crate) fn describe_send(parsed: &Value) -> String {
    let numbers: Vec<&str> = parsed["number"].as_str().unwrap_or("").split(';').filter(|n| !n.is_empty()).collect();
    let who = match numbers.as_slice() {
        [] => "to no number".to_string(),
        [one] => {
            let digits: String = one.chars().filter(char::is_ascii_digit).collect();
            let tail = &digits[digits.len().saturating_sub(2)..];
            let plus = if one.starts_with('+') { ", with +" } else { "" };
            format!("to 1 number ({} digits{plus}, ends {tail})", digits.len())
        }
        many => format!("to {} numbers", many.len()),
    };
    // The body arrives as UCS-2 hex: four hex digits a character.
    let body = parsed["message_body"].as_str().unwrap_or("");
    format!("{who}, {} characters", body.len() / 4)
}

/// The firmware's answer on one line, cut short, with any long run of digits masked.
pub(crate) fn short_answer(answer: &Value) -> String {
    let text = answer.to_string();
    let mut out = String::new();
    let mut run = 0usize;
    for c in text.chars().take(200) {
        if c.is_ascii_digit() {
            run += 1;
            out.push(if run > 4 { '*' } else { c });
        } else {
            run = 0;
            out.push(c);
        }
    }
    out
}

/// The firmware answers the send call before the network has taken the message; the verdict
/// shows up later as the tag of the stored copy. Write that down too (id and tag only).
fn log_send_result_later() {
    let _ = crate::system::try_spawn_named("sms-send-result", || {
        std::thread::sleep(std::time::Duration::from_secs(20));
        // Every kind of message ("tags": 10), newest first; ids and tags are not encrypted, so
        // the list is read as it is.
        let list = crate::sms_forward::fetch_sms_both_stores(10, 0, 10, "order by id desc");
        match newest_outgoing(&list) {
            Some((id, tag)) => eprintln!(
                "[sms] 20 s after the send, the newest stored outgoing message is id {id} with tag {tag} (2 = sent, 3 = failed, 4 = draft)"
            ),
            None => eprintln!("[sms] 20 s after the send, no outgoing message is among the newest {} stored", list.len()),
        }
    });
}

/// (id, tag) of the newest message with an outgoing tag (2 and above) in a message list.
pub(crate) fn newest_outgoing(list: &[Value]) -> Option<(u64, u64)> {
    let number = |v: &Value| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()));
    list.iter()
        .filter_map(|m| Some((number(&m["id"])?, number(&m["tag"])?)))
        .filter(|(_, tag)| *tag >= 2)
        .max_by_key(|(id, _)| *id)
}

/// Delete one or more SMS by id.
///
/// Body shape (legacy ZTE format): `{"id": "3681;3682;"}` — semicolon-joined ids with trailing `;`.
///
/// Firmware bug: `zwrt_wms_delete_sms` works for NV-stored messages but silently returns
/// `{"result": 3}` without deleting SIM-stored rows. The daemon's listing reads from
/// `/etc_rw/ztembb/ztesms/sms_db/sms.db`, so we fall back to a direct SQLite DELETE for any
/// id that survived the ubus call.
pub fn sms_delete(_state: &AppState, body: &[u8]) -> (u16, Value) {
    let parsed: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => return (400, json!({"ok": false, "error": "invalid JSON"})),
    };
    let Some(field) = parsed.get("id").and_then(Value::as_str) else {
        return (400, json!({"ok": false, "error": "'id' must be a string"}));
    };
    delete_ids(field)
}

/// Deletes "id;id;…": archived messages from the archive, the rest from the modem.
pub fn delete_ids(field: &str) -> (u16, Value) {
    let ids = match parse_ids(Some(&json!(field))) {
        Ok(v) if !v.is_empty() => v,
        Ok(_) => return (400, json!({"ok": false, "error": "no ids in 'id' field"})),
        Err(e) => return (400, json!({"ok": false, "error": e})),
    };
    let (archived, ids): (Vec<i64>, Vec<i64>) = ids.into_iter().partition(|&id| crate::sms_store::is_archive_id(id));
    if !archived.is_empty() {
        if let Err(e) = crate::sms_store::delete(&archived) {
            return (503, json!({"ok": false, "error": e}));
        }
        if ids.is_empty() {
            return (200, json!({"ok": true, "deleted_via": "archive"}));
        }
    }
    let field: String = ids.iter().map(|id| format!("{id};")).collect();
    let ubus_result = ubus::call("zwrt_wms", "zwrt_wms_delete_sms", Some(&json!({"id": field}).to_string()));

    let survivors = match db_filter_existing(&ids) {
        Ok(v) => v,
        Err(e) => {
            return match ubus_result {
                Ok(data) => (200, json!({"ok": true, "data": data, "warning": format!("db check skipped: {e}")})),
                Err(ubus_err) => (503, json!({"ok": false, "error": format!("ubus: {ubus_err}; db: {e}")})),
            };
        }
    };

    if survivors.is_empty() {
        return (
            200,
            json!({"ok": true, "data": ubus_result.unwrap_or(Value::Null), "deleted_via": "ubus"}),
        );
    }

    match db_delete_ids(&survivors) {
        Ok(()) => (
            200,
            json!({"ok": true, "deleted_via": "sqlite", "ids": survivors}),
        ),
        Err(e) => (503, json!({"ok": false, "error": format!("sqlite delete failed: {e}")})),
    }
}

/// Parse the legacy ZTE id format (semicolon-joined with trailing `;`).
fn parse_ids(field: Option<&Value>) -> Result<Vec<i64>, String> {
    let raw = field.ok_or_else(|| "missing 'id' field".to_string())?;
    let s = raw.as_str().ok_or_else(|| "'id' must be a string".to_string())?;
    let mut out = Vec::new();
    for part in s.split(';') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let n: i64 = p
            .parse()
            .map_err(|_| format!("invalid id '{p}' (must be integer)"))?;
        out.push(n);
    }
    Ok(out)
}

/// Return the subset of `ids` still present in the WMS sms table.
fn db_filter_existing(ids: &[i64]) -> Result<Vec<i64>, String> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let in_clause = ids
        .iter()
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!("SELECT id FROM sms WHERE id IN ({in_clause});");
    let output = Command::new("/usr/bin/sqlite3")
        .args(["-cmd", ".timeout 2000", "-readonly", SMS_DB_PATH, &sql])
        .output()
        .map_err(|e| format!("spawn sqlite3: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let mut out = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let l = line.trim();
        if l.is_empty() {
            continue;
        }
        if let Ok(n) = l.parse::<i64>() {
            out.push(n);
        }
    }
    Ok(out)
}

/// Direct DELETE bypassing the broken ubus path.
fn db_delete_ids(ids: &[i64]) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    let in_clause = ids
        .iter()
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!("DELETE FROM sms WHERE id IN ({in_clause});");
    let output = Command::new("/usr/bin/sqlite3")
        .args(["-cmd", ".timeout 2000", SMS_DB_PATH, &sql])
        .output()
        .map_err(|e| format!("spawn sqlite3: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(())
}

pub fn sms_mark_read(_state: &AppState, body: &[u8]) -> (u16, Value) {
    let parsed: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => return (400, json!({"ok": false, "error": "invalid JSON"})),
    };
    let mut parsed = parsed;
    // Archived messages are always read; only the modem's own ids go to the firmware.
    if let Some(field) = parsed.get("id").and_then(Value::as_str).map(str::to_string) {
        let kept: String = field
            .split(';')
            .filter(|p| !p.trim().is_empty())
            .filter(|p| !p.trim().parse::<i64>().is_ok_and(crate::sms_store::is_archive_id))
            .map(|p| format!("{};", p.trim()))
            .collect();
        if kept.is_empty() {
            return (200, json!({"ok": true, "data": null}));
        }
        parsed["id"] = json!(kept);
    }
    match ubus::call("zwrt_wms", "zwrt_wms_modify_tag", Some(&parsed.to_string())) {
        Ok(data) => (200, json!({"ok": true, "data": data})),
        Err(e) => (503, json!({"ok": false, "error": e})),
    }
}

#[cfg(test)]
mod send_tests {
    use super::{clean_numbers, describe_send, newest_outgoing, refused_before_sending, short_answer};
    use serde_json::json;

    #[test]
    fn the_send_log_line_names_neither_the_number_nor_the_text() {
        let one = json!({"number": "+8613800001208", "message_body": "4F60597D00680069"});
        let line = describe_send(&one);
        assert_eq!(line, "to 1 number (13 digits, with +, ends 08), 4 characters");
        assert!(!line.contains("138000"));
        assert_eq!(describe_send(&json!({"number": "10086;10010", "message_body": ""})), "to 2 numbers, 0 characters");
        assert_eq!(describe_send(&json!({})), "to no number, 0 characters");
    }

    #[test]
    fn a_firmware_answer_is_cut_short_and_long_digit_runs_are_masked() {
        assert_eq!(short_answer(&json!({"result": "success"})), r#"{"result":"success"}"#);
        assert_eq!(short_answer(&json!({"n": "13800001208", "code": 3})), r#"{"code":3,"n":"1380*******"}"#);
        assert!(short_answer(&json!({"long": "x".repeat(500)})).chars().count() <= 200);
    }

    #[test]
    fn only_a_send_the_firmware_turned_down_is_offered_in_the_other_format() {
        assert!(refused_before_sending("ubus call zwrt_wms zte_libwms_send_sms failed: Command failed: Invalid argument"));
        assert!(refused_before_sending("ubus call zwrt_wms zte_libwms_send_sms failed: Command failed: Method not found"));
        assert!(refused_before_sending("sms key: ubus call zwrt_web web_crt_get failed: Command failed: Not found"));
        // No verdict from the firmware: the message may be on its way.
        assert!(!refused_before_sending("ubus call zwrt_wms zte_libwms_send_sms failed: Command failed: Request timed out"));
        assert!(!refused_before_sending("ubus JSON parse: expected value at line 1 column 1"));
        assert!(!refused_before_sending("ubus exec: No such file or directory"));
    }

    #[test]
    fn the_newest_outgoing_message_is_found_by_tag() {
        let list = [
            json!({"id": "41", "tag": "1"}),
            json!({"id": 40, "tag": 3}),
            json!({"id": "39", "tag": "2"}),
        ];
        assert_eq!(newest_outgoing(&list), Some((40, 3)));
        assert_eq!(newest_outgoing(&[json!({"id": 5, "tag": 0})]), None);
    }

    #[test]
    fn numbers_are_reduced_to_what_the_firmware_accepts() {
        assert_eq!(clean_numbers("+86 138-0000 0000").as_deref(), Some("+8613800000000"));
        assert_eq!(clean_numbers("(02) 9000 0000; 10086 ,").as_deref(), Some("0290000000;10086"));
        assert_eq!(clean_numbers("\u{ff0b}8613800000000").as_deref(), Some("+8613800000000"));
        // Direction marks around a number copied from Contacts.
        assert_eq!(clean_numbers("\u{202a}10086\u{202c}").as_deref(), Some("10086"));
        assert_eq!(clean_numbers(""), None);
        assert_eq!(clean_numbers("ab; +1"), None);
    }
}
