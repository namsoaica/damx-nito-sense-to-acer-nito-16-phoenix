use damx_common::{
    AllSettings, DamxClient, FanCurveConfig, FourZoneMode, HealthReport, PerZoneMode,
    PowerProfileRules, Preset, TelemetryCollector, TelemetrySnapshot,
};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub enum WorkerCommand {
    RefreshAll,
    FetchLogs,
    SetThermalProfile(String),
    SetFanSpeed(u8, u8),
    SetFanCurve(FanCurveConfig),
    SetPowerProfileRules(PowerProfileRules),
    SetBatteryLimiter(bool),
    SetBatteryCalibration(bool),
    SetUsbCharging(u8),
    SetBacklightTimeout(bool),
    SetLcdOverride(bool),
    SetBootSound(bool),
    SetCpuBoost(bool),
    SetPerZone(PerZoneMode),
    SetFourZone(FourZoneMode),
    SavePreset(Preset),
    LoadPreset(String),
    DeletePreset(String),
    ForceModel(String),
    SetModprobeParam(String),
    ReloadDrivers,
    RestartDaemon,
}

#[derive(Debug)]
pub enum WorkerEvent {
    Telemetry(Box<TelemetrySnapshot>),
    SettingsLoaded {
        settings: Box<AllSettings>,
        health: Option<HealthReport>,
    },
    DaemonDisconnected(String),
    Logs(Vec<String>),
    Toast {
        ok: bool,
        message: String,
    },
}

pub struct BackendBridge {
    pub tx: Sender<WorkerCommand>,
    pub rx: Receiver<WorkerEvent>,
}

impl BackendBridge {
    pub fn spawn(ctx: egui::Context) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCommand>();
        let (evt_tx, evt_rx) = mpsc::channel::<WorkerEvent>();

        thread::spawn(move || {
            let client = DamxClient::default().with_timeout(Duration::from_secs(4));
            let mut local_telemetry = TelemetryCollector::new();

            // Initial fetch
            fetch_full_state(&client, &evt_tx);
            let _ = evt_tx.send(WorkerEvent::Telemetry(Box::new(local_telemetry.collect())));
            ctx.request_repaint();

            let mut last_tel = Instant::now();
            let mut last_settings = Instant::now();

            loop {
                // Drain pending UI commands first
                while let Ok(cmd) = cmd_rx.try_recv() {
                    handle_command(&client, cmd, &evt_tx);
                    ctx.request_repaint();
                }

                // Periodic live telemetry (every 1.0s — uses direct sysfs if daemon is down!)
                if last_tel.elapsed() >= Duration::from_secs(1) {
                    last_tel = Instant::now();
                    let snap = client
                        .get_telemetry()
                        .unwrap_or_else(|_| local_telemetry.collect());
                    if evt_tx.send(WorkerEvent::Telemetry(Box::new(snap))).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }

                // Periodic settings/health sync (every 4.0s — also auto-reconnects!)
                if last_settings.elapsed() >= Duration::from_secs(4) {
                    last_settings = Instant::now();
                    fetch_full_state(&client, &evt_tx);
                    ctx.request_repaint();
                }

                thread::sleep(Duration::from_millis(60));
            }
        });

        Self {
            tx: cmd_tx,
            rx: evt_rx,
        }
    }
}

fn fetch_full_state(client: &DamxClient, evt_tx: &Sender<WorkerEvent>) {
    match client.get_all_settings() {
        Ok(settings) => {
            let health = client.get_health().ok();
            let _ = evt_tx.send(WorkerEvent::SettingsLoaded {
                settings: Box::new(settings),
                health,
            });
        }
        Err(e) => {
            let _ = evt_tx.send(WorkerEvent::DaemonDisconnected(e.to_string()));
        }
    }
}

fn handle_command(client: &DamxClient, cmd: WorkerCommand, evt_tx: &Sender<WorkerEvent>) {
    let mut needs_refresh = true;
    let res: Result<String, String> = match cmd {
        WorkerCommand::RefreshAll => {
            fetch_full_state(client, evt_tx);
            return;
        }
        WorkerCommand::FetchLogs => {
            match client.get_logs(120) {
                Ok(lines) => {
                    let _ = evt_tx.send(WorkerEvent::Logs(lines));
                }
                Err(e) => {
                    let _ = evt_tx.send(WorkerEvent::Toast {
                        ok: false,
                        message: format!("Failed to fetch logs: {e}"),
                    });
                }
            }
            return;
        }
        WorkerCommand::SetThermalProfile(p) => client
            .set_thermal_profile(&p)
            .map(|_| format!("Thermal profile set to {p}"))
            .map_err(|e| e.to_string()),
        WorkerCommand::SetFanSpeed(c, g) => client
            .set_fan_speed(c, g)
            .map(|_| {
                if c == 0 && g == 0 {
                    "Fan control set to Auto".to_string()
                } else if c == 100 && g == 100 {
                    "Fan control set to Max (100%)".to_string()
                } else {
                    format!("Fan speed set to CPU {c}% / GPU {g}%")
                }
            })
            .map_err(|e| e.to_string()),
        WorkerCommand::SetFanCurve(cfg) => {
            let en = cfg.enabled;
            client
                .set_fan_curve(&cfg)
                .map(|_| {
                    if en {
                        "Custom fan curve enabled".to_string()
                    } else {
                        "Custom fan curve saved (disabled)".to_string()
                    }
                })
                .map_err(|e| e.to_string())
        }
        WorkerCommand::SetPowerProfileRules(rules) => client
            .set_power_profile_rules(&rules)
            .map(|_| "Power profile auto-switch rules saved".to_string())
            .map_err(|e| e.to_string()),
        WorkerCommand::SetBatteryLimiter(en) => client
            .set_battery_limiter(en)
            .map(|_| format!("80% Battery limiter {}", if en { "enabled" } else { "disabled" }))
            .map_err(|e| e.to_string()),
        WorkerCommand::SetBatteryCalibration(en) => client
            .set_battery_calibration(en)
            .map(|_| {
                if en {
                    "Battery calibration started".to_string()
                } else {
                    "Battery calibration stopped".to_string()
                }
            })
            .map_err(|e| e.to_string()),
        WorkerCommand::SetUsbCharging(level) => client
            .set_usb_charging(level)
            .map(|_| format!("USB power-off charging set to {level}%"))
            .map_err(|e| e.to_string()),
        WorkerCommand::SetBacklightTimeout(en) => client
            .set_backlight_timeout(en)
            .map(|_| format!("Backlight timeout {}", if en { "enabled" } else { "disabled" }))
            .map_err(|e| e.to_string()),
        WorkerCommand::SetLcdOverride(en) => client
            .set_lcd_override(en)
            .map(|_| format!("LCD overdrive {}", if en { "enabled" } else { "disabled" }))
            .map_err(|e| e.to_string()),
        WorkerCommand::SetBootSound(en) => client
            .set_boot_animation_sound(en)
            .map(|_| format!("Boot animation & sound {}", if en { "enabled" } else { "disabled" }))
            .map_err(|e| e.to_string()),
        WorkerCommand::SetCpuBoost(en) => client
            .set_cpu_boost(en)
            .map(|_| format!("CPU Turbo Boost {}", if en { "enabled" } else { "disabled" }))
            .map_err(|e| e.to_string()),
        WorkerCommand::SetPerZone(pz) => client
            .set_per_zone_mode(&pz)
            .map(|_| "Applied 4-zone keyboard colors".to_string())
            .map_err(|e| e.to_string()),
        WorkerCommand::SetFourZone(fz) => client
            .set_four_zone_mode(&fz)
            .map(|_| "Applied keyboard lighting effect".to_string())
            .map_err(|e| e.to_string()),
        WorkerCommand::SavePreset(p) => {
            let name = p.name.clone();
            client
                .save_preset(&p)
                .map(|_| format!("Saved preset '{name}'"))
                .map_err(|e| e.to_string())
        }
        WorkerCommand::LoadPreset(name) => client
            .load_preset(&name)
            .map(|_| format!("Loaded preset '{name}'"))
            .map_err(|e| e.to_string()),
        WorkerCommand::DeletePreset(name) => client
            .delete_preset(&name)
            .map(|_| format!("Deleted preset '{name}'"))
            .map_err(|e| e.to_string()),
        WorkerCommand::ForceModel(m) => {
            let r = match m.as_str() {
                "nitro_v4" => client.force_nitro_model(),
                "predator_v4" => client.force_predator_model(),
                _ => client.force_enable_all(),
            };
            r.map(|_| format!("Reloaded driver with {m}"))
                .map_err(|e| e.to_string())
        }
        WorkerCommand::SetModprobeParam(p) => {
            let r = if p.is_empty() {
                client.remove_modprobe_parameter()
            } else {
                client.set_modprobe_parameter(&p)
            };
            r.map(|_| {
                if p.is_empty() {
                    "Cleared permanent modprobe override".to_string()
                } else {
                    format!("Permanent modprobe parameter set to '{p}'")
                }
            })
            .map_err(|e| e.to_string())
        }
        WorkerCommand::ReloadDrivers => client
            .restart_drivers_and_daemon()
            .map(|_| "Linuwu-Sense driver reloaded".to_string())
            .map_err(|e| e.to_string()),
        WorkerCommand::RestartDaemon => {
            needs_refresh = false;
            client
                .restart_daemon()
                .map(|_| "Daemon restart requested".to_string())
                .map_err(|e| e.to_string())
        }
    };

    match res {
        Ok(msg) => {
            let _ = evt_tx.send(WorkerEvent::Toast {
                ok: true,
                message: msg,
            });
            if needs_refresh {
                fetch_full_state(client, evt_tx);
            }
        }
        Err(err) => {
            let _ = evt_tx.send(WorkerEvent::Toast {
                ok: false,
                message: err,
            });
        }
    }
}
