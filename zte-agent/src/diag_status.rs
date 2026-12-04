//! Consolidated diagnostics for the status + debug panels (iOS app and web-admin).
//!
//! `GET  /api/diag/status` returns one snapshot the panels render as a health
//! list: firmware variant, agent version, the SMS send format in use, live IMS
//! registration (drives calls), and whether the public DNS fallback is active
//! (drives client internet). `POST /api/diag/log` tails the agent log so the
//! debug panel can show `[ims]`/`[dns]`/`[mms]` lines without ADB.

use std::io::{Read, Seek, SeekFrom};

use serde_json::{json, Value};

use crate::handlers::AppState;

const LOG_PATH: &str = "/tmp/zte-agent.log";
/// Never read more than the last 256 KiB of the log into memory.
const LOG_TAIL_BYTES: u64 = 256 * 1024;

/// GET /api/diag/status — one health snapshot for the panels.
pub fn status(_state: &AppState) -> (u16, Value) {
    let mut data = crate::variant::snapshot();
    data["agent_version"] = json!(crate::update::version());

    // SMS send format: the STD (international) firmware encrypts the number/body
    // fields; HK/大陆 firmware takes them as the plain factory format.
    let enc = crate::sms_crypto::field_encryption_available();
    data["sms"] = json!({
        "encryption": if enc { "field" } else { "plain" },
        "label": if enc { "字段加密（国际版）" } else { "明文原厂格式" },
    });

    // Voice: incoming/outgoing calls only work once IMS is registered.
    data["ims"] = match crate::ims_guard::ims_registered() {
        Some(true) => json!({"registered": true, "label": "已注册"}),
        Some(false) => json!({"registered": false, "label": "未注册"}),
        None => json!({"registered": Value::Null, "label": "读取失败"}),
    };

    // Data: when the carrier resolver stops answering, dns_guard appends a public
    // fallback (tagged in resolv.conf); its presence means the carrier DNS failed.
    let dns_fallback = std::fs::read_to_string("/etc/resolv.conf")
        .map(|t| t.contains("# openu60 fallback"))
        .unwrap_or(false);
    data["dns"] = json!({
        "fallback_active": dns_fallback,
        "label": if dns_fallback { "已加公共备用 DNS" } else { "运营商 DNS" },
    });

    // Mobile data: what the firmware reads for the switch and whether our guard blocks.
    data["data_guard"] = crate::data_guard::status();

    // USB composition (best effort; the debug-mode switch is absent on locked firmware).
    if let Ok(usb) = crate::ubus::call("zwrt_bsp.usb", "list", Some("{}")) {
        data["usb"] = usb;
    }

    (200, json!({"ok": true, "data": data}))
}

/// POST /api/diag/log — body `{"lines": N, "filter": "substr"}` (both optional).
/// Returns the last N matching lines of the agent log.
pub fn log(_state: &AppState, body: &[u8]) -> (u16, Value) {
    let parsed: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let want = parsed["lines"].as_u64().unwrap_or(200).clamp(1, 2000) as usize;
    let filter = parsed["filter"].as_str().unwrap_or("").to_string();

    let text = match tail_bytes(LOG_PATH, LOG_TAIL_BYTES) {
        Ok(t) => t,
        Err(e) => return (503, json!({"ok": false, "error": format!("read log: {e}")})),
    };
    let mut lines: Vec<&str> = text.lines().collect();
    // The first line may be a partial line from the byte-level truncation; drop it.
    if text.as_bytes().first() != Some(&b'\n') && (text.len() as u64) >= LOG_TAIL_BYTES && !lines.is_empty() {
        lines.remove(0);
    }
    if !filter.is_empty() {
        lines.retain(|l| l.contains(&filter));
    }
    let start = lines.len().saturating_sub(want);
    let out: Vec<&str> = lines[start..].to_vec();
    (
        200,
        json!({"ok": true, "data": {"path": LOG_PATH, "lines": out, "filtered": !filter.is_empty()}}),
    )
}

/// Read at most the last `max` bytes of `path` as lossy UTF-8.
fn tail_bytes(path: &str, max: u64) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let from = len.saturating_sub(max);
    f.seek(SeekFrom::Start(from))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}
