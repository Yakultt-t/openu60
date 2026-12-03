//! Firmware-variant detection for the U60 Pro / MU5250 family.
//!
//! The market variant is read from the firmware's `wa_inner_version` string:
//! - `BD_STDPLMU5250V1.0.0B02` (overseas STD_PL)       → International (国际版)
//! - `BD_XCBZHKMU5250V1.0.0B04` (Hong Kong)            → HongKong (港版)
//! - `BD_CNMU5250V1.0.0B27` (国行, also B28/B31)        → Mainland (大陆版)
//!
//! Runtime behaviour differences the agent already adapts to (SMS field
//! encryption, …) are decided by capability *probes* (e.g.
//! [`crate::sms_crypto::field_encryption_available`]), not by this string — a
//! probe tests the actual feature and never misfires on an unseen firmware.
//! The variant is for the status panels and for defaults where no probe exists.

use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    International,
    HongKong,
    Mainland,
    Unknown,
}

impl Variant {
    /// Stable machine code used in the JSON API and by the apps.
    pub fn code(self) -> &'static str {
        match self {
            Variant::International => "international",
            Variant::HongKong => "hongkong",
            Variant::Mainland => "mainland",
            Variant::Unknown => "unknown",
        }
    }

    /// Simplified-Chinese label for the panels.
    pub fn label(self) -> &'static str {
        match self {
            Variant::International => "国际版",
            Variant::HongKong => "港版",
            Variant::Mainland => "大陆版",
            Variant::Unknown => "未知",
        }
    }
}

/// Classify a `wa_inner_version` string. Case-insensitive and tolerant of the
/// `BD_` / `CN_ZTE_` / `STD_PL_` prefixes seen across firmwares. Order matters:
/// the HK string also contains no `CN`, and `STDPL` is unambiguous, so the
/// checks below do not overlap for any known firmware.
pub fn classify(fw: &str) -> Variant {
    let u = fw.to_ascii_uppercase();
    if u.is_empty() {
        Variant::Unknown
    } else if u.contains("STDPL") || u.contains("STD_PL") {
        Variant::International
    } else if u.contains("XCBZHK") || u.contains("HKMU5250") {
        Variant::HongKong
    } else if u.contains("CNMU5250") || u.contains("CN_ZTE") {
        Variant::Mainland
    } else {
        Variant::Unknown
    }
}

/// The firmware's `wa_inner_version` (e.g. `BD_XCBZHKMU5250V1.0.0B04`), or "" if unreadable.
pub fn firmware_version() -> String {
    std::process::Command::new("uci")
        .args(["-q", "get", "zwrt_common_info.common_config.wa_inner_version"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// Detect the running router's variant from its firmware string.
pub fn detect() -> Variant {
    classify(&firmware_version())
}

/// `{variant, variant_label, firmware}` for the status panels.
pub fn snapshot() -> Value {
    let fw = firmware_version();
    let v = classify(&fw);
    json!({
        "variant": v.code(),
        "variant_label": v.label(),
        "firmware": fw,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_known_firmwares() {
        assert_eq!(classify("BD_STDPLMU5250V1.0.0B02"), Variant::International);
        assert_eq!(classify("STD_PL_MU5250V1.0.0B02"), Variant::International);
        assert_eq!(classify("BD_XCBZHKMU5250V1.0.0B04"), Variant::HongKong);
        assert_eq!(classify("BD_CNMU5250V1.0.0B27"), Variant::Mainland);
        assert_eq!(classify("CN_ZTE_MU5250V1.0.0B31"), Variant::Mainland);
        assert_eq!(classify(""), Variant::Unknown);
        assert_eq!(classify("BD_WEIRDMU5250V9"), Variant::Unknown);
    }

    #[test]
    fn codes_and_labels_are_stable() {
        assert_eq!(Variant::HongKong.code(), "hongkong");
        assert_eq!(Variant::HongKong.label(), "港版");
        assert_eq!(Variant::International.code(), "international");
        assert_eq!(Variant::Mainland.label(), "大陆版");
    }
}
