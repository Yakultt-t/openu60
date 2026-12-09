//! What the screen shows, filled from zte-agent (or mock data in previews).

/// How the battery is drawn in the status bar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BatteryLook {
    /// On battery.
    Idle,
    /// Charging from a normal charger: blue.
    Charging,
    /// Charging from a weak source: amber.
    Slow,
    /// At the limit, running from the charger: blue with a shield.
    Bypass,
}

#[derive(Clone, Default)]
pub struct Status {
    pub hour: u32,
    pub minute: u32,
    pub month: u32,
    pub day: u32,
    pub weekday: u32, // 0 = Sunday
    pub carrier: String,
    pub net_type: String, // "4G", "5G", "无服务"
    pub band: String,     // "B3", "N78"
    pub bandwidth_mhz: f32,
    pub rsrp: f32,
    pub sinr: f32,
    pub bars: u8, // 0..=4
    pub roaming: bool,
    pub down_bps: f64,
    pub up_bps: f64,
    pub down_hist: Vec<f32>,
    pub up_hist: Vec<f32>,
    pub today_bytes: f64,
    pub month_bytes: f64,
    pub plan_bytes: Option<f64>,
    pub clients: u32,
    pub clients_band: String, // "5G" / "2.4G" / "混合"
    pub battery: u8,
    pub charging: bool,
    pub battery_hours: Option<f32>,
    pub memory_pct: f32,
    pub cpu_pct: f32,
    pub temp_c: f32,
    pub unread_sms: u32,
    pub missed_calls: u32,
    pub paired_phones: u32,
    pub remote_mode: String, // "局域网" / "远程·直连" / "远程·转发" / ""
    /// Uplink over Wi-Fi instead of the cellular network.
    pub wifi_uplink: bool,
    /// The router's internet mode: "hotspot" (SIM), "repeater" (home Wi-Fi + own hotspot),
    /// "client" (home Wi-Fi, own hotspot off).
    pub uplink_mode: String,
    pub wifi_uplink_signal: i32,
    /// Data received from the router at least once.
    pub live: bool,
    // Wi-Fi repeater
    pub relay_ssid: String,
    pub relay_freq: u32,
    pub relay_last_ssid: String,
    pub relay_connecting: bool,
    pub scan: Vec<Net>,
    pub scanning: bool,
    // Charging
    pub battery_temp_c: f32,
    pub battery_watts: f32,
    pub charge_limit_enabled: bool,
    pub charge_limit: u32,
    pub powerbank: bool,
    pub charger_connected: bool,
    /// Held at the charge limit on external power: the charger runs the router, the battery rests.
    pub bypass: bool,
    /// Charging from a weak source (a computer's USB port, a 5 V / 1 A adapter).
    pub slow_charge: bool,
    /// The firmware's USB mode: "user" (network sharing), "debug" (ADB) or "charging".
    pub usb_mode: String,
    /// Whether a USB cable is in (Type-C CC detected); None until the first reading.
    pub usb_cable: Option<bool>,
    /// Set when a cable is plugged in: show the USB choices for a while.
    pub usb_prompt: Option<std::time::Instant>,
    // Phone line
    pub call: Option<Call>,
    // Hotspot (for the pairing QR code)
    pub hotspot_ssid: String,
    pub hotspot_key: String,
    pub hotspot_enc: String,
    /// Last action result shown as a toast.
    pub toast: Option<(String, std::time::Instant)>,
    /// Hours from UTC the clock is shown in (agent's time-zone setting, else NITZ).
    pub tz_hours: f64,
    pub clock: ClockInfo,
    pub adblock: AdBlock,
    // Mirrored from the screen settings for the drawing code.
    pub speed_bytes: bool,
    pub battery_pct: bool,
    pub push_enabled: bool,
    pub push_devices: u32,
    pub missed: Vec<(String, u64)>,
    /// Messages, newest first (read for the 短信 page while the screen is on).
    pub sms: Vec<Sms>,
    pub sms_loaded: bool,
}

#[derive(Clone, Default, Debug)]
pub struct Sms {
    pub id: i64,
    pub number: String,
    pub text: String,
    /// "11-11 18:29" as the network stamped it.
    pub time: String,
    pub incoming: bool,
    pub unread: bool,
}

/// The agent's time settings (GET /api/system/time).
#[derive(Clone, Default)]
pub struct ClockInfo {
    pub loaded: bool,
    pub offset_min: i32,
    /// "network", "phone", "manual" or "utc".
    pub source: String,
    pub zone: String,
    pub manual: bool,
    pub time_auto: bool,
    pub last_sync: u64,
    pub sync_error: String,
}

#[derive(Clone, Default)]
pub struct AdBlock {
    pub loaded: bool,
    pub enabled: bool,
    pub active: bool,
    pub paused_until: u64,
    pub queries: u64,
    pub blocked: u64,
    pub rate: f32,
    pub devices: u32,
    pub domains: u64,
    pub updating: bool,
    pub hourly_queries: Vec<f32>,
    pub hourly_blocked: Vec<f32>,
    pub top: Vec<(String, u64)>,
}

#[derive(Clone, Default)]
pub struct Net {
    pub ssid: String,
    pub signal: i32,
    pub secure: bool,
    pub freq: u32,
}

#[derive(Clone, PartialEq)]
pub struct Call {
    pub number: String,
    /// "来电" ringing in, "呼出" dialling, "通话中" connected.
    pub state: &'static str,
    pub since: std::time::Instant,
}

impl Status {
    pub fn battery_look(&self) -> BatteryLook {
        if self.bypass {
            BatteryLook::Bypass
        } else if self.charging && self.slow_charge {
            BatteryLook::Slow
        } else if self.charging {
            BatteryLook::Charging
        } else {
            BatteryLook::Idle
        }
    }

    pub fn mock() -> Self {
        let down: Vec<f32> = (0..60)
            .map(|i| {
                let t = i as f32;
                let base = 420_000.0 + 180_000.0 * (t / 5.0).sin().abs();
                if i == 41 { base * 5.0 } else if i == 42 { base * 2.2 } else { base }
            })
            .collect();
        let up: Vec<f32> = (0..60).map(|i| 40_000.0 + 25_000.0 * ((i as f32) / 3.0).cos().abs()).collect();
        Self {
            hour: 13,
            minute: 49,
            month: 11,
            day: 7,
            weekday: 6,
            carrier: "中国移动".into(),
            net_type: "4G".into(),
            band: "B3".into(),
            bandwidth_mhz: 20.0,
            rsrp: -102.0,
            sinr: 8.0,
            bars: 2,
            roaming: true,
            down_bps: 1_430_000.0,
            up_bps: 60_000.0,
            down_hist: down,
            up_hist: up,
            today_bytes: 6.35e9,
            month_bytes: 28.8e9,
            plan_bytes: Some(100e9),
            clients: 2,
            clients_band: "5G".into(),
            battery: 74,
            charging: false,
            battery_hours: Some(12.0),
            memory_pct: 70.0,
            cpu_pct: 56.0,
            temp_c: 52.0,
            unread_sms: 2,
            missed_calls: 1,
            paired_phones: 2,
            remote_mode: "远程·转发".into(),
            wifi_uplink: true,
            uplink_mode: "repeater".into(),
            wifi_uplink_signal: -56,
            live: true,
            relay_ssid: "Home-5G".into(),
            relay_freq: 5180,
            relay_last_ssid: "Home-5G".into(),
            relay_connecting: false,
            scan: vec![
                Net { ssid: "Home-5G".into(), signal: -52, secure: true, freq: 5180 },
                Net { ssid: "Cafe Free WiFi".into(), signal: -67, secure: false, freq: 2437 },
                Net { ssid: "Office".into(), signal: -74, secure: true, freq: 2412 },
            ],
            scanning: false,
            battery_temp_c: 28.0,
            battery_watts: 1.2,
            charge_limit_enabled: true,
            charge_limit: 80,
            powerbank: false,
            charger_connected: false,
            bypass: false,
            slow_charge: false,
            usb_mode: "user".into(),
            usb_cable: None,
            usb_prompt: None,
            call: None,
            hotspot_ssid: "U60Pro-8A2F".into(),
            hotspot_key: "12345678".into(),
            hotspot_enc: "psk2".into(),
            toast: None,
            tz_hours: 11.0,
            clock: ClockInfo {
                loaded: true,
                offset_min: 660,
                source: "network".into(),
                zone: "UTC+11:00".into(),
                manual: false,
                time_auto: true,
                last_sync: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0).saturating_sub(3 * 3600),
                sync_error: String::new(),
            },
            adblock: AdBlock {
                loaded: true,
                enabled: true,
                active: true,
                paused_until: 0,
                queries: 11548,
                blocked: 1485,
                rate: 0.129,
                devices: 2,
                domains: 103_266,
                updating: false,
                hourly_queries: (0..24).map(|i| [80.0, 60.0, 40.0, 30.0, 20.0, 20.0, 30.0, 120.0, 900.0, 600.0, 300.0, 200.0, 150.0, 180.0, 220.0, 260.0, 300.0, 700.0, 500.0, 350.0, 420.0, 380.0, 260.0, 160.0][i]).collect(),
                hourly_blocked: (0..24).map(|i| [10.0, 8.0, 5.0, 4.0, 2.0, 2.0, 4.0, 20.0, 160.0, 90.0, 40.0, 25.0, 18.0, 22.0, 30.0, 35.0, 40.0, 110.0, 70.0, 45.0, 60.0, 50.0, 30.0, 20.0][i]).collect(),
                top: vec![("adashx.ut.amap.com".into(), 153), ("mtalk.google.com".into(), 98), ("cn-hangzhou.log.aliyuncs.com".into(), 61)],
            },
            speed_bytes: false,
            battery_pct: true,
            push_enabled: true,
            push_devices: 2,
            missed: vec![("138 0013 8000".into(), 0)],
            sms_loaded: true,
            sms: vec![
                Sms { id: 6, number: "10086".into(), text: "【中国移动】尊敬的客户，您本月套餐内国内流量已使用 80%，剩余 4.0GB。".into(), time: "11-12 09:12".into(), incoming: true, unread: true },
                Sms { id: 5, number: "+61 412 345 678".into(), text: "马上到，大概十分钟".into(), time: "11-11 21:42".into(), incoming: false, unread: false },
                Sms { id: 4, number: "+61 412 345 678".into(), text: "到了吗？我在门口等你".into(), time: "11-11 21:40".into(), incoming: true, unread: false },
                Sms { id: 3, number: "1069 0000 1234".into(), text: "【银行】验证码 482913，5 分钟内有效，请勿泄露。".into(), time: "11-11 18:29".into(), incoming: true, unread: false },
                Sms { id: 2, number: "+61 412 345 678".into(), text: "晚上一起吃饭吗".into(), time: "11-11 17:05".into(), incoming: true, unread: false },
            ],
        }
    }
}

/// The three internet modes as shown everywhere (screen and app use the same words).
pub fn mode_name(mode: &str) -> &'static str {
    match mode {
        "repeater" => "Wi-Fi 中继",
        "client" => "连接 Wi-Fi",
        _ => "热点",
    }
}

pub fn weekday_cn(d: u32) -> &'static str {
    ["星期日", "星期一", "星期二", "星期三", "星期四", "星期五", "星期六"][(d % 7) as usize]
}

/// Speed in the unit the user picked: bits (Mbps) or bytes (MB/s).
pub fn speed(bps: f64, bytes: bool) -> (String, &'static str) {
    if !bytes {
        return rate(bps);
    }
    let b = bps / 8.0;
    if b >= 1e6 {
        (format!("{:.1}", b / 1e6), "MB/s")
    } else if b >= 1e3 {
        (format!("{:.0}", b / 1e3), "KB/s")
    } else {
        (format!("{:.0}", b), "B/s")
    }
}

/// "1.4" + "Mbps" style split for big numbers.
pub fn rate(bps: f64) -> (String, &'static str) {
    if bps >= 1e9 {
        (format!("{:.2}", bps / 1e9), "Gbps")
    } else if bps >= 1e6 {
        (format!("{:.1}", bps / 1e6), "Mbps")
    } else if bps >= 1e3 {
        (format!("{:.0}", bps / 1e3), "Kbps")
    } else {
        (format!("{:.0}", bps), "bps")
    }
}

pub fn bytes(b: f64) -> (String, &'static str) {
    let (v, unit) = if b >= 1e12 { (b / 1e12, "TB") } else if b >= 1e9 { (b / 1e9, "GB") } else if b >= 1e6 { (b / 1e6, "MB") } else { (b / 1e3, "KB") };
    // Three significant digits at most: 6.35, 28.8, 100.
    let s = if v >= 100.0 { format!("{v:.0}") } else if v >= 10.0 { format!("{v:.1}") } else { format!("{v:.2}") };
    (s, unit)
}

/// Signal quality word and colour key from RSRP/SINR.
pub fn quality(rsrp: f32, sinr: f32) -> (&'static str, u8) {
    if rsrp >= -90.0 && sinr >= 13.0 {
        ("信号很好", 0)
    } else if rsrp >= -100.0 && sinr >= 5.0 {
        ("信号良好", 1)
    } else if rsrp >= -110.0 {
        ("信号较弱", 2)
    } else {
        ("信号很差", 3)
    }
}

/// NR channel bandwidths (TS 38.101), in MHz.
const NR_BW: [u32; 17] = [5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 60, 70, 80, 90, 100, 200, 400];

/// Secondary NR carriers from the agent's `nrca`: (band, bandwidth MHz). The U60 Pro firmware
/// writes "SCC index, PCI, state, band, NR-ARFCN, bandwidth, UL, RSRP, RSRQ, SINR, RSSI" per
/// secondary; a bandwidth that is not a real NR channel width counts as 0.
pub fn nr_secondaries(nrca: &str) -> Vec<(String, f32)> {
    nrca.split(';')
        .filter_map(|e| {
            let f: Vec<&str> = e.split(',').map(str::trim).collect();
            if f.len() < 11 || f[3].is_empty() {
                return None;
            }
            let bw = f[5].trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse::<u32>().ok().filter(|v| NR_BW.contains(v)).unwrap_or(0);
            Some((f[3].to_string(), bw as f32))
        })
        .collect()
}

#[cfg(test)]
mod nr_tests {
    use super::*;

    #[test]
    fn parses_china_unicom_3cc() {
        let v = nr_secondaries("0, 892,1,1,428910,20,0,-80.5,-11.0,9.5,-70.0;1, 366,1,78,627264,100,0,-79.0,-10.5,12.0,-68.0;");
        assert_eq!(v, vec![("1".to_string(), 20.0), ("78".to_string(), 100.0)]);
        assert!(nr_secondaries("").is_empty());
        assert!(nr_secondaries("412,78,0,638688,60").is_empty());
    }
}
