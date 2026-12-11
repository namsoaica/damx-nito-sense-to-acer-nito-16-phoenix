use damx_common::{
    FanCurveConfig, FourZoneMode, PerZoneMode, PowerProfileRules, Preset, STATE_CONFIG_PATH,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DaemonPersistentState {
    #[serde(default)]
    pub fan_curve: FanCurveConfig,
    #[serde(default)]
    pub power_profile_rules: PowerProfileRules,
    #[serde(default)]
    pub presets: BTreeMap<String, Preset>,
    #[serde(default)]
    pub last_per_zone: Option<PerZoneMode>,
    #[serde(default)]
    pub last_four_zone: Option<FourZoneMode>,
    #[serde(default)]
    pub last_battery_limiter: Option<bool>,
    #[serde(default)]
    pub last_cpu_boost: Option<bool>,
}

impl DaemonPersistentState {
    pub fn load(path: Option<&Path>) -> Self {
        let p = path.unwrap_or_else(|| Path::new(STATE_CONFIG_PATH));
        let Ok(content) = fs::read_to_string(p) else {
            return Self::default();
        };
        toml::from_str(&content).unwrap_or_default()
    }

    pub fn save(&self, path: Option<&Path>) -> anyhow::Result<()> {
        let p: PathBuf = path
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(STATE_CONFIG_PATH));
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        let body = toml::to_string_pretty(self)?;
        // Atomic write via temp file in same directory
        let tmp = p.with_extension("toml.tmp");
        fs::write(&tmp, body)?;
        fs::rename(&tmp, &p)?;
        Ok(())
    }
}
