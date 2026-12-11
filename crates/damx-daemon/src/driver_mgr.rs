use crate::log_ring::LogRing;
use anyhow::{anyhow, Result};
use damx_common::{MODPROBE_CONFIG_PATH, RESTART_COUNTER_PATH, RUNTIME_DIR};
use std::fs;
use std::path::Path;
use std::process::Command;

pub const MAX_RESTART_ATTEMPTS: u32 = 5;
const VALID_PARAMS: [&str; 4] = ["nitro_v4", "predator_v4", "enable_all", ""];

pub fn is_module_loaded(name: &str) -> bool {
    Path::new(&format!("/sys/module/{name}")).exists()
}

pub fn is_linuwu_installed_for_running_kernel() -> bool {
    let Ok(kver) = fs::read_to_string("/proc/sys/kernel/osrelease") else {
        return false;
    };
    let kver = kver.trim();
    let candidates = [
        format!("/lib/modules/{kver}/kernel/drivers/platform/x86/linuwu_sense.ko"),
        format!("/lib/modules/{kver}/kernel/drivers/platform/x86/linuwu_sense.ko.zst"),
        format!("/lib/modules/{kver}/kernel/drivers/platform/x86/linuwu_sense.ko.xz"),
        format!("/lib/modules/{kver}/extra/linuwu_sense.ko"),
        format!("/lib/modules/{kver}/extra/linuwu_sense.ko.zst"),
        format!("/lib/modules/{kver}/extra/linuwu_sense.ko.xz"),
        format!("/lib/modules/{kver}/updates/dkms/linuwu_sense.ko"),
        format!("/lib/modules/{kver}/updates/dkms/linuwu_sense.ko.zst"),
        format!("/lib/modules/{kver}/updates/dkms/linuwu_sense.ko.xz"),
    ];
    candidates.iter().any(|p| Path::new(p).exists())
}

pub fn read_restart_attempts() -> u32 {
    fs::read_to_string(RESTART_COUNTER_PATH)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0)
}

pub fn increment_restart_attempts() -> u32 {
    let next = read_restart_attempts().saturating_add(1);
    let _ = fs::create_dir_all(RUNTIME_DIR);
    let _ = fs::write(RESTART_COUNTER_PATH, next.to_string());
    next
}

pub fn reset_restart_attempts() {
    let _ = fs::remove_file(RESTART_COUNTER_PATH);
}

pub fn detect_modprobe_parameter() -> String {
    let Ok(content) = fs::read_to_string(MODPROBE_CONFIG_PATH) else {
        return String::new();
    };
    for p in ["nitro_v4", "predator_v4", "enable_all"] {
        if content.contains(p) {
            return p.to_string();
        }
    }
    String::new()
}

pub fn write_modprobe_parameter(param: &str, log: &LogRing) -> Result<()> {
    if !VALID_PARAMS.contains(&param) {
        return Err(anyhow!("Invalid modprobe parameter: '{param}'"));
    }
    if param.is_empty() {
        return remove_modprobe_parameter(log);
    }
    if let Some(parent) = Path::new(MODPROBE_CONFIG_PATH).parent() {
        fs::create_dir_all(parent)?;
    }
    let expected = format!("options linuwu_sense {param}=1\n");
    fs::write(MODPROBE_CONFIG_PATH, &expected)?;
    let actual = fs::read_to_string(MODPROBE_CONFIG_PATH)?;
    if actual.trim() != expected.trim() {
        return Err(anyhow!(
            "Failed verifying modprobe config: expected '{}', got '{}'",
            expected.trim(),
            actual.trim()
        ));
    }
    log.info(format!("Set permanent modprobe parameter: {param}"));
    Ok(())
}

pub fn remove_modprobe_parameter(log: &LogRing) -> Result<()> {
    if Path::new(MODPROBE_CONFIG_PATH).exists() {
        fs::remove_file(MODPROBE_CONFIG_PATH)?;
        log.info("Removed permanent modprobe parameter config");
    }
    Ok(())
}

/// Safely reloads `linuwu_sense` kernel module directly (without calling `sudo` as root!).
/// Fixes the v0.5.2 bug where `sudo rmmod linuwu_sense` failed whenever the module wasn't loaded.
pub fn reload_driver(extra_param: Option<&str>, log: &LogRing) -> Result<()> {
    if let Some(p) = extra_param {
        if !VALID_PARAMS.contains(&p) {
            return Err(anyhow!("Invalid driver parameter: '{p}'"));
        }
    }

    // 1. Unload linuwu_sense ONLY if currently loaded
    if is_module_loaded("linuwu_sense") {
        log.info("Unloading linuwu_sense kernel module...");
        let out = Command::new("rmmod").arg("linuwu_sense").output()?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(anyhow!("rmmod linuwu_sense failed: {}", err.trim()));
        }
    }

    // 2. Unload conflicting stock acer_wmi if loaded
    if is_module_loaded("acer_wmi") {
        log.info("Unloading conflicting stock acer_wmi kernel module...");
        let _ = Command::new("rmmod").arg("acer_wmi").output();
    }

    // 3. Load linuwu_sense (with optional parameter)
    let mut cmd = Command::new("modprobe");
    cmd.arg("linuwu_sense");
    if let Some(p) = extra_param {
        if !p.is_empty() {
            cmd.arg(format!("{p}=1"));
        }
    }
    log.info(format!(
        "Loading linuwu_sense kernel module (param={})...",
        extra_param.unwrap_or("none")
    ));
    let out = cmd.output()?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(anyhow!(
            "modprobe linuwu_sense failed: {}. If you recently updated your Linux kernel, rebuild/reinstall Linuwu-Sense via setup.sh.",
            err.trim()
        ));
    }

    reset_restart_attempts();
    log.info("Successfully loaded linuwu_sense kernel module");
    Ok(())
}

pub fn trigger_systemd_restart(log: &LogRing) -> Result<()> {
    log.info("Scheduling damx-daemon.service restart via systemd...");
    let out = Command::new("systemctl")
        .args(["restart", "--no-block", "damx-daemon.service"])
        .output()?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(anyhow!("systemctl restart failed: {}", err.trim()));
    }
    Ok(())
}
