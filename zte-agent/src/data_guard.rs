//! Keeps the router off mobile data after the owner switched mobile data off.
//!
//! On LTE the network sets up a default bearer when the SIM attaches, and the firmware puts
//! it on the internet profile (cid 1, `attach_cid_enable`), so cid 1 stays connected with a
//! fallback default route even with mobile data switched off (`enable` 0). The router's own
//! traffic (relay, push, DNS, time) then goes out over it whenever the Wi-Fi uplink drops,
//! which on a roaming SIM can start a daily roaming charge (2026-11-27, Alan's China Mobile
//! SIM: about 1.5 MB in a day with the switch off).
//!
//! So while the switch is off, everything leaving through cid 1's interface is dropped, in
//! the router's own traffic (OUTPUT) and in what it forwards for its clients (FORWARD). The
//! rules live in their own chain, so turning data on (or a change of interface) just
//! empties it. IMS and MMS run on other cids and interfaces; cid 1's interface is left alone
//! whenever another session uses it too.
//!
//! The firmware's `enable` alone is NOT enough to block on. A Hong Kong B04 unit reported
//! `enable` 0 with its data session up and in use (2026-12-04): the guard cut that router
//! off the internet and the firmware kept redialling. So the guard is armed only by the
//! owner: switching mobile data off through SIM Go (app, web panel, watch) arms it, and
//! switching it on there disarms it. Routers that ran the older guard are armed once, at
//! the first check, when the switch reads off and a Wi-Fi uplink is set up (the case the
//! guard was written for); every other router starts disarmed.

use std::process::Command;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};

use crate::ubus;

const CHAIN: &str = "openu60_data_off";
const CHECK_EVERY: Duration = Duration::from_secs(30);
/// Other sessions (IMS, MMS…) whose interfaces must never be blocked.
const OTHER_CIDS: [u8; 3] = [2, 3, 4];
/// `{"armed": bool}`: whether the owner switched mobile data off through SIM Go.
const FILE: &str = "/data/openu60/data_guard.json";
/// Written by wifi_uplink.sh; `mode=client` or `mode=repeater` while a Wi-Fi uplink is set up.
const UPLINK_MODE_FILE: &str = "/data/local/tmp/wifi_mode.conf";

/// The interface currently blocked, if any; the outer None until the first check, which
/// always writes the chain (rules left by an earlier run may no longer apply).
static BLOCKED: Mutex<Option<Option<String>>> = Mutex::new(None);
/// Armed or not; None until read from the file (or decided once for an older install).
static ARMED: Mutex<Option<bool>> = Mutex::new(None);
/// The firmware's last `enable` for cid 1: 0, 1, or -1 when it gave none.
static LAST_ENABLE: AtomicI64 = AtomicI64::new(-1);
/// Said once per run: the switch reads off but the guard is not armed.
static TOLD_UNARMED: Mutex<bool> = Mutex::new(false);

fn wwan(cid: u8) -> Result<Value, String> {
    ubus::call("zwrt_data", "get_wwaniface", Some(&format!(r#"{{"cid":{cid}}}"#)))
}

fn int(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

/// The session's interface while it is up.
fn dev(v: &Value) -> Option<String> {
    let status = v["connect_status"].as_str().unwrap_or("");
    if !status.ends_with("connected") || status.starts_with("dis") {
        return None;
    }
    ["ipv4_dev_name", "ipv6_dev_name"]
        .iter()
        .filter_map(|k| v[*k].as_str())
        .find(|d| !d.is_empty() && *d != "null")
        .map(String::from)
}

/// Which interface to block: cid 1's, when the guard is armed, the switch reads off and no
/// other session shares the interface.
pub fn target(armed: bool, enable: Option<i64>, cid1_dev: Option<String>, others: &[String]) -> Option<String> {
    let dev = cid1_dev?;
    (armed && enable == Some(0) && !others.contains(&dev)).then_some(dev)
}

/// For a router that has no saved choice yet (it ran the older guard, or is new): armed only
/// when the switch reads off and a Wi-Fi uplink is set up.
pub fn first_decision(enable: Option<i64>, uplink_mode: &str) -> bool {
    enable == Some(0) && matches!(uplink_mode, "client" | "repeater")
}

fn uplink_mode() -> String {
    std::fs::read_to_string(UPLINK_MODE_FILE)
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("mode=").map(|m| m.trim().to_string())))
        .unwrap_or_default()
}

fn load() -> Option<bool> {
    let v: Value = serde_json::from_slice(&std::fs::read(FILE).ok()?).ok()?;
    v["armed"].as_bool()
}

fn save(armed: bool) {
    let _ = std::fs::create_dir_all("/data/openu60");
    let tmp = format!("{FILE}.tmp");
    if std::fs::write(&tmp, json!({"armed": armed}).to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, FILE);
    }
}

/// Armed or not, deciding once (and saving it) for a router without a saved choice. That
/// one decision waits until cid 1 is up: early in a boot the data daemon can answer before
/// the switch is loaded, and a wrong "not armed" would be kept for good.
fn armed(enable: Option<i64>, cid1_up: bool) -> bool {
    let mut a = ARMED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(v) = *a {
        return v;
    }
    let saved = load();
    if saved.is_none() && !cid1_up {
        return false; // nothing to block yet either
    }
    let v = saved.unwrap_or_else(|| {
        let mode = uplink_mode();
        let v = first_decision(enable, &mode);
        save(v);
        eprintln!(
            "[data-guard] no saved choice: {} (data switch reads {}, Wi-Fi uplink mode {:?})",
            if v { "armed" } else { "not armed" },
            enable.map_or("nothing".to_string(), |e| e.to_string()),
            mode
        );
        v
    });
    *a = Some(v);
    v
}

/// The owner switched mobile data on or off through SIM Go (`PUT /api/modem/data`, cid 1).
pub fn note_user_switch(on: bool) {
    let mut a = ARMED.lock().unwrap_or_else(|e| e.into_inner());
    if *a != Some(!on) {
        *a = Some(!on);
        save(!on);
        eprintln!("[data-guard] mobile data switched {} in SIM Go: guard {}", if on { "on" } else { "off" }, if on { "disarmed" } else { "armed" });
    }
}

/// What a `PUT /api/modem/data` body asks of the main data switch: Some(on) for cid 1 (or no
/// cid) with an `enable`, None for anything else (another session, no `enable`).
pub fn user_switch_in(body: &Value) -> Option<bool> {
    if let Some(cid) = int(&body["cid"]) {
        if cid != 1 {
            return None;
        }
    }
    match int(&body["enable"])? {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn ipt(tool: &str, args: &[&str]) -> bool {
    Command::new(tool).args(args).output().map(|o| o.status.success()).unwrap_or(false)
}

fn apply(dev: Option<&str>) {
    for tool in ["iptables", "ip6tables"] {
        if !ipt(tool, &["-n", "-L", CHAIN]) {
            ipt(tool, &["-N", CHAIN]);
        }
        // The firmware rebuilds its firewall now and then; put the jumps back each time.
        for parent in ["OUTPUT", "FORWARD"] {
            if !ipt(tool, &["-C", parent, "-j", CHAIN]) {
                ipt(tool, &["-I", parent, "1", "-j", CHAIN]);
            }
        }
        match dev {
            Some(d) => {
                if !ipt(tool, &["-C", CHAIN, "-o", d, "-j", "DROP"]) {
                    ipt(tool, &["-F", CHAIN]);
                    ipt(tool, &["-A", CHAIN, "-o", d, "-j", "DROP"]);
                }
            }
            None => {
                ipt(tool, &["-F", CHAIN]);
            }
        }
    }
}

/// One check; also run shortly after the app changes the data switch.
pub fn check() {
    let Ok(v1) = wwan(1) else {
        return; // data daemon not answering: change nothing
    };
    let enable = int(&v1["enable"]);
    LAST_ENABLE.store(enable.unwrap_or(-1), Ordering::Relaxed);
    let cid1_dev = dev(&v1);
    let is_armed = armed(enable, cid1_dev.is_some());
    let others: Vec<String> = OTHER_CIDS.iter().filter_map(|c| wwan(*c).ok()).filter_map(|v| dev(&v)).collect();
    if !is_armed && enable == Some(0) && cid1_dev.is_some() {
        let mut told = TOLD_UNARMED.lock().unwrap_or_else(|e| e.into_inner());
        if !*told {
            *told = true;
            eprintln!("[data-guard] the firmware reads the data switch as off, but it was not switched off in SIM Go: not blocking");
        }
    }
    let want = target(is_armed, enable, cid1_dev, &others);
    let mut blocked = BLOCKED.lock().unwrap_or_else(|e| e.into_inner());
    if want.is_none() && *blocked == Some(None) {
        return; // nothing blocked and nothing to block: leave the firewall alone
    }
    apply(want.as_deref());
    if blocked.as_ref() != Some(&want) {
        match &want {
            Some(d) => eprintln!("[data-guard] mobile data was switched off in SIM Go: blocking traffic out of {d} (the LTE attach session)"),
            None => eprintln!("[data-guard] mobile data not blocked"),
        }
        *blocked = Some(want);
    }
}

/// After a change of the data switch: the data daemon applies it asynchronously.
pub fn check_soon() {
    let _ = crate::system::try_spawn_named("data-guard-now", || {
        std::thread::sleep(Duration::from_secs(3));
        check();
    });
}

/// For the diagnostics panels: what the firmware reads, whether the guard is armed and what
/// it blocks right now.
pub fn status() -> Value {
    let enable = match LAST_ENABLE.load(Ordering::Relaxed) {
        -1 => Value::Null,
        e => json!(e),
    };
    let armed = ARMED.lock().map(|a| *a).unwrap_or(None);
    let blocking = BLOCKED.lock().ok().and_then(|b| b.clone()).flatten();
    let label = match (&blocking, armed, &enable) {
        (Some(d), _, _) => format!("正在拦截蜂窝流量（{d}）：移动数据已在 SIM 随行里关闭"),
        (None, Some(true), _) => "已在 SIM 随行里关闭移动数据；现在没有可拦截的连接".to_string(),
        (None, _, e) if *e == json!(0) => "没有拦截（固件读到数据开关为关，但不是在 SIM 随行里关的）".to_string(),
        _ => "没有拦截".to_string(),
    };
    json!({"enable": enable, "armed": armed, "blocking": blocking, "label": label})
}

pub fn start() {
    crate::system::spawn_named("data-guard", || loop {
        check();
        std::thread::sleep(CHECK_EVERY);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn blocks_only_when_armed_with_the_switch_off_and_never_a_shared_interface() {
        let ims = vec!["rmnet_data1".to_string()];
        let d0 = || Some("rmnet_data0".to_string());
        assert_eq!(target(true, Some(0), d0(), &ims).as_deref(), Some("rmnet_data0"));
        assert_eq!(target(true, Some(1), d0(), &ims), None);
        assert_eq!(target(true, None, d0(), &ims), None);
        assert_eq!(target(true, Some(0), Some("rmnet_data1".into()), &ims), None);
        assert_eq!(target(true, Some(0), None, &ims), None);
    }

    /// The Hong Kong B04 case: `enable` 0 with the session up, nobody switched data off.
    #[test]
    fn a_switch_that_only_reads_off_blocks_nothing() {
        assert_eq!(target(false, Some(0), Some("rmnet_data0".into()), &[]), None);
    }

    #[test]
    fn an_older_install_is_armed_only_with_the_switch_off_and_a_wifi_uplink() {
        assert!(first_decision(Some(0), "client"));
        assert!(first_decision(Some(0), "repeater"));
        assert!(!first_decision(Some(0), "hotspot"));
        assert!(!first_decision(Some(0), ""));
        assert!(!first_decision(Some(1), "client"));
        assert!(!first_decision(None, "client"));
    }

    #[test]
    fn reads_the_main_switch_from_an_api_body() {
        assert_eq!(user_switch_in(&json!({"cid": 1, "enable": 0, "connect_status": "disconnected"})), Some(false));
        assert_eq!(user_switch_in(&json!({"cid": 1, "enable": 1})), Some(true));
        assert_eq!(user_switch_in(&json!({"enable": "0"})), Some(false));
        assert_eq!(user_switch_in(&json!({"cid": 4, "enable": 0})), None);
        assert_eq!(user_switch_in(&json!({"cid": 1, "roam_enable": 1})), None);
    }

    #[test]
    fn reads_the_interface_only_while_connected() {
        let up = json!({"connect_status": "ipv4_connected", "ipv4_dev_name": "rmnet_data0", "ipv6_dev_name": "null"});
        assert_eq!(dev(&up).as_deref(), Some("rmnet_data0"));
        let v6 = json!({"connect_status": "ipv6_connected", "ipv4_dev_name": "null", "ipv6_dev_name": "rmnet_data2"});
        assert_eq!(dev(&v6).as_deref(), Some("rmnet_data2"));
        assert_eq!(dev(&json!({"connect_status": "disconnected", "ipv4_dev_name": "rmnet_data0"})), None);
        assert_eq!(dev(&json!({"connect_status": "connecting", "ipv4_dev_name": "rmnet_data0"})), None);
    }
}
