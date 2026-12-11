use crate::driver_mgr;
use crate::enek5130::Enek5130Controller;
use crate::log_ring::LogRing;
use anyhow::{anyhow, Context, Result};
use damx_common::{
    normalize_hex_color, AllSettings, FanCurveConfig, FanSpeed, FourZoneMode, HealthReport,
    LaptopType, PerZoneMode, PowerProfileRules, Preset, ThermalProfileInfo, DAEMON_VERSION,
    SYSFS_FOUR_ZONED_KB, SYSFS_NITRO_SENSE, SYSFS_PLATFORM_PROFILE,
    SYSFS_PLATFORM_PROFILE_CHOICES, SYSFS_PREDATOR_SENSE,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct HardwareManager {
    pub laptop_type: LaptopType,
    pub base_path: Option<PathBuf>,
    pub has_four_zone_sysfs: bool,
    pub enek5130: Enek5130Controller,
    pub available_features: Vec<String>,
    pub driver_version: String,
}

impl HardwareManager {
    pub fn discover(log: &LogRing) -> Self {
        let (laptop_type, base_path) = if Path::new(SYSFS_PREDATOR_SENSE).is_dir() {
            (LaptopType::Predator, Some(PathBuf::from(SYSFS_PREDATOR_SENSE)))
        } else if Path::new(SYSFS_NITRO_SENSE).is_dir() {
            (LaptopType::Nitro, Some(PathBuf::from(SYSFS_NITRO_SENSE)))
        } else {
            (LaptopType::Unknown, None)
        };

        let has_four_zone_sysfs = Path::new(SYSFS_FOUR_ZONED_KB).is_dir();
        let enek5130 = Enek5130Controller::discover();

        let driver_version = base_path
            .as_ref()
            .and_then(|bp| fs::read_to_string(bp.join("version")).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Not Loaded".to_string());

        let mut features = Vec::new();
        if Path::new(SYSFS_PLATFORM_PROFILE).exists() {
            features.push("thermal_profile".to_string());
        }

        if let Some(ref bp) = base_path {
            for attr in [
                "backlight_timeout",
                "battery_calibration",
                "battery_limiter",
                "boot_animation_sound",
                "fan_speed",
                "lcd_override",
                "usb_charging",
            ] {
                if bp.join(attr).exists() {
                    features.push(attr.to_string());
                }
            }
        }

        if has_four_zone_sysfs {
            let kb = Path::new(SYSFS_FOUR_ZONED_KB);
            if kb.join("per_zone_mode").exists() {
                features.push("per_zone_mode".to_string());
            }
            if kb.join("four_zone_mode").exists() {
                features.push("four_zone_mode".to_string());
            }
        } else if enek5130.is_available() {
            features.push("per_zone_mode".to_string());
            features.push("four_zone_mode".to_string());
            features.push("enek5130_hid_rgb".to_string());
        }

        if Path::new("/sys/devices/system/cpu/cpufreq/boost").exists()
            || Path::new("/sys/devices/system/cpu/intel_pstate/no_turbo").exists()
        {
            features.push("cpu_boost".to_string());
        }

        log.info(format!(
            "Hardware discovery: laptop={laptop_type}, driver={driver_version}, sysfs_kb={has_four_zone_sysfs}, enek5130={}, features=[{}]",
            enek5130.device_path_str().unwrap_or_else(|| "none".into()),
            features.join(", ")
        ));

        Self {
            laptop_type,
            base_path,
            has_four_zone_sysfs,
            enek5130,
            available_features: features,
            driver_version,
        }
    }

    pub fn has_feature(&self, feat: &str) -> bool {
        self.available_features.iter().any(|f| f == feat)
    }

    fn attr_path(&self, name: &str) -> Result<PathBuf> {
        let bp = self
            .base_path
            .as_ref()
            .ok_or_else(|| anyhow!("linuwu_sense driver sysfs directory not found"))?;
        Ok(bp.join(name))
    }

    fn read_bool_attr(&self, name: &str) -> Result<bool> {
        let p = self.attr_path(name)?;
        let raw = fs::read_to_string(&p)
            .with_context(|| format!("Failed reading {}", p.display()))?;
        Ok(raw.trim() == "1")
    }

    fn write_attr(&self, name: &str, value: &str) -> Result<()> {
        let p = self.attr_path(name)?;
        fs::write(&p, value).with_context(|| format!("Failed writing '{value}' to {}", p.display()))
    }

    // ---- Thermal Profile ----

    pub fn get_thermal_profile(&self) -> Result<ThermalProfileInfo> {
        if !self.has_feature("thermal_profile") {
            return Err(anyhow!("Thermal profile is not supported on this device"));
        }
        let current = fs::read_to_string(SYSFS_PLATFORM_PROFILE)
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let available = fs::read_to_string(SYSFS_PLATFORM_PROFILE_CHOICES)
            .map(|s| {
                s.split_whitespace()
                    .map(|p| p.to_string())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Ok(ThermalProfileInfo { current, available })
    }

    pub fn set_thermal_profile(&self, profile: &str) -> Result<()> {
        let info = self.get_thermal_profile()?;
        if !info.available.iter().any(|p| p == profile) {
            return Err(anyhow!(
                "Invalid thermal profile '{profile}'. Available: {}",
                info.available.join(", ")
            ));
        }
        fs::write(SYSFS_PLATFORM_PROFILE, format!("{profile}\n"))
            .with_context(|| format!("Failed writing thermal profile '{profile}'"))
    }

    // ---- Fan Speed ----

    pub fn get_fan_speed(&self) -> Result<FanSpeed> {
        if !self.has_feature("fan_speed") {
            return Err(anyhow!("Fan speed control is not available on this device"));
        }
        let raw = fs::read_to_string(self.attr_path("fan_speed")?)?;
        let mut parts = raw.trim().split(',');
        let cpu = parts
            .next()
            .and_then(|s| s.trim().parse::<u8>().ok())
            .unwrap_or(0);
        let gpu = parts
            .next()
            .and_then(|s| s.trim().parse::<u8>().ok())
            .unwrap_or(0);
        Ok(FanSpeed { cpu, gpu })
    }

    pub fn set_fan_speed(&self, cpu: u8, gpu: u8) -> Result<()> {
        if !self.has_feature("fan_speed") {
            return Err(anyhow!("Fan speed control is not available on this device"));
        }
        if cpu > 100 || gpu > 100 {
            return Err(anyhow!(
                "Invalid fan speed values (must be 0..=100): cpu={cpu}, gpu={gpu}"
            ));
        }
        self.write_attr("fan_speed", &format!("{cpu},{gpu}"))
    }

    // ---- Boolean Controls ----

    pub fn get_backlight_timeout(&self) -> Result<bool> {
        self.read_bool_attr("backlight_timeout")
    }

    pub fn set_backlight_timeout(&self, enabled: bool) -> Result<()> {
        if !self.has_feature("backlight_timeout") {
            return Err(anyhow!("Backlight timeout is not available on this device"));
        }
        self.write_attr("backlight_timeout", if enabled { "1" } else { "0" })
    }

    pub fn get_battery_limiter(&self) -> Result<bool> {
        self.read_bool_attr("battery_limiter")
    }

    pub fn set_battery_limiter(&self, enabled: bool) -> Result<()> {
        if !self.has_feature("battery_limiter") {
            return Err(anyhow!("Battery limiter is not available on this device"));
        }
        self.write_attr("battery_limiter", if enabled { "1" } else { "0" })
    }

    pub fn get_battery_calibration(&self) -> Result<bool> {
        self.read_bool_attr("battery_calibration")
    }

    pub fn set_battery_calibration(&self, enabled: bool) -> Result<()> {
        if !self.has_feature("battery_calibration") {
            return Err(anyhow!("Battery calibration is not available on this device"));
        }
        self.write_attr("battery_calibration", if enabled { "1" } else { "0" })
    }

    pub fn get_boot_animation_sound(&self) -> Result<bool> {
        self.read_bool_attr("boot_animation_sound")
    }

    pub fn set_boot_animation_sound(&self, enabled: bool) -> Result<()> {
        if !self.has_feature("boot_animation_sound") {
            return Err(anyhow!(
                "Boot animation & sound control is not available on this device"
            ));
        }
        self.write_attr("boot_animation_sound", if enabled { "1" } else { "0" })
    }

    pub fn get_lcd_override(&self) -> Result<bool> {
        self.read_bool_attr("lcd_override")
    }

    pub fn set_lcd_override(&self, enabled: bool) -> Result<()> {
        if !self.has_feature("lcd_override") {
            return Err(anyhow!("LCD override is not available on this device"));
        }
        self.write_attr("lcd_override", if enabled { "1" } else { "0" })
    }

    // ---- USB Charging ----

    pub fn get_usb_charging(&self) -> Result<u8> {
        let raw = fs::read_to_string(self.attr_path("usb_charging")?)?;
        let val = raw.trim().parse::<u8>().unwrap_or(0);
        Ok(val)
    }

    pub fn set_usb_charging(&self, level: u8) -> Result<()> {
        if !self.has_feature("usb_charging") {
            return Err(anyhow!("USB charging control is not available on this device"));
        }
        if !matches!(level, 0 | 10 | 20 | 30) {
            return Err(anyhow!(
                "Invalid USB charging threshold '{level}'. Must be 0, 10, 20, or 30."
            ));
        }
        self.write_attr("usb_charging", &level.to_string())
    }

    // ---- Keyboard RGB (WMI sysfs or ENEK5130 HID) ----

    pub fn get_per_zone_mode(&self) -> Result<String> {
        if self.has_four_zone_sysfs {
            let p = Path::new(SYSFS_FOUR_ZONED_KB).join("per_zone_mode");
            let raw = fs::read_to_string(&p)
                .with_context(|| format!("Failed reading {}", p.display()))?;
            Ok(raw.trim().to_string())
        } else if self.enek5130.is_available() {
            Ok(self.enek5130.get_per_zone().to_sysfs_string())
        } else {
            Err(anyhow!("Per-zone keyboard mode is not available on this device"))
        }
    }

    pub fn set_per_zone_mode(&mut self, mode: &PerZoneMode) -> Result<()> {
        let validated = PerZoneMode {
            zone1: normalize_hex_color(&mode.zone1)
                .ok_or_else(|| anyhow!("Invalid hex color for zone1: {}", mode.zone1))?,
            zone2: normalize_hex_color(&mode.zone2)
                .ok_or_else(|| anyhow!("Invalid hex color for zone2: {}", mode.zone2))?,
            zone3: normalize_hex_color(&mode.zone3)
                .ok_or_else(|| anyhow!("Invalid hex color for zone3: {}", mode.zone3))?,
            zone4: normalize_hex_color(&mode.zone4)
                .ok_or_else(|| anyhow!("Invalid hex color for zone4: {}", mode.zone4))?,
            brightness: if mode.brightness <= 100 {
                mode.brightness
            } else {
                return Err(anyhow!("Invalid brightness (0-100): {}", mode.brightness));
            },
        };

        if self.has_four_zone_sysfs {
            let p = Path::new(SYSFS_FOUR_ZONED_KB).join("per_zone_mode");
            fs::write(&p, format!("{}\n", validated.to_sysfs_string()))
                .with_context(|| format!("Failed writing {}", p.display()))?;
            Ok(())
        } else if self.enek5130.is_available() {
            self.enek5130.set_per_zone(&validated)
        } else {
            Err(anyhow!("Per-zone keyboard mode is not available on this device"))
        }
    }

    pub fn get_four_zone_mode(&self) -> Result<String> {
        if self.has_four_zone_sysfs {
            let p = Path::new(SYSFS_FOUR_ZONED_KB).join("four_zone_mode");
            let raw = fs::read_to_string(&p)
                .with_context(|| format!("Failed reading {}", p.display()))?;
            Ok(raw.trim().to_string())
        } else if self.enek5130.is_available() {
            Ok(self.enek5130.get_four_zone().to_sysfs_string())
        } else {
            Err(anyhow!(
                "Four-zone keyboard lighting mode is not available on this device"
            ))
        }
    }

    pub fn set_four_zone_mode(&mut self, mode: &FourZoneMode) -> Result<()> {
        if mode.mode > 7 {
            return Err(anyhow!("Invalid lighting mode (0-7): {}", mode.mode));
        }
        if mode.speed > 9 {
            return Err(anyhow!("Invalid lighting speed (0-9): {}", mode.speed));
        }
        if mode.brightness > 100 {
            return Err(anyhow!(
                "Invalid lighting brightness (0-100): {}",
                mode.brightness
            ));
        }
        if !matches!(mode.direction, 1 | 2) {
            return Err(anyhow!(
                "Invalid lighting direction (1 or 2): {}",
                mode.direction
            ));
        }

        if self.has_four_zone_sysfs {
            let p = Path::new(SYSFS_FOUR_ZONED_KB).join("four_zone_mode");
            fs::write(&p, format!("{}\n", mode.to_sysfs_string()))
                .with_context(|| format!("Failed writing {}", p.display()))?;
            Ok(())
        } else if self.enek5130.is_available() {
            self.enek5130.set_four_zone(mode)
        } else {
            Err(anyhow!(
                "Four-zone keyboard lighting mode is not available on this device"
            ))
        }
    }

    // ---- CPU Turbo Boost (AMD cpufreq/boost or Intel intel_pstate/no_turbo) ----

    pub fn get_cpu_boost(&self) -> Result<bool> {
        let amd = Path::new("/sys/devices/system/cpu/cpufreq/boost");
        if amd.exists() {
            let raw = fs::read_to_string(amd)?;
            return Ok(raw.trim() == "1");
        }
        let intel = Path::new("/sys/devices/system/cpu/intel_pstate/no_turbo");
        if intel.exists() {
            let raw = fs::read_to_string(intel)?;
            return Ok(raw.trim() == "0");
        }
        Err(anyhow!("CPU boost control is not supported on this kernel"))
    }

    pub fn set_cpu_boost(&self, enabled: bool) -> Result<()> {
        let amd = Path::new("/sys/devices/system/cpu/cpufreq/boost");
        if amd.exists() {
            fs::write(amd, if enabled { "1\n" } else { "0\n" })
                .with_context(|| format!("Failed writing {}", amd.display()))?;
            return Ok(());
        }
        let intel = Path::new("/sys/devices/system/cpu/intel_pstate/no_turbo");
        if intel.exists() {
            fs::write(intel, if enabled { "0\n" } else { "1\n" })
                .with_context(|| format!("Failed writing {}", intel.display()))?;
            return Ok(());
        }
        Err(anyhow!("CPU boost control is not supported on this kernel"))
    }

    // ---- Aggregated Settings & Health ----

    pub fn build_all_settings(
        &self,
        fan_curve: &FanCurveConfig,
        power_rules: &PowerProfileRules,
        presets: &BTreeMap<String, Preset>,
    ) -> AllSettings {
        AllSettings {
            laptop_type: self.laptop_type.as_str().to_string(),
            has_four_zone_kb: self.has_four_zone_sysfs || self.enek5130.is_available(),
            has_enek5130_kb: self.enek5130.is_available(),
            available_features: self.available_features.clone(),
            version: DAEMON_VERSION.to_string(),
            driver_version: self.driver_version.clone(),
            modprobe_parameter: driver_mgr::detect_modprobe_parameter(),
            thermal_profile: self.get_thermal_profile().ok(),
            backlight_timeout: self.get_backlight_timeout().ok(),
            battery_calibration: self.get_battery_calibration().ok(),
            battery_limiter: self.get_battery_limiter().ok(),
            boot_animation_sound: self.get_boot_animation_sound().ok(),
            fan_speed: self.get_fan_speed().ok(),
            lcd_override: self.get_lcd_override().ok(),
            usb_charging: self.get_usb_charging().ok(),
            cpu_boost: self.get_cpu_boost().ok(),
            per_zone_mode: self.get_per_zone_mode().ok(),
            four_zone_mode: self.get_four_zone_mode().ok(),
            fan_curve: fan_curve.clone(),
            power_profile_rules: power_rules.clone(),
            power_source: damx_common::telemetry::detect_power_source(),
            presets: presets.clone(),
        }
    }

    pub fn build_health_report(&self) -> HealthReport {
        let driver_loaded = driver_mgr::is_module_loaded("linuwu_sense");
        let installed_for_kernel = driver_mgr::is_linuwu_installed_for_running_kernel();
        let acer_wmi_loaded = driver_mgr::is_module_loaded("acer_wmi");
        let kernel_version = fs::read_to_string("/proc/sys/kernel/osrelease")
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| "Unknown".to_string());

        let mut warnings = Vec::new();
        if !driver_loaded {
            if !installed_for_kernel {
                warnings.push(format!(
                    "linuwu_sense module is not installed for kernel {kernel_version}. Run 'sudo ./setup.sh 1' (or enable DKMS) to build it for this kernel."
                ));
            } else {
                warnings.push(
                    "linuwu_sense module is installed but not loaded. Click 'Restart Drivers' or run 'sudo modprobe linuwu_sense'."
                        .to_string(),
                );
            }
        }
        if acer_wmi_loaded {
            warnings.push(
                "Stock 'acer_wmi' kernel module is loaded and may conflict with linuwu_sense."
                    .to_string(),
            );
        }
        if driver_loaded && self.laptop_type == LaptopType::Unknown {
            warnings.push(
                "linuwu_sense is loaded but did not auto-detect Nitro/Predator quirks. Try forcing 'nitro_v4', 'predator_v4', or 'enable_all' in System & Internals."
                    .to_string(),
            );
        }

        HealthReport {
            driver_loaded,
            driver_module_installed_for_kernel: installed_for_kernel,
            acer_wmi_loaded,
            kernel_version,
            laptop_type: self.laptop_type.as_str().to_string(),
            base_path: self
                .base_path
                .as_ref()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default(),
            enek5130_device: self.enek5130.device_path_str(),
            restart_attempts: driver_mgr::read_restart_attempts(),
            warnings,
        }
    }
}
