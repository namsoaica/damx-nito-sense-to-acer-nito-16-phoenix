use crate::types::{PowerSource, TelemetrySnapshot};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Default)]
pub struct TelemetryCollector {
    prev_cpu_total: u64,
    prev_cpu_idle: u64,
    static_cpu_name: Option<String>,
    static_gpu_info: Option<(String, String, bool)>, // (name, driver, is_nvidia)
    static_laptop_model: Option<String>,
    static_kernel: Option<String>,
    static_os_name: Option<String>,
}

impl TelemetryCollector {
    pub fn new() -> Self {
        let mut c = Self {
            static_cpu_name: Some(read_cpu_name()),
            static_gpu_info: Some(detect_gpu_info()),
            static_laptop_model: Some(read_laptop_model()),
            static_kernel: Some(read_kernel_version()),
            static_os_name: Some(read_os_name()),
            ..Default::default()
        };
        // Prime CPU sample
        let _ = c.sample_cpu_usage();
        c
    }

    pub fn collect(&mut self) -> TelemetrySnapshot {
        let cpu_name = self
            .static_cpu_name
            .clone()
            .unwrap_or_else(read_cpu_name);
        let (gpu_name, gpu_driver, has_nvidia) = self
            .static_gpu_info
            .clone()
            .unwrap_or_else(detect_gpu_info);
        let laptop_model = self
            .static_laptop_model
            .clone()
            .unwrap_or_else(read_laptop_model);
        let kernel_version = self
            .static_kernel
            .clone()
            .unwrap_or_else(read_kernel_version);
        let os_name = self.static_os_name.clone().unwrap_or_else(read_os_name);

        let cpu_usage_pct = self.sample_cpu_usage();
        let cpu_temp_c = read_cpu_temp();
        let (cpu_freq_mhz, cpu_governor) = read_cpu_freq_and_governor();
        let (gpu_temp_c, gpu_usage_pct) = read_gpu_metrics(has_nvidia);
        let (cpu_fan_rpm, gpu_fan_rpm) = read_fan_rpms();
        let system_temp_c = read_system_temp();
        let (mem_used_mb, mem_total_mb) = read_memory_mb();
        let power_source = detect_power_source();
        let bat = read_battery_info();

        TelemetrySnapshot {
            cpu_name,
            cpu_usage_pct,
            cpu_temp_c,
            cpu_freq_mhz,
            cpu_governor,
            gpu_name,
            gpu_driver,
            gpu_usage_pct,
            gpu_temp_c,
            cpu_fan_rpm,
            gpu_fan_rpm,
            system_temp_c,
            mem_used_mb,
            mem_total_mb,
            has_battery: bat.has_battery,
            battery_pct: bat.pct,
            battery_status: bat.status,
            battery_power_w: bat.power_w,
            battery_time_remaining: bat.time_remaining,
            battery_health_pct: bat.health_pct,
            battery_cycles: bat.cycles,
            battery_voltage_v: bat.voltage_v,
            power_source,
            laptop_model,
            kernel_version,
            os_name,
        }
    }

    fn sample_cpu_usage(&mut self) -> f32 {
        let Ok(content) = fs::read_to_string("/proc/stat") else {
            return 0.0;
        };
        let Some(first_line) = content.lines().next() else {
            return 0.0;
        };
        let parts: Vec<u64> = first_line
            .split_whitespace()
            .skip(1)
            .filter_map(|s| s.parse::<u64>().ok())
            .collect();
        if parts.len() < 4 {
            return 0.0;
        }
        let idle = parts[3] + parts.get(4).copied().unwrap_or(0);
        let total: u64 = parts.iter().sum();

        let prev_total = self.prev_cpu_total;
        let prev_idle = self.prev_cpu_idle;
        self.prev_cpu_total = total;
        self.prev_cpu_idle = idle;

        if prev_total == 0 || total <= prev_total {
            return 0.0;
        }
        let dt = (total - prev_total) as f32;
        let di = idle.saturating_sub(prev_idle) as f32;
        ((dt - di) / dt * 100.0).clamp(0.0, 100.0)
    }
}

pub fn detect_power_source() -> PowerSource {
    let candidates = [
        "/sys/class/power_supply/ACAD/online",
        "/sys/class/power_supply/AC/online",
        "/sys/class/power_supply/ADP1/online",
        "/sys/class/power_supply/AC0/online",
        "/sys/class/power_supply/ADP0/online",
    ];
    for path in candidates {
        if let Ok(val) = fs::read_to_string(path) {
            match val.trim() {
                "1" => return PowerSource::Ac,
                "0" => return PowerSource::Battery,
                _ => {}
            }
        }
    }
    // Generic scan over /sys/class/power_supply for type == "Mains"
    if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Ok(t) = fs::read_to_string(p.join("type")) {
                if t.trim().eq_ignore_ascii_case("Mains") {
                    if let Ok(online) = fs::read_to_string(p.join("online")) {
                        return if online.trim() == "1" {
                            PowerSource::Ac
                        } else {
                            PowerSource::Battery
                        };
                    }
                }
            }
        }
    }
    PowerSource::Unknown
}

fn read_cpu_name() -> String {
    if let Ok(content) = fs::read_to_string("/proc/cpuinfo") {
        for line in content.lines() {
            if let Some(rest) = line.strip_prefix("model name") {
                if let Some((_, val)) = rest.split_once(':') {
                    let name = val.trim();
                    if !name.is_empty() {
                        return name.to_string();
                    }
                }
            }
        }
    }
    "Unknown CPU".to_string()
}

fn read_laptop_model() -> String {
    for path in [
        "/sys/class/dmi/id/product_name",
        "/sys/devices/virtual/dmi/id/product_name",
    ] {
        if let Ok(val) = fs::read_to_string(path) {
            let s = val.trim();
            if !s.is_empty() {
                return s.to_string();
            }
        }
    }
    "Acer Laptop".to_string()
}

fn read_kernel_version() -> String {
    fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "Unknown".to_string())
}

fn read_os_name() -> String {
    if let Ok(content) = fs::read_to_string("/etc/os-release") {
        for line in content.lines() {
            if let Some(rest) = line.strip_prefix("PRETTY_NAME=") {
                return rest.trim().trim_matches('"').to_string();
            }
        }
    }
    "Linux".to_string()
}

fn read_memory_mb() -> (u64, u64) {
    let Ok(content) = fs::read_to_string("/proc/meminfo") else {
        return (0, 0);
    };
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        }
    }
    let used_kb = total_kb.saturating_sub(avail_kb);
    (used_kb / 1024, total_kb / 1024)
}

fn list_hwmon_dirs() -> Vec<(String, PathBuf)> {
    let mut result = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/hwmon") else {
        return result;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = fs::read_to_string(path.join("name"))
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        result.push((name, path));
    }
    result
}

fn read_millideg(path: &Path) -> Option<f32> {
    let raw = fs::read_to_string(path).ok()?.trim().parse::<f32>().ok()?;
    let c = raw / 1000.0;
    if (0.0..=130.0).contains(&c) {
        Some(c)
    } else {
        None
    }
}

pub fn read_cpu_temp() -> Option<f32> {
    let hwmons = list_hwmon_dirs();
    // Priority order for accurate CPU die temperature: AMD k10temp/zenpower -> Intel coretemp -> ACPI
    let priority = ["k10temp", "zenpower", "coretemp", "cpu_thermal", "acpitz"];
    for target in priority {
        for (name, dir) in &hwmons {
            if name == target {
                // Prefer Tctl / Tdie / Package id 0 if labels exist
                for idx in 1..=6 {
                    let label_p = dir.join(format!("temp{idx}_label"));
                    if let Ok(label) = fs::read_to_string(label_p) {
                        let l = label.trim().to_ascii_lowercase();
                        if l.contains("tctl") || l.contains("tdie") || l.contains("package") {
                            if let Some(t) = read_millideg(&dir.join(format!("temp{idx}_input"))) {
                                return Some(t);
                            }
                        }
                    }
                }
                if let Some(t) = read_millideg(&dir.join("temp1_input")) {
                    return Some(t);
                }
            }
        }
    }
    // Fallback to thermal_zone0
    read_millideg(Path::new("/sys/class/thermal/thermal_zone0/temp"))
}

fn detect_gpu_info() -> (String, String, bool) {
    // Check NVIDIA first (Acer Nitro 16 often has RTX 4060/4070 dGPU + Radeon 780M iGPU)
    if let Ok(out) = Command::new("nvidia-smi")
        .args(["--query-gpu=name,driver_version", "--format=csv,noheader"])
        .output()
    {
        if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            if let Some(line) = stdout.lines().next() {
                let mut parts = line.splitn(2, ',');
                let name = parts.next().unwrap_or("NVIDIA GPU").trim().to_string();
                let drv = parts.next().unwrap_or("NVIDIA").trim().to_string();
                if !name.is_empty() {
                    return (name, format!("NVIDIA {drv}"), true);
                }
            }
        }
    }

    // Check DRM cards (amdgpu / i915 / xe)
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let fname_str = fname.to_string_lossy();
            if !fname_str.starts_with("card") || fname_str.contains('-') {
                continue;
            }
            let dev = entry.path().join("device");
            let driver = fs::read_link(dev.join("driver"))
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                .unwrap_or_default();
            if driver == "amdgpu" {
                let model = read_pci_gpu_label(&dev, "AMD Radeon Graphics");
                return (model, "amdgpu".to_string(), false);
            } else if driver == "i915" || driver == "xe" {
                let model = read_pci_gpu_label(&dev, "Intel Graphics");
                return (model, driver, false);
            }
        }
    }

    ("Integrated / Unknown GPU".to_string(), "Unknown".to_string(), false)
}

fn read_pci_gpu_label(dev: &Path, fallback: &str) -> String {
    if let Ok(uevent) = fs::read_to_string(dev.join("uevent")) {
        for line in uevent.lines() {
            if let Some(slot) = line.strip_prefix("PCI_SLOT_NAME=") {
                if let Ok(out) = Command::new("lspci").args(["-s", slot]).output() {
                    if out.status.success() {
                        let s = String::from_utf8_lossy(&out.stdout);
                        if let Some((_, desc)) = s.trim().split_once(": ") {
                            let cleaned = desc
                                .split("(rev")
                                .next()
                                .unwrap_or(desc)
                                .trim();
                            if !cleaned.is_empty() {
                                return cleaned.to_string();
                            }
                        }
                    }
                }
            }
        }
    }
    fallback.to_string()
}

pub fn read_gpu_metrics(has_nvidia: bool) -> (Option<f32>, Option<f32>) {
    if has_nvidia {
        if let Ok(out) = Command::new("nvidia-smi")
            .args([
                "--query-gpu=temperature.gpu,utilization.gpu",
                "--format=csv,noheader,nounits",
            ])
            .output()
        {
            if out.status.success() {
                let stdout = String::from_utf8_lossy(&out.stdout);
                if let Some(line) = stdout.lines().next() {
                    let parts: Vec<&str> = line.split(',').collect();
                    if parts.len() >= 2 {
                        let temp = parts[0].trim().parse::<f32>().ok();
                        let util = parts[1].trim().parse::<f32>().ok();
                        if temp.is_some() || util.is_some() {
                            return (temp, util);
                        }
                    }
                }
            }
        }
    }

    // AMD / DRM sysfs fallback (zero process forks!)
    let mut temp = None;
    let mut util = None;

    for (name, dir) in list_hwmon_dirs() {
        if name == "amdgpu" || name == "nouveau" || name == "i915" || name == "xe" {
            // Prefer edge or junction temp
            temp = read_millideg(&dir.join("temp1_input"))
                .or_else(|| read_millideg(&dir.join("temp2_input")));
            if temp.is_some() {
                break;
            }
        }
    }

    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let busy = entry.path().join("device/gpu_busy_percent");
            if let Ok(val) = fs::read_to_string(busy) {
                if let Ok(pct) = val.trim().parse::<f32>() {
                    util = Some(pct.clamp(0.0, 100.0));
                    break;
                }
            }
        }
    }

    (temp, util)
}

pub fn read_fan_rpms() -> (Option<u32>, Option<u32>) {
    let hwmons = list_hwmon_dirs();

    // Priority 1: Acer / Linuwu-Sense hwmon
    for (name, dir) in &hwmons {
        if name.contains("acer") || name.contains("linuwu") || name.contains("predator") || name.contains("nitro") {
            let f1 = read_u32_file(&dir.join("fan1_input"));
            let f2 = read_u32_file(&dir.join("fan2_input"));
            if f1.is_some() || f2.is_some() {
                return (f1, f2);
            }
        }
    }

    // Priority 2: Any hwmon exposing fan1_input / fan2_input
    for (_name, dir) in &hwmons {
        let f1 = read_u32_file(&dir.join("fan1_input"));
        let f2 = read_u32_file(&dir.join("fan2_input"));
        if f1.is_some() || f2.is_some() {
            return (f1, f2);
        }
    }

    (None, None)
}

fn read_cpu_freq_and_governor() -> (Option<u32>, Option<String>) {
    let freq_mhz = fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|khz| (khz / 1000) as u32);
    let governor = fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    (freq_mhz, governor)
}

fn read_system_temp() -> Option<f32> {
    let hwmons = list_hwmon_dirs();
    for (name, dir) in &hwmons {
        if name.contains("acer") || name.contains("linuwu") {
            if let Some(t) = read_millideg(&dir.join("temp3_input")) {
                return Some(t);
            }
        }
    }
    for (name, dir) in &hwmons {
        if name == "acpitz" {
            if let Some(t) = read_millideg(&dir.join("temp1_input")) {
                return Some(t);
            }
        }
    }
    None
}

fn read_u32_file(path: &Path) -> Option<u32> {
    fs::read_to_string(path).ok()?.trim().parse::<u32>().ok()
}

struct BatteryReading {
    has_battery: bool,
    pct: Option<u8>,
    status: String,
    power_w: Option<f32>,
    time_remaining: Option<String>,
    health_pct: Option<f32>,
    cycles: Option<u32>,
    voltage_v: Option<f32>,
}

fn read_battery_info() -> BatteryReading {
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
        return BatteryReading {
            has_battery: false,
            pct: None,
            status: "No Battery".to_string(),
            power_w: None,
            time_remaining: None,
            health_pct: None,
            cycles: None,
            voltage_v: None,
        };
    };

    for entry in entries.flatten() {
        let p = entry.path();
        let is_bat = fs::read_to_string(p.join("type"))
            .map(|t| t.trim().eq_ignore_ascii_case("Battery"))
            .unwrap_or(false);
        if !is_bat {
            continue;
        }
        let pct = fs::read_to_string(p.join("capacity"))
            .ok()
            .and_then(|s| s.trim().parse::<u8>().ok());
        let status = fs::read_to_string(p.join("status"))
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| "Unknown".to_string());

        let voltage_uv = fs::read_to_string(p.join("voltage_now"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok());
        let voltage_v = voltage_uv.map(|uv| (uv / 1_000_000.0) as f32);

        // Power draw in Watts
        let power_uw = fs::read_to_string(p.join("power_now"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .or_else(|| {
                let curr = fs::read_to_string(p.join("current_now"))
                    .ok()?
                    .trim()
                    .parse::<f64>()
                    .ok()?;
                let volt = voltage_uv?;
                Some((curr * volt) / 1_000_000.0)
            });

        let power_w = power_uw.map(|uw| (uw / 1_000_000.0) as f32);

        // Estimate remaining time
        let energy_now = fs::read_to_string(p.join("energy_now"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok());
        let energy_full = fs::read_to_string(p.join("energy_full"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok());
        let energy_design = fs::read_to_string(p.join("energy_full_design"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok());

        let charge_full = fs::read_to_string(p.join("charge_full"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok());
        let charge_design = fs::read_to_string(p.join("charge_full_design"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok());

        let health_pct = match (energy_full, energy_design) {
            (Some(full), Some(design)) if design > 0.0 => {
                Some(((full / design) * 100.0).clamp(0.0, 100.0) as f32)
            }
            _ => match (charge_full, charge_design) {
                (Some(full), Some(design)) if design > 0.0 => {
                    Some(((full / design) * 100.0).clamp(0.0, 100.0) as f32)
                }
                _ => None,
            },
        };

        let cycles = read_u32_file(&p.join("cycle_count"));

        let time_remaining = match (status.as_str(), power_uw, energy_now, energy_full) {
            ("Discharging", Some(pw), Some(now), _) if pw > 100_000.0 => {
                let hours = now / pw;
                Some(format_hours(hours))
            }
            ("Charging", Some(pw), Some(now), Some(full)) if pw > 100_000.0 && full > now => {
                let hours = (full - now) / pw;
                Some(format_hours(hours))
            }
            _ => None,
        };

        return BatteryReading {
            has_battery: true,
            pct,
            status,
            power_w,
            time_remaining,
            health_pct,
            cycles,
            voltage_v,
        };
    }

    BatteryReading {
        has_battery: false,
        pct: None,
        status: "No Battery".to_string(),
        power_w: None,
        time_remaining: None,
        health_pct: None,
        cycles: None,
        voltage_v: None,
    }
}

fn format_hours(hours: f64) -> String {
    let total_mins = (hours * 60.0).round().max(0.0) as u64;
    let h = total_mins / 60;
    let m = total_mins % 60;
    if h > 0 {
        format!("{h}h {m:02}m")
    } else {
        format!("{m}m")
    }
}
