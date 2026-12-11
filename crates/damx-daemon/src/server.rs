use crate::driver_mgr;
use crate::log_ring::LogRing;
use crate::state::DaemonPersistentState;
use crate::sysfs::HardwareManager;
use anyhow::Result;
use damx_common::{
    FanCurveConfig, FourZoneMode, PerZoneMode, PowerProfileRules, PowerSource, Preset, Request,
    Response, TelemetryCollector, DAEMON_VERSION,
};
use serde_json::{json, Map, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;
use tokio::time::{self, Duration};

pub struct DaemonContext {
    pub hw: Mutex<HardwareManager>,
    pub state: Mutex<DaemonPersistentState>,
    pub telemetry: Mutex<TelemetryCollector>,
    pub log: LogRing,
    pub state_path: Option<PathBuf>,
}

impl DaemonContext {
    pub fn new(state_path: Option<PathBuf>, log: LogRing) -> Self {
        let mut hw = HardwareManager::discover(&log);
        let state = DaemonPersistentState::load(state_path.as_deref());

        // If linuwu_sense is installed for current kernel but not loaded yet, try loading cleanly once
        if !driver_mgr::is_module_loaded("linuwu_sense") {
            if driver_mgr::is_linuwu_installed_for_running_kernel() {
                let attempts = driver_mgr::read_restart_attempts();
                if attempts < driver_mgr::MAX_RESTART_ATTEMPTS {
                    let n = driver_mgr::increment_restart_attempts();
                    log.info(format!(
                        "linuwu_sense module is installed but not loaded; attempting load ({n}/{})",
                        driver_mgr::MAX_RESTART_ATTEMPTS
                    ));
                    if let Err(e) = driver_mgr::reload_driver(None, &log) {
                        log.warn(format!("Driver auto-load skipped/failed: {e}"));
                    } else {
                        hw = HardwareManager::discover(&log);
                    }
                }
            } else {
                log.warn(
                    "linuwu_sense module is not installed for the running kernel. Running with ACPI thermal_profile + telemetry only until driver is built for this kernel.",
                );
            }
        } else {
            driver_mgr::reset_restart_attempts();
        }

        // Restore persisted hardware preferences safely
        if let Some(limiter) = state.last_battery_limiter {
            if hw.has_feature("battery_limiter") {
                if let Err(e) = hw.set_battery_limiter(limiter) {
                    log.warn(format!("Could not restore battery_limiter={limiter}: {e}"));
                }
            }
        }
        if let Some(boost) = state.last_cpu_boost {
            if hw.has_feature("cpu_boost") {
                if let Err(e) = hw.set_cpu_boost(boost) {
                    log.warn(format!("Could not restore cpu_boost={boost}: {e}"));
                }
            }
        }
        if hw.enek5130.is_available() && !hw.has_four_zone_sysfs {
            if let Some(ref pz) = state.last_per_zone {
                let _ = hw.set_per_zone_mode(pz);
            } else if let Some(ref fz) = state.last_four_zone {
                let _ = hw.set_four_zone_mode(fz);
            }
        }

        Self {
            hw: Mutex::new(hw),
            state: Mutex::new(state),
            telemetry: Mutex::new(TelemetryCollector::new()),
            log,
            state_path,
        }
    }

    fn save_state(&self) {
        if let Ok(st) = self.state.lock() {
            if let Err(e) = st.save(self.state_path.as_deref()) {
                self.log
                    .warn(format!("Failed saving persistent state: {e}"));
            }
        }
    }

    pub fn handle_request(&self, req: Request) -> Response {
        let cmd = req.command.as_str();
        let params = &req.params;

        match cmd {
            "get_version" => Response::ok(json!({ "version": DAEMON_VERSION })),

            "get_supported_features" => {
                let hw = self.hw.lock().unwrap();
                Response::ok(json!({
                    "available_features": hw.available_features,
                    "laptop_type": hw.laptop_type.as_str(),
                    "has_four_zone_kb": hw.has_four_zone_sysfs || hw.enek5130.is_available(),
                    "has_enek5130_kb": hw.enek5130.is_available(),
                }))
            }

            "get_all_settings" => {
                let hw = self.hw.lock().unwrap();
                let st = self.state.lock().unwrap();
                let all =
                    hw.build_all_settings(&st.fan_curve, &st.power_profile_rules, &st.presets);
                match serde_json::to_value(all) {
                    Ok(v) => Response::ok(v),
                    Err(e) => Response::err(format!("Serialization error: {e}")),
                }
            }

            "get_telemetry" => {
                let mut tel = self.telemetry.lock().unwrap();
                let snap = tel.collect();
                match serde_json::to_value(snap) {
                    Ok(v) => Response::ok(v),
                    Err(e) => Response::err(format!("Telemetry serialization error: {e}")),
                }
            }

            "get_health" => {
                let hw = self.hw.lock().unwrap();
                let report = hw.build_health_report();
                match serde_json::to_value(report) {
                    Ok(v) => Response::ok(v),
                    Err(e) => Response::err(format!("Health serialization error: {e}")),
                }
            }

            "get_logs" => {
                let limit = get_u64(params, "limit").unwrap_or(100) as usize;
                let lines = self.log.recent(limit.clamp(1, 300));
                Response::ok(json!({ "lines": lines }))
            }

            // ---- Thermal profile ----
            "get_thermal_profile" => {
                let hw = self.hw.lock().unwrap();
                match hw.get_thermal_profile() {
                    Ok(info) => Response::ok(json!({
                        "current": info.current,
                        "available": info.available,
                    })),
                    Err(e) => Response::err(e.to_string()),
                }
            }

            "set_thermal_profile" => {
                let Some(profile) = get_str(params, "profile") else {
                    return Response::err("Missing parameter: profile");
                };
                let hw = self.hw.lock().unwrap();
                match hw.set_thermal_profile(profile) {
                    Ok(()) => {
                        self.log.info(format!("Thermal profile set to '{profile}'"));
                        Response::ok(json!({ "profile": profile }))
                    }
                    Err(e) => Response::err(e.to_string()),
                }
            }

            // ---- Fan speed ----
            "get_fan_speed" => {
                let hw = self.hw.lock().unwrap();
                match hw.get_fan_speed() {
                    Ok(fs) => Response::ok(json!({ "cpu": fs.cpu, "gpu": fs.gpu })),
                    Err(e) => Response::err(e.to_string()),
                }
            }

            "set_fan_speed" => {
                let Some(cpu) = get_u8(params, "cpu") else {
                    return Response::err("Missing or invalid parameter: cpu (0-100)");
                };
                let Some(gpu) = get_u8(params, "gpu") else {
                    return Response::err("Missing or invalid parameter: gpu (0-100)");
                };
                // Manual/Auto/Max fan speed explicitly disables custom fan curve to prevent conflict
                {
                    let mut st = self.state.lock().unwrap();
                    if st.fan_curve.enabled {
                        st.fan_curve.enabled = false;
                    }
                }
                let hw = self.hw.lock().unwrap();
                match hw.set_fan_speed(cpu, gpu) {
                    Ok(()) => {
                        drop(hw);
                        self.save_state();
                        self.log
                            .info(format!("Fan speed set to cpu={cpu}%, gpu={gpu}%"));
                        Response::ok(json!({ "cpu": cpu, "gpu": gpu }))
                    }
                    Err(e) => Response::err(e.to_string()),
                }
            }

            // ---- Custom Fan Curve (v2 Upgrade) ----
            "get_fan_curve" => {
                let st = self.state.lock().unwrap();
                Response::ok(serde_json::to_value(&st.fan_curve).unwrap_or(Value::Null))
            }

            "set_fan_curve" => {
                let Some(val) = params.get("config") else {
                    return Response::err("Missing parameter: config");
                };
                let config: FanCurveConfig = match serde_json::from_value(val.clone()) {
                    Ok(c) => c,
                    Err(e) => return Response::err(format!("Invalid fan curve config: {e}")),
                };
                if let Err(e) = config.validate() {
                    return Response::err(e);
                }
                let enabled = config.enabled;
                {
                    let mut st = self.state.lock().unwrap();
                    st.fan_curve = config;
                }
                self.save_state();
                if !enabled {
                    // Return fans to auto when turning off custom curve
                    let hw = self.hw.lock().unwrap();
                    if hw.has_feature("fan_speed") {
                        let _ = hw.set_fan_speed(0, 0);
                    }
                }
                self.log.info(format!(
                    "Custom fan curve updated (enabled={enabled})"
                ));
                Response::ok(json!({ "enabled": enabled }))
            }

            // ---- Auto AC/Battery Power Profile Rules (v2 Upgrade) ----
            "get_power_profile_rules" => {
                let st = self.state.lock().unwrap();
                Response::ok(serde_json::to_value(&st.power_profile_rules).unwrap_or(Value::Null))
            }

            "set_power_profile_rules" => {
                let Some(val) = params.get("rules") else {
                    return Response::err("Missing parameter: rules");
                };
                let rules: PowerProfileRules = match serde_json::from_value(val.clone()) {
                    Ok(r) => r,
                    Err(e) => return Response::err(format!("Invalid power profile rules: {e}")),
                };
                let apply_now = rules.enabled;
                let ac_p = rules.ac_profile.clone();
                let bat_p = rules.battery_profile.clone();
                {
                    let mut st = self.state.lock().unwrap();
                    st.power_profile_rules = rules;
                }
                self.save_state();
                if apply_now {
                    let src = damx_common::telemetry::detect_power_source();
                    let target = match src {
                        PowerSource::Ac => Some(ac_p.as_str()),
                        PowerSource::Battery => Some(bat_p.as_str()),
                        PowerSource::Unknown => None,
                    };
                    if let Some(p) = target {
                        let hw = self.hw.lock().unwrap();
                        let _ = hw.set_thermal_profile(p);
                    }
                }
                self.log.info(format!(
                    "Power profile auto-switch updated (enabled={apply_now}, ac={ac_p}, battery={bat_p})"
                ));
                Response::ok_empty()
            }

            // ---- Battery / Hardware Toggles ----
            "get_backlight_timeout" => self.wrap_bool(|hw| hw.get_backlight_timeout()),
            "set_backlight_timeout" => {
                let Some(en) = get_bool(params, "enabled") else {
                    return Response::err("Missing parameter: enabled");
                };
                let hw = self.hw.lock().unwrap();
                match hw.set_backlight_timeout(en) {
                    Ok(()) => {
                        self.log.info(format!("Backlight timeout set to {en}"));
                        Response::ok(json!({ "enabled": en }))
                    }
                    Err(e) => Response::err(e.to_string()),
                }
            }

            "get_battery_limiter" => self.wrap_bool(|hw| hw.get_battery_limiter()),
            "set_battery_limiter" => {
                let Some(en) = get_bool(params, "enabled") else {
                    return Response::err("Missing parameter: enabled");
                };
                let hw = self.hw.lock().unwrap();
                match hw.set_battery_limiter(en) {
                    Ok(()) => {
                        drop(hw);
                        self.state.lock().unwrap().last_battery_limiter = Some(en);
                        self.save_state();
                        self.log.info(format!("Battery 80% limiter set to {en}"));
                        Response::ok(json!({ "enabled": en }))
                    }
                    Err(e) => Response::err(e.to_string()),
                }
            }

            "get_battery_calibration" => self.wrap_bool(|hw| hw.get_battery_calibration()),
            "set_battery_calibration" => {
                let Some(en) = get_bool(params, "enabled") else {
                    return Response::err("Missing parameter: enabled");
                };
                let hw = self.hw.lock().unwrap();
                match hw.set_battery_calibration(en) {
                    Ok(()) => {
                        self.log.info(format!("Battery calibration set to {en}"));
                        Response::ok(json!({ "enabled": en }))
                    }
                    Err(e) => Response::err(e.to_string()),
                }
            }

            "get_boot_animation_sound" => self.wrap_bool(|hw| hw.get_boot_animation_sound()),
            "set_boot_animation_sound" => {
                let Some(en) = get_bool(params, "enabled") else {
                    return Response::err("Missing parameter: enabled");
                };
                let hw = self.hw.lock().unwrap();
                match hw.set_boot_animation_sound(en) {
                    Ok(()) => {
                        self.log
                            .info(format!("Boot animation & sound set to {en}"));
                        Response::ok(json!({ "enabled": en }))
                    }
                    Err(e) => Response::err(e.to_string()),
                }
            }

            "get_lcd_override" => self.wrap_bool(|hw| hw.get_lcd_override()),
            "set_lcd_override" => {
                let Some(en) = get_bool(params, "enabled") else {
                    return Response::err("Missing parameter: enabled");
                };
                let hw = self.hw.lock().unwrap();
                match hw.set_lcd_override(en) {
                    Ok(()) => {
                        self.log.info(format!("LCD override set to {en}"));
                        Response::ok(json!({ "enabled": en }))
                    }
                    Err(e) => Response::err(e.to_string()),
                }
            }

            "get_usb_charging" => {
                let hw = self.hw.lock().unwrap();
                match hw.get_usb_charging() {
                    Ok(level) => Response::ok(json!({ "level": level })),
                    Err(e) => Response::err(e.to_string()),
                }
            }
            "set_usb_charging" => {
                let Some(level) = get_u8(params, "level") else {
                    return Response::err("Missing parameter: level (0, 10, 20, or 30)");
                };
                let hw = self.hw.lock().unwrap();
                match hw.set_usb_charging(level) {
                    Ok(()) => {
                        self.log.info(format!("USB charging threshold set to {level}%"));
                        Response::ok(json!({ "level": level }))
                    }
                    Err(e) => Response::err(e.to_string()),
                }
            }

            "get_cpu_boost" => self.wrap_bool(|hw| hw.get_cpu_boost()),
            "set_cpu_boost" => {
                let Some(en) = get_bool(params, "enabled") else {
                    return Response::err("Missing parameter: enabled");
                };
                let hw = self.hw.lock().unwrap();
                match hw.set_cpu_boost(en) {
                    Ok(()) => {
                        drop(hw);
                        self.state.lock().unwrap().last_cpu_boost = Some(en);
                        self.save_state();
                        self.log.info(format!("CPU Turbo Boost set to {en}"));
                        Response::ok(json!({ "enabled": en }))
                    }
                    Err(e) => Response::err(e.to_string()),
                }
            }

            // ---- Keyboard RGB ----
            "get_per_zone_mode" => {
                let hw = self.hw.lock().unwrap();
                match hw.get_per_zone_mode() {
                    Ok(v) => Response::ok(json!({ "per_zone_mode": v })),
                    Err(e) => Response::err(e.to_string()),
                }
            }

            "set_per_zone_mode" => {
                let mode = PerZoneMode {
                    zone1: get_str(params, "zone1").unwrap_or("4287f5").to_string(),
                    zone2: get_str(params, "zone2").unwrap_or("ff5733").to_string(),
                    zone3: get_str(params, "zone3").unwrap_or("33ff57").to_string(),
                    zone4: get_str(params, "zone4").unwrap_or("ffff01").to_string(),
                    brightness: get_u8(params, "brightness").unwrap_or(100),
                };
                let mut hw = self.hw.lock().unwrap();
                match hw.set_per_zone_mode(&mode) {
                    Ok(()) => {
                        drop(hw);
                        {
                            let mut st = self.state.lock().unwrap();
                            st.last_per_zone = Some(mode.clone());
                            st.last_four_zone = None;
                        }
                        self.save_state();
                        self.log.info(format!(
                            "Per-zone keyboard RGB applied: {}",
                            mode.to_sysfs_string()
                        ));
                        Response::ok(json!({ "per_zone_mode": mode.to_sysfs_string() }))
                    }
                    Err(e) => Response::err(e.to_string()),
                }
            }

            "get_four_zone_mode" => {
                let hw = self.hw.lock().unwrap();
                match hw.get_four_zone_mode() {
                    Ok(v) => Response::ok(json!({ "four_zone_mode": v })),
                    Err(e) => Response::err(e.to_string()),
                }
            }

            "set_four_zone_mode" => {
                let mode = FourZoneMode {
                    mode: get_u8(params, "mode").unwrap_or(0),
                    speed: get_u8(params, "speed").unwrap_or(5),
                    brightness: get_u8(params, "brightness").unwrap_or(100),
                    direction: get_u8(params, "direction").unwrap_or(1),
                    red: get_u8(params, "red").unwrap_or(255),
                    green: get_u8(params, "green").unwrap_or(255),
                    blue: get_u8(params, "blue").unwrap_or(255),
                };
                let mut hw = self.hw.lock().unwrap();
                match hw.set_four_zone_mode(&mode) {
                    Ok(()) => {
                        drop(hw);
                        {
                            let mut st = self.state.lock().unwrap();
                            st.last_four_zone = Some(mode);
                            st.last_per_zone = None;
                        }
                        self.save_state();
                        self.log.info(format!(
                            "Four-zone keyboard effect applied: {}",
                            mode.to_sysfs_string()
                        ));
                        Response::ok(json!({ "four_zone_mode": mode.to_sysfs_string() }))
                    }
                    Err(e) => Response::err(e.to_string()),
                }
            }

            // ---- Presets (v2 Upgrade) ----
            "list_presets" => {
                let st = self.state.lock().unwrap();
                Response::ok(serde_json::to_value(&st.presets).unwrap_or(Value::Null))
            }

            "save_preset" => {
                let Some(val) = params.get("preset") else {
                    return Response::err("Missing parameter: preset");
                };
                let preset: Preset = match serde_json::from_value(val.clone()) {
                    Ok(p) => p,
                    Err(e) => return Response::err(format!("Invalid preset: {e}")),
                };
                if preset.name.trim().is_empty() {
                    return Response::err("Preset name cannot be empty");
                }
                let name = preset.name.trim().to_string();
                self.state.lock().unwrap().presets.insert(name.clone(), preset);
                self.save_state();
                self.log.info(format!("Saved preset '{name}'"));
                Response::ok(json!({ "name": name }))
            }

            "load_preset" => {
                let Some(name) = get_str(params, "name") else {
                    return Response::err("Missing parameter: name");
                };
                let preset = self.state.lock().unwrap().presets.get(name).cloned();
                let Some(preset) = preset else {
                    return Response::err(format!("Preset '{name}' not found"));
                };
                let mut hw = self.hw.lock().unwrap();
                if let Some(ref p) = preset.thermal_profile {
                    let _ = hw.set_thermal_profile(p);
                }
                if let Some(fs) = preset.fan_speed {
                    let _ = hw.set_fan_speed(fs.cpu, fs.gpu);
                }
                if let Some(lim) = preset.battery_limiter {
                    let _ = hw.set_battery_limiter(lim);
                }
                if let Some(ref pz) = preset.per_zone_mode {
                    let _ = hw.set_per_zone_mode(pz);
                } else if let Some(ref fz) = preset.four_zone_mode {
                    let _ = hw.set_four_zone_mode(fz);
                }
                drop(hw);
                if let Some(curve_en) = preset.fan_curve_enabled {
                    self.state.lock().unwrap().fan_curve.enabled = curve_en;
                    self.save_state();
                }
                self.log.info(format!("Loaded preset '{name}'"));
                Response::ok(json!({ "name": name }))
            }

            "delete_preset" => {
                let Some(name) = get_str(params, "name") else {
                    return Response::err("Missing parameter: name");
                };
                let removed = self.state.lock().unwrap().presets.remove(name).is_some();
                if removed {
                    self.save_state();
                    self.log.info(format!("Deleted preset '{name}'"));
                    Response::ok(json!({ "deleted": name }))
                } else {
                    Response::err(format!("Preset '{name}' not found"))
                }
            }

            // ---- Driver & Modprobe Internals (v1 compat + fixed!) ----
            "get_modprobe_parameter" => {
                let param = driver_mgr::detect_modprobe_parameter();
                Response::ok(json!({ "modprobe_parameter": param }))
            }

            "set_modprobe_parameter" => {
                let param = get_str(params, "parameter")
                    .or_else(|| get_str(params, "param"))
                    .unwrap_or("");
                self.apply_modprobe_and_reload(param)
            }
            "set_modprobe_parameter_nitro" => self.apply_modprobe_and_reload("nitro_v4"),
            "set_modprobe_parameter_predator" => self.apply_modprobe_and_reload("predator_v4"),
            "set_modprobe_parameter_enable_all" => self.apply_modprobe_and_reload("enable_all"),
            "remove_modprobe_parameter" => self.apply_modprobe_and_reload(""),

            "force_nitro_model" => self.reload_driver_in_place(Some("nitro_v4")),
            "force_predator_model" => self.reload_driver_in_place(Some("predator_v4")),
            "force_enable_all" => self.reload_driver_in_place(Some("enable_all")),

            "restart_drivers_and_daemon" => self.reload_driver_in_place(None),

            "restart_daemon" => {
                // First re-discover in place; if running under systemd, optionally restart
                let new_hw = HardwareManager::discover(&self.log);
                *self.hw.lock().unwrap() = new_hw;
                let _ = driver_mgr::trigger_systemd_restart(&self.log);
                Response::ok(json!({ "restarted": true }))
            }

            other => Response::err(format!("Unknown command: {other}")),
        }
    }

    fn wrap_bool(&self, f: impl FnOnce(&HardwareManager) -> Result<bool>) -> Response {
        let hw = self.hw.lock().unwrap();
        match f(&hw) {
            Ok(val) => Response::ok(json!({ "enabled": val })),
            Err(e) => Response::err(e.to_string()),
        }
    }

    fn reload_driver_in_place(&self, extra_param: Option<&str>) -> Response {
        match driver_mgr::reload_driver(extra_param, &self.log) {
            Ok(()) => {
                let new_hw = HardwareManager::discover(&self.log);
                let lt = new_hw.laptop_type.as_str().to_string();
                let feats = new_hw.available_features.clone();
                *self.hw.lock().unwrap() = new_hw;
                Response::ok(json!({
                    "reloaded": true,
                    "laptop_type": lt,
                    "available_features": feats,
                }))
            }
            Err(e) => {
                self.log.error(e.to_string());
                Response::err(e.to_string())
            }
        }
    }

    fn apply_modprobe_and_reload(&self, param: &str) -> Response {
        if let Err(e) = driver_mgr::write_modprobe_parameter(param, &self.log) {
            return Response::err(e.to_string());
        }
        // Best-effort live reload with new parameter
        let opt = if param.is_empty() { None } else { Some(param) };
        match driver_mgr::reload_driver(opt, &self.log) {
            Ok(()) => {
                let new_hw = HardwareManager::discover(&self.log);
                *self.hw.lock().unwrap() = new_hw;
                Response::ok(json!({ "modprobe_parameter": param, "reloaded": true }))
            }
            Err(e) => {
                // Config file was written even if driver isn't installed for this kernel yet
                self.log.warn(format!(
                    "Saved modprobe parameter '{param}', but live reload failed: {e}"
                ));
                Response::ok(json!({
                    "modprobe_parameter": param,
                    "reloaded": false,
                    "warning": e.to_string()
                }))
            }
        }
    }
}

pub async fn run_server(
    socket_path: &Path,
    ctx: Arc<DaemonContext>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Result<()> {
    if socket_path.exists() {
        let _ = std::fs::remove_file(socket_path);
    }
    if let Some(parent) = socket_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let listener = UnixListener::bind(socket_path)?;
    // Allow non-root GUI / CLI users to talk to the root daemon cleanly
    std::fs::set_permissions(socket_path, std::fs::Permissions::from_mode(0o666))?;

    ctx.log
        .info(format!("DAMX Daemon v{DAEMON_VERSION} listening on {}", socket_path.display()));

    // Spawn background monitor tasks
    let bg_ctx = Arc::clone(&ctx);
    let bg_shutdown = shutdown_rx.clone();
    tokio::spawn(async move {
        run_background_monitors(bg_ctx, bg_shutdown).await;
    });

    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            res = listener.accept() => {
                match res {
                    Ok((stream, _addr)) => {
                        let c = Arc::clone(&ctx);
                        tokio::spawn(async move {
                            if let Err(e) = handle_client(stream, c).await {
                                tracing::debug!("Client session closed: {e}");
                            }
                        });
                    }
                    Err(e) => {
                        ctx.log.warn(format!("Socket accept error: {e}"));
                    }
                }
            }
        }
    }

    ctx.log.info("Shutting down DAMX Daemon...");
    if socket_path.exists() {
        let _ = std::fs::remove_file(socket_path);
    }
    Ok(())
}

async fn handle_client(stream: UnixStream, ctx: Arc<DaemonContext>) -> Result<()> {
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut line = String::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<Request>(trimmed) {
            Ok(req) => {
                let ctx_clone = Arc::clone(&ctx);
                // Run sysfs/process operations off the async reactor thread
                tokio::task::spawn_blocking(move || ctx_clone.handle_request(req))
                    .await
                    .unwrap_or_else(|e| Response::err(format!("Internal task error: {e}")))
            }
            Err(e) => Response::err(format!("Invalid JSON format: {e}")),
        };

        let mut out = serde_json::to_string(&resp)?;
        out.push('\n');
        write_half.write_all(out.as_bytes()).await?;
        write_half.flush().await?;
    }
    Ok(())
}

async fn run_background_monitors(ctx: Arc<DaemonContext>, mut shutdown_rx: watch::Receiver<bool>) {
    let mut last_power = damx_common::telemetry::detect_power_source();
    let mut last_applied_cpu_fan: Option<u8> = None;
    let mut last_applied_gpu_fan: Option<u8> = None;
    let mut last_cpu_temp_trigger: f32 = 0.0;
    let mut last_gpu_temp_trigger: f32 = 0.0;
    let mut tick_count: u64 = 0;

    ctx.log
        .info(format!("Background monitor started (initial power: {last_power})"));

    let mut ticker = time::interval(Duration::from_secs(2));
    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            _ = ticker.tick() => {
                tick_count += 1;

                // 1. Power source change detection & auto-profile switching
                let current_power = damx_common::telemetry::detect_power_source();
                if current_power != last_power && current_power != PowerSource::Unknown {
                    ctx.log.info(format!("Power source changed: {last_power} -> {current_power}"));
                    last_power = current_power;
                    let rules = ctx.state.lock().unwrap().power_profile_rules.clone();
                    if rules.enabled {
                        let desired = match current_power {
                            PowerSource::Ac => rules.ac_profile.as_str(),
                            PowerSource::Battery => rules.battery_profile.as_str(),
                            PowerSource::Unknown => "",
                        };
                        if !desired.is_empty() {
                            let hw = ctx.hw.lock().unwrap();
                            match hw.set_thermal_profile(desired) {
                                Ok(()) => ctx.log.info(format!("Auto-switched thermal profile to '{desired}' on {current_power}")),
                                Err(e) => ctx.log.warn(format!("Auto-profile switch to '{desired}' failed: {e}")),
                            }
                        }
                    }
                }

                // 2. Custom Fan Curve control loop with hysteresis & emergency failsafe
                let curve = ctx.state.lock().unwrap().fan_curve.clone();
                if curve.enabled {
                    let snap = ctx.telemetry.lock().unwrap().collect();
                    let cpu_t = snap.cpu_temp_c.unwrap_or(50.0);
                    let gpu_t = snap.gpu_temp_c.unwrap_or(cpu_t);
                    let hyst = curve.hysteresis_c as f32;

                    let desired_cpu = FanCurveConfig::evaluate_curve(&curve.cpu_points, cpu_t, curve.critical_temp_c);
                    let desired_gpu = FanCurveConfig::evaluate_curve(&curve.gpu_points, gpu_t, curve.critical_temp_c);

                    let should_update_cpu = match last_applied_cpu_fan {
                        None => true,
                        Some(prev) => {
                            desired_cpu > prev
                                || (desired_cpu < prev && (last_cpu_temp_trigger - cpu_t) >= hyst)
                        }
                    };
                    let should_update_gpu = match last_applied_gpu_fan {
                        None => true,
                        Some(prev) => {
                            desired_gpu > prev
                                || (desired_gpu < prev && (last_gpu_temp_trigger - gpu_t) >= hyst)
                        }
                    };

                    if should_update_cpu || should_update_gpu {
                        let target_cpu = if should_update_cpu {
                            last_cpu_temp_trigger = cpu_t;
                            desired_cpu
                        } else {
                            last_applied_cpu_fan.unwrap_or(desired_cpu)
                        };
                        let target_gpu = if should_update_gpu {
                            last_gpu_temp_trigger = gpu_t;
                            desired_gpu
                        } else {
                            last_applied_gpu_fan.unwrap_or(desired_gpu)
                        };

                        let hw = ctx.hw.lock().unwrap();
                        if hw.has_feature("fan_speed") {
                            if let Err(e) = hw.set_fan_speed(target_cpu, target_gpu) {
                                ctx.log.warn(format!("Fan curve apply failed: {e}"));
                            } else {
                                last_applied_cpu_fan = Some(target_cpu);
                                last_applied_gpu_fan = Some(target_gpu);
                            }
                        }
                    }
                } else {
                    last_applied_cpu_fan = None;
                    last_applied_gpu_fan = None;
                }

                // 3. Hot-reload check every 10s if driver wasn't loaded initially
                if tick_count.is_multiple_of(5) {
                    let driver_now = driver_mgr::is_module_loaded("linuwu_sense");
                    let was_unknown = ctx.hw.lock().unwrap().base_path.is_none();
                    if driver_now && was_unknown {
                        ctx.log.info("Detected newly loaded linuwu_sense module; refreshing hardware capabilities...");
                        let new_hw = HardwareManager::discover(&ctx.log);
                        *ctx.hw.lock().unwrap() = new_hw;
                    }
                }
            }
        }
    }
}

fn get_str<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    map.get(key).and_then(|v| v.as_str())
}

fn get_u64(map: &Map<String, Value>, key: &str) -> Option<u64> {
    map.get(key).and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
    })
}

fn get_u8(map: &Map<String, Value>, key: &str) -> Option<u8> {
    get_u64(map, key).and_then(|v| u8::try_from(v).ok())
}

fn get_bool(map: &Map<String, Value>, key: &str) -> Option<bool> {
    map.get(key).and_then(|v| {
        v.as_bool().or_else(|| match v.as_u64() {
            Some(0) => Some(false),
            Some(1) => Some(true),
            _ => None,
        })
    })
}
