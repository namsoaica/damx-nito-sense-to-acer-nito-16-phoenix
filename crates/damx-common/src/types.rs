use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "UPPERCASE")]
pub enum LaptopType {
    Predator,
    Nitro,
    #[default]
    Unknown,
}

impl LaptopType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Predator => "PREDATOR",
            Self::Nitro => "NITRO",
            Self::Unknown => "UNKNOWN",
        }
    }
}

impl std::fmt::Display for LaptopType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PowerSource {
    Ac,
    Battery,
    #[default]
    Unknown,
}

impl std::fmt::Display for PowerSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ac => write!(f, "AC"),
            Self::Battery => write!(f, "Battery"),
            Self::Unknown => write!(f, "Unknown"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LightingEffectMode {
    Static = 0,
    Breathing = 1,
    Neon = 2,
    Wave = 3,
    Shifting = 4,
    Zoom = 5,
    Meteor = 6,
    Twinkling = 7,
}

impl LightingEffectMode {
    pub const ALL: [LightingEffectMode; 8] = [
        Self::Static,
        Self::Breathing,
        Self::Neon,
        Self::Wave,
        Self::Shifting,
        Self::Zoom,
        Self::Meteor,
        Self::Twinkling,
    ];

    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Static),
            1 => Some(Self::Breathing),
            2 => Some(Self::Neon),
            3 => Some(Self::Wave),
            4 => Some(Self::Shifting),
            5 => Some(Self::Zoom),
            6 => Some(Self::Meteor),
            7 => Some(Self::Twinkling),
            _ => None,
        }
    }

    pub fn name_en(&self) -> &'static str {
        match self {
            Self::Static => "Static",
            Self::Breathing => "Breathing",
            Self::Neon => "Neon",
            Self::Wave => "Wave",
            Self::Shifting => "Shifting",
            Self::Zoom => "Zoom",
            Self::Meteor => "Meteor",
            Self::Twinkling => "Twinkling",
        }
    }

    pub fn name_vi(&self) -> &'static str {
        match self {
            Self::Static => "Tĩnh",
            Self::Breathing => "Nhịp thở",
            Self::Neon => "Neon",
            Self::Wave => "Sóng màu",
            Self::Shifting => "Chuyển dịch",
            Self::Zoom => "Thu phóng",
            Self::Meteor => "Sao băng",
            Self::Twinkling => "Lấp lánh",
        }
    }

    pub fn supports_color(&self) -> bool {
        !matches!(self, Self::Neon | Self::Wave)
    }

    pub fn supports_speed(&self) -> bool {
        !matches!(self, Self::Static)
    }

    pub fn supports_direction(&self) -> bool {
        matches!(self, Self::Wave | Self::Shifting)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ThermalProfileInfo {
    pub current: String,
    pub available: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct FanSpeed {
    pub cpu: u8,
    pub gpu: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PerZoneMode {
    pub zone1: String,
    pub zone2: String,
    pub zone3: String,
    pub zone4: String,
    pub brightness: u8,
}

impl Default for PerZoneMode {
    fn default() -> Self {
        Self {
            zone1: "4287f5".to_string(),
            zone2: "ff5733".to_string(),
            zone3: "33ff57".to_string(),
            zone4: "ffff01".to_string(),
            brightness: 100,
        }
    }
}

impl PerZoneMode {
    pub fn to_sysfs_string(&self) -> String {
        format!(
            "{},{},{},{},{}",
            self.zone1, self.zone2, self.zone3, self.zone4, self.brightness
        )
    }

    pub fn from_sysfs_string(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.trim().split(',').collect();
        if parts.len() != 5 {
            return None;
        }
        let z1 = normalize_hex_color(parts[0])?;
        let z2 = normalize_hex_color(parts[1])?;
        let z3 = normalize_hex_color(parts[2])?;
        let z4 = normalize_hex_color(parts[3])?;
        let brightness: u8 = parts[4].trim().parse().ok()?;
        if brightness > 100 {
            return None;
        }
        Some(Self {
            zone1: z1,
            zone2: z2,
            zone3: z3,
            zone4: z4,
            brightness,
        })
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct FourZoneMode {
    pub mode: u8,
    pub speed: u8,
    pub brightness: u8,
    pub direction: u8,
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl Default for FourZoneMode {
    fn default() -> Self {
        Self {
            mode: 0,
            speed: 5,
            brightness: 100,
            direction: 1,
            red: 230,
            green: 57,
            blue: 70,
        }
    }
}

impl FourZoneMode {
    pub fn to_sysfs_string(&self) -> String {
        format!(
            "{},{},{},{},{},{},{}",
            self.mode,
            self.speed,
            self.brightness,
            self.direction,
            self.red,
            self.green,
            self.blue
        )
    }

    pub fn from_sysfs_string(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.trim().split(',').collect();
        if parts.len() != 7 {
            return None;
        }
        Some(Self {
            mode: parts[0].trim().parse().ok()?,
            speed: parts[1].trim().parse().ok()?,
            brightness: parts[2].trim().parse().ok()?,
            direction: parts[3].trim().parse().ok()?,
            red: parts[4].trim().parse().ok()?,
            green: parts[5].trim().parse().ok()?,
            blue: parts[6].trim().parse().ok()?,
        })
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct FanCurvePoint {
    pub temp_c: u8,
    pub fan_pct: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FanCurveConfig {
    pub enabled: bool,
    pub hysteresis_c: u8,
    pub critical_temp_c: u8,
    pub poll_interval_ms: u64,
    pub cpu_points: Vec<FanCurvePoint>,
    pub gpu_points: Vec<FanCurvePoint>,
}

impl Default for FanCurveConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hysteresis_c: 3,
            critical_temp_c: 92,
            poll_interval_ms: 2000,
            cpu_points: vec![
                FanCurvePoint { temp_c: 40, fan_pct: 25 },
                FanCurvePoint { temp_c: 55, fan_pct: 40 },
                FanCurvePoint { temp_c: 70, fan_pct: 65 },
                FanCurvePoint { temp_c: 82, fan_pct: 85 },
                FanCurvePoint { temp_c: 90, fan_pct: 100 },
            ],
            gpu_points: vec![
                FanCurvePoint { temp_c: 40, fan_pct: 20 },
                FanCurvePoint { temp_c: 55, fan_pct: 40 },
                FanCurvePoint { temp_c: 70, fan_pct: 65 },
                FanCurvePoint { temp_c: 80, fan_pct: 85 },
                FanCurvePoint { temp_c: 86, fan_pct: 100 },
            ],
        }
    }
}

impl FanCurveConfig {
    pub fn preset_silent() -> Self {
        Self {
            enabled: true,
            hysteresis_c: 4,
            critical_temp_c: 94,
            poll_interval_ms: 2000,
            cpu_points: vec![
                FanCurvePoint { temp_c: 45, fan_pct: 0 },
                FanCurvePoint { temp_c: 60, fan_pct: 25 },
                FanCurvePoint { temp_c: 72, fan_pct: 45 },
                FanCurvePoint { temp_c: 84, fan_pct: 70 },
                FanCurvePoint { temp_c: 92, fan_pct: 100 },
            ],
            gpu_points: vec![
                FanCurvePoint { temp_c: 45, fan_pct: 0 },
                FanCurvePoint { temp_c: 60, fan_pct: 25 },
                FanCurvePoint { temp_c: 72, fan_pct: 45 },
                FanCurvePoint { temp_c: 82, fan_pct: 75 },
                FanCurvePoint { temp_c: 88, fan_pct: 100 },
            ],
        }
    }

    pub fn preset_balanced() -> Self {
        Self {
            enabled: true,
            ..Self::default()
        }
    }

    pub fn preset_gaming() -> Self {
        Self {
            enabled: true,
            hysteresis_c: 2,
            critical_temp_c: 88,
            poll_interval_ms: 2000,
            cpu_points: vec![
                FanCurvePoint { temp_c: 40, fan_pct: 40 },
                FanCurvePoint { temp_c: 55, fan_pct: 60 },
                FanCurvePoint { temp_c: 68, fan_pct: 80 },
                FanCurvePoint { temp_c: 78, fan_pct: 95 },
                FanCurvePoint { temp_c: 86, fan_pct: 100 },
            ],
            gpu_points: vec![
                FanCurvePoint { temp_c: 40, fan_pct: 40 },
                FanCurvePoint { temp_c: 55, fan_pct: 60 },
                FanCurvePoint { temp_c: 68, fan_pct: 80 },
                FanCurvePoint { temp_c: 76, fan_pct: 95 },
                FanCurvePoint { temp_c: 84, fan_pct: 100 },
            ],
        }
    }

    pub fn evaluate_curve(points: &[FanCurvePoint], temp_c: f32, critical_temp_c: u8) -> u8 {
        if temp_c >= critical_temp_c as f32 {
            return 100;
        }
        if points.is_empty() {
            return 0;
        }
        let mut sorted = points.to_vec();
        sorted.sort_by_key(|p| p.temp_c);

        if temp_c <= sorted[0].temp_c as f32 {
            return sorted[0].fan_pct.min(100);
        }
        let last = sorted[sorted.len() - 1];
        if temp_c >= last.temp_c as f32 {
            return last.fan_pct.min(100);
        }

        for pair in sorted.windows(2) {
            let p0 = pair[0];
            let p1 = pair[1];
            if temp_c >= p0.temp_c as f32 && temp_c <= p1.temp_c as f32 {
                let dt = (p1.temp_c as f32 - p0.temp_c as f32).max(1.0);
                let ratio = (temp_c - p0.temp_c as f32) / dt;
                let pct = p0.fan_pct as f32 + ratio * (p1.fan_pct as f32 - p0.fan_pct as f32);
                return pct.round().clamp(0.0, 100.0) as u8;
            }
        }
        last.fan_pct.min(100)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.cpu_points.len() < 2 || self.gpu_points.len() < 2 {
            return Err("Fan curves require at least 2 control points".to_string());
        }
        if self.critical_temp_c < 70 || self.critical_temp_c > 105 {
            return Err("Critical temperature must be between 70 and 105°C".to_string());
        }
        for p in self.cpu_points.iter().chain(self.gpu_points.iter()) {
            if p.temp_c > 105 || p.fan_pct > 100 {
                return Err(format!(
                    "Invalid curve point: {}°C / {}%",
                    p.temp_c, p.fan_pct
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PowerProfileRules {
    pub enabled: bool,
    pub ac_profile: String,
    pub battery_profile: String,
}

impl Default for PowerProfileRules {
    fn default() -> Self {
        Self {
            enabled: false,
            ac_profile: "balanced".to_string(),
            battery_profile: "low-power".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub thermal_profile: Option<String>,
    pub fan_speed: Option<FanSpeed>,
    pub fan_curve_enabled: Option<bool>,
    pub battery_limiter: Option<bool>,
    pub per_zone_mode: Option<PerZoneMode>,
    pub four_zone_mode: Option<FourZoneMode>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AllSettings {
    pub laptop_type: String,
    pub has_four_zone_kb: bool,
    #[serde(default)]
    pub has_enek5130_kb: bool,
    pub available_features: Vec<String>,
    pub version: String,
    pub driver_version: String,
    pub modprobe_parameter: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thermal_profile: Option<ThermalProfileInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backlight_timeout: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery_calibration: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery_limiter: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boot_animation_sound: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fan_speed: Option<FanSpeed>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lcd_override: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usb_charging: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_boost: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_zone_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub four_zone_mode: Option<String>,
    #[serde(default)]
    pub fan_curve: FanCurveConfig,
    #[serde(default)]
    pub power_profile_rules: PowerProfileRules,
    #[serde(default)]
    pub power_source: PowerSource,
    #[serde(default)]
    pub presets: BTreeMap<String, Preset>,
}

impl AllSettings {
    pub fn has_feature(&self, feat: &str) -> bool {
        self.available_features.iter().any(|f| f == feat)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HealthReport {
    pub driver_loaded: bool,
    pub driver_module_installed_for_kernel: bool,
    pub acer_wmi_loaded: bool,
    pub kernel_version: String,
    pub laptop_type: String,
    pub base_path: String,
    pub enek5130_device: Option<String>,
    pub restart_attempts: u32,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TelemetrySnapshot {
    pub cpu_name: String,
    pub cpu_usage_pct: f32,
    pub cpu_temp_c: Option<f32>,
    #[serde(default)]
    pub cpu_freq_mhz: Option<u32>,
    #[serde(default)]
    pub cpu_governor: Option<String>,
    pub gpu_name: String,
    pub gpu_driver: String,
    pub gpu_usage_pct: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub cpu_fan_rpm: Option<u32>,
    pub gpu_fan_rpm: Option<u32>,
    #[serde(default)]
    pub system_temp_c: Option<f32>,
    pub mem_used_mb: u64,
    pub mem_total_mb: u64,
    pub has_battery: bool,
    pub battery_pct: Option<u8>,
    pub battery_status: String,
    pub battery_power_w: Option<f32>,
    pub battery_time_remaining: Option<String>,
    #[serde(default)]
    pub battery_health_pct: Option<f32>,
    #[serde(default)]
    pub battery_cycles: Option<u32>,
    #[serde(default)]
    pub battery_voltage_v: Option<f32>,
    pub power_source: PowerSource,
    pub laptop_model: String,
    pub kernel_version: String,
    pub os_name: String,
}

/// Normalizes a 6-char hex RGB color string (strips leading `#`, lowercases).
pub fn normalize_hex_color(input: &str) -> Option<String> {
    let trimmed = input.trim().trim_start_matches('#');
    if trimmed.len() != 6 || !trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(trimmed.to_ascii_lowercase())
}

/// Parses a 6-char hex RGB color into `(r, g, b)`.
pub fn parse_hex_rgb(input: &str) -> Option<(u8, u8, u8)> {
    let norm = normalize_hex_color(input)?;
    let r = u8::from_str_radix(&norm[0..2], 16).ok()?;
    let g = u8::from_str_radix(&norm[2..4], 16).ok()?;
    let b = u8::from_str_radix(&norm[4..6], 16).ok()?;
    Some((r, g, b))
}

pub fn format_hex_rgb(r: u8, g: u8, b: u8) -> String {
    format!("{r:02x}{g:02x}{b:02x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hex_color_validation() {
        assert_eq!(normalize_hex_color("#4287F5"), Some("4287f5".to_string()));
        assert_eq!(normalize_hex_color("ff5733"), Some("ff5733".to_string()));
        assert_eq!(normalize_hex_color("xyz123"), None);
        assert_eq!(normalize_hex_color("12345"), None);
        assert_eq!(parse_hex_rgb("#ff8000"), Some((255, 128, 0)));
    }

    #[test]
    fn test_fan_curve_interpolation() {
        let curve = FanCurveConfig::default();
        // Below minimum point -> clamps to first point
        assert_eq!(FanCurveConfig::evaluate_curve(&curve.cpu_points, 30.0, 92), 25);
        // Exact control point
        assert_eq!(FanCurveConfig::evaluate_curve(&curve.cpu_points, 55.0, 92), 40);
        // Midpoint between (55, 40) and (70, 65) -> 62.5°C => 52.5% -> 53%
        assert_eq!(FanCurveConfig::evaluate_curve(&curve.cpu_points, 62.5, 92), 53);
        // Critical emergency failsafe
        assert_eq!(FanCurveConfig::evaluate_curve(&curve.cpu_points, 92.0, 92), 100);
        assert_eq!(FanCurveConfig::evaluate_curve(&curve.cpu_points, 99.0, 92), 100);
    }

    #[test]
    fn test_per_zone_roundtrip() {
        let pz = PerZoneMode::default();
        let s = pz.to_sysfs_string();
        assert_eq!(s, "4287f5,ff5733,33ff57,ffff01,100");
        assert_eq!(PerZoneMode::from_sysfs_string(&s), Some(pz));
    }

    #[test]
    fn test_four_zone_roundtrip() {
        let fz = FourZoneMode {
            mode: 4,
            speed: 7,
            brightness: 80,
            direction: 2,
            red: 10,
            green: 20,
            blue: 30,
        };
        let s = fz.to_sysfs_string();
        assert_eq!(s, "4,7,80,2,10,20,30");
        assert_eq!(FourZoneMode::from_sysfs_string(&s), Some(fz));
    }

    #[test]
    fn test_fan_curve_presets_valid() {
        for preset in [
            FanCurveConfig::preset_silent(),
            FanCurveConfig::preset_balanced(),
            FanCurveConfig::preset_gaming(),
        ] {
            assert!(preset.enabled);
            assert!(preset.validate().is_ok());
            assert_eq!(preset.cpu_points.len(), 5);
            assert_eq!(preset.gpu_points.len(), 5);
        }
    }
}
