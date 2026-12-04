//! Menu 9: a read-only diagnostics report for "no internet" / "no calls" cases. The router
//! side (`openu60-device.sh diag`) only reads state and tries to reach the internet from the
//! router itself; nothing is changed. The report is saved on the computer to send in, and a
//! short reading of it is printed so that a photo of the window already says a lot.

use serde_json::Value;

use crate::adb::Adb;
use crate::{push_helper, ui, Res};

const END_MARK: &str = "===== end =====";

/// The text after the line that starts with `from`, up to the line that starts with `to`.
fn between<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
    let Some(start) = text.find(from) else { return "" };
    let rest = &text[start + from.len()..];
    let rest = rest.split_once('\n').map(|(_, r)| r).unwrap_or("");
    match rest.find(to) {
        Some(end) => &rest[..end],
        None => rest,
    }
}

/// The first JSON object in a piece of the report.
fn json_in(part: &str) -> Option<Value> {
    let start = part.find('{')?;
    let end = part.rfind('}')?;
    serde_json::from_str(part.get(start..=end)?).ok()
}

fn text_or_number(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "（没有这一项）".into(),
        other => other.to_string(),
    }
}

/// busybox ping: "2 packets transmitted, 2 packets received, 0% packet loss".
fn ping_ok(part: &str) -> Option<bool> {
    let line = part.lines().find(|l| l.contains("packets transmitted"))?;
    Some(!line.contains(" 0 packets received") && !line.contains(", 0 received"))
}

/// What the report says about the usual suspects, as lines for the terminal.
pub(crate) fn summary(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let cid1 = json_in(between(text, "--- cid 1", "--- cid 2"));
    match &cid1 {
        Some(v) => out.push(format!(
            "移动数据（固件读数）：enable={}，连接状态={}，网卡={}",
            text_or_number(&v["enable"]),
            text_or_number(&v["connect_status"]),
            text_or_number(&v["ipv4_dev_name"])
        )),
        None => out.push("移动数据（固件读数）：没有读到".into()),
    }
    let chain = between(text, "===== firewall", "--- filter (packet counters)");
    out.push(format!(
        "SIM 随行的「数据关闭时拦截蜂窝流量」：{}",
        if chain.contains("DROP") { "正在拦截" } else { "没有在拦截" }
    ));
    let reach = between(text, "===== reach the internet", "===== calls");
    let ping = ping_ok(between(reach, "--- ping 223.5.5.5", "--- ping 119.29.29.29"));
    out.push(format!(
        "路由器自己 ping 公网（223.5.5.5）：{}",
        match ping {
            Some(true) => "通",
            Some(false) => "不通",
            None => "没有结果",
        }
    ));
    let web = between(reach, "--- http://www.baidu.com", "--- http by address").trim().to_string();
    let web_ok = web.starts_with("http 2") || web.starts_with("http 3");
    out.push(format!("路由器自己打开网页（baidu）：{}", if web_ok { "能打开" } else { "打不开" }));
    let calls = json_in(between(text, "===== calls", "===== agent log"));
    let state = calls.as_ref().and_then(|v| v["data"]["modem"]["state"].as_str().map(str::to_string));
    out.push(format!(
        "通话锁（仅短信锁）：{}",
        match state.as_deref() {
            Some("locked") => "锁着（这会导致打不了电话，可用第 8 步解锁）",
            Some("unlocked") => "没有锁",
            Some(_) => "读到的值不认识",
            None => "没有读到",
        }
    ));
    out
}

pub fn collect(a: &Adb) -> Res {
    ui::info("正在收集诊断信息（1–2 分钟，只读取、不改动路由器，请不要拔线）……");
    push_helper(a)?;
    let o = a.helper("diag");
    if o.stdout.trim().is_empty() {
        return Err(format!("路由器没有返回任何内容：{}", o.stderr.trim()));
    }
    let complete = o.stdout.contains(END_MARK);
    let mut report = format!("OpenU60 诊断报告\n安装工具 {}\n\n", crate::VERSION);
    report.push_str(&o.stdout);
    if !o.stderr.trim().is_empty() {
        report.push_str("\n===== adb stderr =====\n");
        report.push_str(&o.stderr);
    }
    let dir = crate::backup::home().join("OpenU60-测试日志");
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建文件夹：{e}"))?;
    let file = dir.join(format!("诊断报告-{}.txt", crate::backup::stamp()));
    std::fs::write(&file, report).map_err(|e| format!("无法保存：{e}"))?;
    println!();
    for line in summary(&o.stdout) {
        println!("    {line}");
    }
    println!();
    if !complete {
        ui::warn("报告没有收集完整（中途断开了？）。已保存收到的部分，建议再做一次。");
    }
    ui::ok(&format!("已保存：{}", file.display()));
    ui::info("把这个文件发给作者。里面的 IMEI、卡号、手机号只保留前 5 位，没有 Wi-Fi 密码和短信内容。");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "OpenU60 diagnostics v1\n\
===== data sessions (cid 1-4): enable, connect_status, interface =====\n\
--- cid 1\n{\n\t\"enable\": 0,\n\t\"connect_status\": \"ipv4_ipv6_connected\",\n\t\"ipv4_dev_name\": \"rmnet_data0\"\n}\n\
--- cid 2\n{\n\t\"enable\": 0,\n\t\"connect_status\": \"disconnected\"\n}\n\
===== firewall: our chain, then filter / nat / mangle rules =====\n\
Chain openu60_data_off (2 references)\n pkts bytes target prot opt in out source destination\n  12 900 DROP all -- * rmnet_data0 0.0.0.0/0 0.0.0.0/0\n\
--- filter (packet counters)\nChain FORWARD (policy DROP 0 packets, 0 bytes)\n\
===== reach the internet from the router itself =====\n\
--- ping 223.5.5.5\n2 packets transmitted, 0 packets received, 100% packet loss\n\
--- ping 119.29.29.29\n2 packets transmitted, 0 packets received, 100% packet loss\n\
--- http://www.baidu.com\nhttp 000 in 8.001s from \n--- http by address (no DNS)\nhttp 000 in 8.0s\n\
===== calls: SMS-only lock values (read only) and IMS =====\n\
{\"ok\":true,\"data\":{\"enabled\":false,\"modem\":{\"state\":\"locked\",\"sms_only\":1}}}\n\
===== agent log (this run) =====\n[data-guard] mobile data is off\n===== end =====\n";

    #[test]
    fn reads_a_blocked_router() {
        let s = summary(SAMPLE);
        assert!(s[0].contains("enable=0") && s[0].contains("ipv4_ipv6_connected") && s[0].contains("rmnet_data0"), "{}", s[0]);
        assert!(s[1].ends_with("正在拦截"), "{}", s[1]);
        assert!(s[2].ends_with("不通"), "{}", s[2]);
        assert!(s[3].ends_with("打不开"), "{}", s[3]);
        assert!(s[4].contains("锁着"), "{}", s[4]);
    }

    #[test]
    fn reads_a_healthy_router() {
        let ok = SAMPLE
            .replace("\"enable\": 0,\n\t\"connect_status\": \"ipv4", "\"enable\": 1,\n\t\"connect_status\": \"ipv4")
            .replace("  12 900 DROP all -- * rmnet_data0 0.0.0.0/0 0.0.0.0/0\n", "")
            .replace("--- ping 223.5.5.5\n2 packets transmitted, 0 packets received, 100%", "--- ping 223.5.5.5\n2 packets transmitted, 2 packets received, 0%")
            .replace("http 000 in 8.001s from ", "http 200 in 0.210s from 110.242.68.4")
            .replace("\"state\":\"locked\"", "\"state\":\"unlocked\"");
        let s = summary(&ok);
        assert!(s[0].contains("enable=1"), "{}", s[0]);
        assert!(s[1].ends_with("没有在拦截"), "{}", s[1]);
        assert!(s[2].ends_with("：通"), "{}", s[2]);
        assert!(s[3].ends_with("能打开"), "{}", s[3]);
        assert!(s[4].ends_with("没有锁"), "{}", s[4]);
    }

    #[test]
    fn an_empty_report_says_so() {
        let s = summary("nothing useful");
        assert!(s[0].contains("没有读到"));
        assert!(s[2].ends_with("没有结果"));
        assert!(s[4].ends_with("没有读到"));
    }
}
