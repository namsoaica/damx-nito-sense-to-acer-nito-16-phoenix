use crate::i18n::{profile_display_name, strings, Lang};
use crate::theme::{
    apply_theme, panel_frame, temp_color, ACCENT_COOL, ACCENT_NITRO, ACCENT_OK, ACCENT_WARN,
    BG_ELEVATED, BG_PANEL, BG_RAIL, BG_VOID, BORDER_HAIR, TEXT_MUTED, TEXT_PRIMARY,
};
use crate::widgets::{
    paint_fan_curve_graph, paint_fan_rotor, paint_keyboard_preview, paint_metric_bar,
    paint_temp_history_chart,
};
use crate::worker::{BackendBridge, WorkerCommand, WorkerEvent};
use damx_common::{
    format_hex_rgb, parse_hex_rgb, AllSettings, FanCurveConfig, FanCurvePoint, FanSpeed,
    FourZoneMode, HealthReport, LightingEffectMode, PerZoneMode, PowerProfileRules, Preset,
    TelemetrySnapshot, DAMX_VERSION, NITRO_KEY_CONFIG_PATH,
};
use egui::{Color32, CornerRadius, RichText, Stroke, Ui};
use std::collections::VecDeque;
use std::fs;
use std::process::Command;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Dashboard,
    Performance,
    Keyboard,
    Power,
    System,
}

struct Toast {
    ok: bool,
    message: String,
    created: Instant,
}

pub struct DamxApp {
    bridge: BackendBridge,
    tab: NavTab,
    lang: Lang,

    // Live data
    connected: bool,
    disconnect_reason: String,
    settings: AllSettings,
    health: Option<HealthReport>,
    telemetry: TelemetrySnapshot,
    cpu_temp_hist: VecDeque<f32>,
    gpu_temp_hist: VecDeque<f32>,
    logs: Vec<String>,
    toast: Option<Toast>,

    // Draft-sync control (prevents 4s background poll from clobbering user edits!)
    initialized_from_daemon: bool,
    force_sync_drafts: bool,

    // Editable UI state
    manual_cpu_fan: u8,
    manual_gpu_fan: u8,
    fan_curve_draft: FanCurveConfig,
    fan_curve_dirty: bool,
    power_rules_draft: PowerProfileRules,
    power_rules_dirty: bool,

    // Keyboard RGB drafts
    zone_colors: [[u8; 3]; 4],
    zone_brightness: u8,
    effect_mode: u8,
    effect_speed: u8,
    effect_brightness: u8,
    effect_direction: u8,
    effect_color: [u8; 3],
    preview_effect: bool,
    live_apply_rgb: bool,

    // Presets & Internals
    new_preset_name: String,
    selected_modprobe: String,
    nitro_service_active: Option<bool>,
    nitro_keycode: Option<u16>,
    logo_texture: Option<egui::TextureHandle>,
}

impl DamxApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_theme(&cc.egui_ctx);
        let bridge = BackendBridge::spawn(cc.egui_ctx.clone());
        let logo_texture = load_embedded_logo(&cc.egui_ctx);

        Self {
            bridge,
            tab: NavTab::Dashboard,
            lang: Lang::Vi,
            connected: false,
            disconnect_reason: "Connecting to DAMX daemon...".to_string(),
            settings: AllSettings::default(),
            health: None,
            telemetry: TelemetrySnapshot::default(),
            cpu_temp_hist: VecDeque::with_capacity(64),
            gpu_temp_hist: VecDeque::with_capacity(64),
            logs: Vec::new(),
            toast: None,
            initialized_from_daemon: false,
            force_sync_drafts: false,
            manual_cpu_fan: 50,
            manual_gpu_fan: 50,
            fan_curve_draft: FanCurveConfig::default(),
            fan_curve_dirty: false,
            power_rules_draft: PowerProfileRules::default(),
            power_rules_dirty: false,
            zone_colors: [
                [0x42, 0x87, 0xf5],
                [0xff, 0x57, 0x33],
                [0x33, 0xff, 0x57],
                [0xff, 0xff, 0x01],
            ],
            zone_brightness: 100,
            effect_mode: 2,
            effect_speed: 5,
            effect_brightness: 100,
            effect_direction: 1,
            effect_color: [0xe6, 0x39, 0x46],
            preview_effect: false,
            live_apply_rgb: true,
            new_preset_name: String::new(),
            selected_modprobe: String::new(),
            nitro_service_active: None,
            nitro_keycode: None,
            logo_texture,
        }
    }

    fn send(&self, cmd: WorkerCommand) {
        let _ = self.bridge.tx.send(cmd);
    }

    fn refresh_nitro_key_status(&mut self) {
        let active = Command::new("systemctl")
            .args(["is-active", "--quiet", "nitro-key-detection.service"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        self.nitro_service_active = Some(active);

        let key = fs::read_to_string(NITRO_KEY_CONFIG_PATH)
            .ok()
            .and_then(|c| {
                c.lines()
                    .find_map(|l| l.trim().strip_prefix("NITRO_KEY="))
                    .and_then(|v| v.trim().parse::<u16>().ok())
            });
        self.nitro_keycode = key;
    }

    fn current_per_zone_mode(&self) -> PerZoneMode {
        PerZoneMode {
            zone1: format_hex_rgb(
                self.zone_colors[0][0],
                self.zone_colors[0][1],
                self.zone_colors[0][2],
            ),
            zone2: format_hex_rgb(
                self.zone_colors[1][0],
                self.zone_colors[1][1],
                self.zone_colors[1][2],
            ),
            zone3: format_hex_rgb(
                self.zone_colors[2][0],
                self.zone_colors[2][1],
                self.zone_colors[2][2],
            ),
            zone4: format_hex_rgb(
                self.zone_colors[3][0],
                self.zone_colors[3][1],
                self.zone_colors[3][2],
            ),
            brightness: self.zone_brightness,
        }
    }

    fn current_four_zone_mode(&self) -> FourZoneMode {
        FourZoneMode {
            mode: self.effect_mode,
            speed: self.effect_speed,
            brightness: self.effect_brightness,
            direction: self.effect_direction,
            red: self.effect_color[0],
            green: self.effect_color[1],
            blue: self.effect_color[2],
        }
    }

    fn drain_events(&mut self) {
        while let Ok(evt) = self.bridge.rx.try_recv() {
            match evt {
                WorkerEvent::Telemetry(snap) => {
                    let snap = *snap;
                    if let Some(ct) = snap.cpu_temp_c {
                        if self.cpu_temp_hist.len() >= 60 {
                            self.cpu_temp_hist.pop_front();
                        }
                        self.cpu_temp_hist.push_back(ct);
                    }
                    if let Some(gt) = snap.gpu_temp_c {
                        if self.gpu_temp_hist.len() >= 60 {
                            self.gpu_temp_hist.pop_front();
                        }
                        self.gpu_temp_hist.push_back(gt);
                    }
                    self.telemetry = snap;
                }
                WorkerEvent::SettingsLoaded { settings, health } => {
                    let settings = *settings;
                    self.connected = true;
                    self.disconnect_reason.clear();

                    let sync_drafts = !self.initialized_from_daemon || self.force_sync_drafts;

                    if sync_drafts {
                        if let Some(fs) = settings.fan_speed {
                            if fs.cpu > 0 || fs.gpu > 0 {
                                self.manual_cpu_fan = fs.cpu;
                                self.manual_gpu_fan = fs.gpu;
                            }
                        }
                        if !self.fan_curve_dirty || self.force_sync_drafts {
                            self.fan_curve_draft = settings.fan_curve.clone();
                            self.fan_curve_dirty = false;
                        }
                        if !self.power_rules_dirty || self.force_sync_drafts {
                            self.power_rules_draft = settings.power_profile_rules.clone();
                            self.power_rules_dirty = false;
                        }
                        if let Some(ref pz_str) = settings.per_zone_mode {
                            if let Some(pz) = PerZoneMode::from_sysfs_string(pz_str) {
                                let hexes = [&pz.zone1, &pz.zone2, &pz.zone3, &pz.zone4];
                                for (i, h) in hexes.iter().enumerate() {
                                    if let Some((r, g, b)) = parse_hex_rgb(h) {
                                        self.zone_colors[i] = [r, g, b];
                                    }
                                }
                                self.zone_brightness = pz.brightness;
                            }
                        }
                        if let Some(ref fz_str) = settings.four_zone_mode {
                            if let Some(fz) = FourZoneMode::from_sysfs_string(fz_str) {
                                self.effect_mode = fz.mode;
                                self.effect_speed = fz.speed;
                                self.effect_brightness = fz.brightness;
                                self.effect_direction = fz.direction.clamp(1, 2);
                                self.effect_color = [fz.red, fz.green, fz.blue];
                            }
                        }
                        self.selected_modprobe = settings.modprobe_parameter.clone();
                        self.initialized_from_daemon = true;
                        self.force_sync_drafts = false;
                    }

                    self.settings = settings;
                    self.health = health;
                }
                WorkerEvent::DaemonDisconnected(reason) => {
                    self.connected = false;
                    self.disconnect_reason = reason;
                }
                WorkerEvent::Logs(lines) => {
                    self.logs = lines;
                }
                WorkerEvent::Toast { ok, message } => {
                    self.toast = Some(Toast {
                        ok,
                        message,
                        created: Instant::now(),
                    });
                }
            }
        }

        if let Some(ref t) = self.toast {
            if t.created.elapsed() > Duration::from_secs(5) {
                self.toast = None;
            }
        }
    }

    fn render_sidebar(&mut self, ctx: &egui::Context) {
        let s = strings(self.lang);
        egui::SidePanel::left("nav_rail")
            .resizable(false)
            .exact_width(216.0)
            .frame(
                egui::Frame::new()
                    .fill(BG_RAIL)
                    .stroke(Stroke::new(1.0_f32, BORDER_HAIR))
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                // Brand Header
                ui.horizontal(|ui| {
                    if let Some(ref tex) = self.logo_texture {
                        ui.add(egui::Image::new(tex).fit_to_exact_size(egui::vec2(34.0, 34.0)));
                    }
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("DAMX")
                                .size(19.0)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.label(
                            RichText::new(format!("Rust Edition v{DAMX_VERSION}"))
                                .size(11.0)
                                .color(TEXT_MUTED),
                        );
                    });
                });

                ui.add_space(14.0);
                ui.separator();
                ui.add_space(10.0);

                // Navigation buttons
                let items = [
                    (NavTab::Dashboard, s.nav_dashboard),
                    (NavTab::Performance, s.nav_performance),
                    (NavTab::Keyboard, s.nav_keyboard),
                    (NavTab::Power, s.nav_power),
                    (NavTab::System, s.nav_system),
                ];

                for (tab, label) in items {
                    let active = self.tab == tab;
                    let fill = if active { BG_ELEVATED } else { Color32::TRANSPARENT };
                    let stroke = if active {
                        Stroke::new(1.0_f32, ACCENT_NITRO)
                    } else {
                        Stroke::NONE
                    };
                    let text_col = if active { TEXT_PRIMARY } else { TEXT_MUTED };

                    let btn = egui::Button::new(RichText::new(label).size(13.5).color(text_col))
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(6))
                        .min_size(egui::vec2(ui.available_width(), 36.0));
                    if ui.add(btn).clicked() {
                        self.tab = tab;
                        if tab == NavTab::System {
                            self.refresh_nitro_key_status();
                            self.send(WorkerCommand::FetchLogs);
                        }
                    }
                    ui.add_space(3.0);
                }

                // Bottom status section
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.add_space(4.0);
                    // Language toggle
                    let lang_btn = egui::Button::new(
                        RichText::new(format!("Lang: {}", self.lang.label()))
                            .size(12.0)
                            .color(TEXT_MUTED),
                    )
                    .fill(BG_PANEL)
                    .min_size(egui::vec2(ui.available_width(), 28.0));
                    if ui.add(lang_btn).clicked() {
                        self.lang = self.lang.toggle();
                    }

                    ui.add_space(8.0);
                    // Connection & Driver status badges
                    panel_frame()
                        .fill(BG_VOID)
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            let (dot_col, status_txt) = if self.connected {
                                (ACCENT_OK, s.daemon_connected)
                            } else {
                                (ACCENT_NITRO, s.daemon_offline)
                            };
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("●").color(dot_col).size(11.0));
                                ui.label(RichText::new(status_txt).size(12.0).color(TEXT_PRIMARY));
                            });

                            let drv_ok = self
                                .health
                                .as_ref()
                                .map(|h| h.driver_loaded)
                                .unwrap_or(false);
                            let (drv_col, drv_txt) = if drv_ok {
                                (ACCENT_COOL, s.driver_loaded)
                            } else {
                                (ACCENT_WARN, s.driver_missing)
                            };
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("●").color(drv_col).size(11.0));
                                ui.label(RichText::new(drv_txt).size(11.5).color(TEXT_MUTED));
                            });

                            if !self.connected {
                                ui.add_space(6.0);
                                if ui.button(s.retry_connect).clicked() {
                                    self.send(WorkerCommand::RefreshAll);
                                }
                            }
                        });

                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(&self.telemetry.laptop_model)
                            .size(11.5)
                            .color(TEXT_MUTED),
                    );
                });
            });
    }

    fn render_banners(&mut self, ui: &mut Ui) {
        if let Some(ref t) = self.toast {
            let accent = if t.ok { ACCENT_OK } else { ACCENT_NITRO };
            egui::Frame::new()
                .fill(accent.gamma_multiply(0.14))
                .stroke(Stroke::new(1.0_f32, accent))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(if t.ok { "OK" } else { "ERROR" })
                                .strong()
                                .color(accent)
                                .monospace(),
                        );
                        ui.label(RichText::new(&t.message).color(TEXT_PRIMARY));
                    });
                });
            ui.add_space(8.0);
        }

        if !self.connected {
            egui::Frame::new()
                .fill(ACCENT_NITRO.gamma_multiply(0.14))
                .stroke(Stroke::new(1.0_f32, ACCENT_NITRO))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "DAMX Daemon offline ({}). Showing direct local telemetry.",
                                self.disconnect_reason
                            ))
                            .color(TEXT_PRIMARY),
                        );
                        if ui.button(strings(self.lang).retry_connect).clicked() {
                            self.send(WorkerCommand::RefreshAll);
                        }
                    });
                });
            ui.add_space(8.0);
        } else if let Some(ref health) = self.health {
            if !health.warnings.is_empty() {
                egui::Frame::new()
                    .fill(ACCENT_WARN.gamma_multiply(0.12))
                    .stroke(Stroke::new(1.0_f32, ACCENT_WARN))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        for w in &health.warnings {
                            ui.label(RichText::new(w).size(12.5).color(TEXT_PRIMARY));
                        }
                    });
                ui.add_space(8.0);
            }
        }
    }

    fn render_dashboard(&mut self, ui: &mut Ui, time_sec: f64) {
        let s = strings(self.lang);

        // Top row: CPU + GPU Telemetry cards
        ui.columns(2, |cols| {
            // CPU Card
            panel_frame().show(&mut cols[0], |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("CPU").strong().size(15.0).color(ACCENT_NITRO));
                    if let Some(mhz) = self.telemetry.cpu_freq_mhz {
                        ui.label(
                            RichText::new(format!("{:.2} GHz", mhz as f32 / 1000.0))
                                .monospace()
                                .size(12.0)
                                .color(TEXT_MUTED),
                        );
                    }
                    if let Some(ref gov) = self.telemetry.cpu_governor {
                        ui.label(
                            RichText::new(format!("[{gov}]"))
                                .monospace()
                                .size(11.0)
                                .color(ACCENT_COOL),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let t_str = self
                            .telemetry
                            .cpu_temp_c
                            .map(|c| format!("{c:.1}°C"))
                            .unwrap_or_else(|| "N/A".into());
                        let col = self
                            .telemetry
                            .cpu_temp_c
                            .map(temp_color)
                            .unwrap_or(TEXT_MUTED);
                        ui.label(RichText::new(t_str).monospace().size(20.0).strong().color(col));
                    });
                });
                ui.label(
                    RichText::new(&self.telemetry.cpu_name)
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
                ui.add_space(8.0);
                if let Some(ct) = self.telemetry.cpu_temp_c {
                    paint_metric_bar(ui, (ct - 20.0) / 85.0, temp_color(ct), 8.0);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Load").size(12.0).color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{:.1}%", self.telemetry.cpu_usage_pct))
                                .monospace()
                                .size(12.5),
                        );
                    });
                });
                paint_metric_bar(ui, self.telemetry.cpu_usage_pct / 100.0, ACCENT_NITRO, 6.0);
            });

            // GPU Card
            panel_frame().show(&mut cols[1], |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("GPU").strong().size(15.0).color(ACCENT_COOL));
                    if let Some(sys_t) = self.telemetry.system_temp_c {
                        ui.label(
                            RichText::new(format!("{}: {:.0}°C", s.system_temp, sys_t))
                                .monospace()
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let t_str = self
                            .telemetry
                            .gpu_temp_c
                            .map(|c| format!("{c:.1}°C"))
                            .unwrap_or_else(|| "N/A".into());
                        let col = self
                            .telemetry
                            .gpu_temp_c
                            .map(temp_color)
                            .unwrap_or(TEXT_MUTED);
                        ui.label(RichText::new(t_str).monospace().size(20.0).strong().color(col));
                    });
                });
                ui.label(
                    RichText::new(format!(
                        "{} ({})",
                        self.telemetry.gpu_name, self.telemetry.gpu_driver
                    ))
                    .size(12.0)
                    .color(TEXT_MUTED),
                );
                ui.add_space(8.0);
                if let Some(gt) = self.telemetry.gpu_temp_c {
                    paint_metric_bar(ui, (gt - 20.0) / 85.0, temp_color(gt), 8.0);
                } else {
                    paint_metric_bar(ui, 0.0, BORDER_HAIR, 8.0);
                }
                ui.add_space(6.0);
                let g_use = self.telemetry.gpu_usage_pct.unwrap_or(0.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Load").size(12.0).color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let u_str = self
                            .telemetry
                            .gpu_usage_pct
                            .map(|u| format!("{u:.0}%"))
                            .unwrap_or_else(|| "N/A".into());
                        ui.label(RichText::new(u_str).monospace().size(12.5));
                    });
                });
                paint_metric_bar(ui, g_use / 100.0, ACCENT_COOL, 6.0);
            });
        });

        ui.add_space(10.0);

        // Middle row: Thermal Chart + Fans/Battery
        ui.columns(2, |cols| {
            panel_frame().show(&mut cols[0], |ui| {
                ui.label(RichText::new(s.temp_history).strong().size(14.0));
                ui.add_space(6.0);
                paint_temp_history_chart(ui, &self.cpu_temp_hist, &self.gpu_temp_hist, 152.0);
            });

            panel_frame().show(&mut cols[1], |ui| {
                ui.label(RichText::new(s.fan_control).strong().size(14.0));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    paint_fan_rotor(ui, self.telemetry.cpu_fan_rpm, time_sec, ACCENT_NITRO);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("CPU Fan").size(11.5).color(TEXT_MUTED));
                        let rpm = self
                            .telemetry
                            .cpu_fan_rpm
                            .map(|r| format!("{r} RPM"))
                            .unwrap_or_else(|| "— RPM".into());
                        ui.label(RichText::new(rpm).monospace().strong().size(15.0));
                    });

                    ui.add_space(20.0);

                    paint_fan_rotor(ui, self.telemetry.gpu_fan_rpm, time_sec, ACCENT_COOL);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("GPU Fan").size(11.5).color(TEXT_MUTED));
                        let rpm = self
                            .telemetry
                            .gpu_fan_rpm
                            .map(|r| format!("{r} RPM"))
                            .unwrap_or_else(|| "— RPM".into());
                        ui.label(RichText::new(rpm).monospace().strong().size(15.0));
                    });
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    ui.label(RichText::new(s.battery_power).strong().size(13.5));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{}", self.telemetry.power_source))
                                .monospace()
                                .size(12.0)
                                .color(ACCENT_OK),
                        );
                    });
                });
                if self.telemetry.has_battery {
                    let pct = self.telemetry.battery_pct.unwrap_or(0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{pct}%  {}", self.telemetry.battery_status))
                                .monospace()
                                .size(13.0),
                        );
                        if let Some(w) = self.telemetry.battery_power_w {
                            ui.label(
                                RichText::new(format!("({w:.1} W)"))
                                    .monospace()
                                    .size(12.0)
                                    .color(TEXT_MUTED),
                            );
                        }
                        if let Some(h) = self.telemetry.battery_health_pct {
                            ui.label(
                                RichText::new(format!("• {h:.0}% health"))
                                    .monospace()
                                    .size(11.5)
                                    .color(ACCENT_COOL),
                            );
                        }
                        if let Some(ref rem) = self.telemetry.battery_time_remaining {
                            ui.label(
                                RichText::new(format!("• {rem}"))
                                    .monospace()
                                    .size(12.0)
                                    .color(TEXT_MUTED),
                            );
                        }
                    });
                    paint_metric_bar(ui, pct as f32 / 100.0, ACCENT_OK, 6.0);
                }
                ui.add_space(6.0);
                let mem_frac = if self.telemetry.mem_total_mb > 0 {
                    self.telemetry.mem_used_mb as f32 / self.telemetry.mem_total_mb as f32
                } else {
                    0.0
                };
                ui.label(
                    RichText::new(format!(
                        "RAM  {:.1} / {:.1} GiB",
                        self.telemetry.mem_used_mb as f32 / 1024.0,
                        self.telemetry.mem_total_mb as f32 / 1024.0
                    ))
                    .monospace()
                    .size(12.0)
                    .color(TEXT_MUTED),
                );
                paint_metric_bar(ui, mem_frac, ACCENT_COOL, 5.0);
            });
        });

        ui.add_space(10.0);

        // Bottom strip: Quick Thermal Profile + Quick Fan Mode
        ui.columns(2, |cols| {
            panel_frame().show(&mut cols[0], |ui| {
                ui.label(RichText::new(s.thermal_profile).strong().size(14.0));
                ui.add_space(6.0);
                self.render_profile_strip(ui);
            });

            panel_frame().show(&mut cols[1], |ui| {
                ui.label(RichText::new(s.quick_fan_mode).strong().size(14.0));
                ui.add_space(6.0);
                let has_fan = self.settings.has_feature("fan_speed");
                let cur = self.settings.fan_speed.unwrap_or_default();
                let is_curve = self.settings.fan_curve.enabled;
                let is_auto = !is_curve && cur.cpu == 0 && cur.gpu == 0;
                let is_max = !is_curve && cur.cpu == 100 && cur.gpu == 100;

                ui.add_enabled_ui(has_fan, |ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(s.fan_auto)
                                    .fill(if is_auto { ACCENT_COOL } else { BG_ELEVATED })
                                    .min_size(egui::vec2(96.0, 34.0)),
                            )
                            .clicked()
                        {
                            self.send(WorkerCommand::SetFanSpeed(0, 0));
                        }
                        if ui
                            .add(
                                egui::Button::new(s.fan_max)
                                    .fill(if is_max { ACCENT_NITRO } else { BG_ELEVATED })
                                    .min_size(egui::vec2(96.0, 34.0)),
                            )
                            .clicked()
                        {
                            self.send(WorkerCommand::SetFanSpeed(100, 100));
                        }
                        if ui
                            .add(
                                egui::Button::new(s.fan_curve_short)
                                    .fill(if is_curve { ACCENT_OK } else { BG_ELEVATED })
                                    .min_size(egui::vec2(110.0, 34.0)),
                            )
                            .clicked()
                        {
                            self.fan_curve_draft.enabled = !is_curve;
                            self.fan_curve_dirty = false;
                            self.send(WorkerCommand::SetFanCurve(self.fan_curve_draft.clone()));
                        }
                    });
                });
            });
        });
    }

    fn render_profile_strip(&mut self, ui: &mut Ui) {
        if let Some(tp) = self.settings.thermal_profile.clone() {
            ui.horizontal_wrapped(|ui| {
                for prof in &tp.available {
                    let active = tp.current == *prof;
                    let (label, desc) = profile_display_name(prof, self.lang);
                    let fill = if active { ACCENT_NITRO } else { BG_ELEVATED };
                    let btn = egui::Button::new(
                        RichText::new(label)
                            .strong()
                            .color(if active { Color32::WHITE } else { TEXT_PRIMARY }),
                    )
                    .fill(fill)
                    .corner_radius(CornerRadius::same(6))
                    .min_size(egui::vec2(116.0, 34.0));
                    if ui.add(btn).on_hover_text(desc).clicked() {
                        self.send(WorkerCommand::SetThermalProfile(prof.clone()));
                    }
                }
            });
            let (_, active_desc) = profile_display_name(&tp.current, self.lang);
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("{} — {active_desc}", tp.current))
                    .size(12.0)
                    .color(TEXT_MUTED),
            );
        } else {
            ui.label(
                RichText::new("No ACPI platform_profile detected.")
                    .size(12.5)
                    .color(TEXT_MUTED),
            );
        }
    }

    fn render_performance(&mut self, ui: &mut Ui) {
        let s = strings(self.lang);

        // 1. Thermal Profile + CPU Turbo Boost
        ui.columns(2, |cols| {
            panel_frame().show(&mut cols[0], |ui| {
                ui.label(RichText::new(s.thermal_profile).strong().size(15.0));
                ui.add_space(6.0);
                self.render_profile_strip(ui);
            });

            let has_boost = self.settings.has_feature("cpu_boost");
            panel_frame().show(&mut cols[1], |ui| {
                let mut boost = self.settings.cpu_boost.unwrap_or(true);
                if ui
                    .add_enabled(
                        has_boost,
                        egui::Checkbox::new(&mut boost, RichText::new(s.cpu_boost).strong().size(15.0)),
                    )
                    .changed()
                {
                    self.send(WorkerCommand::SetCpuBoost(boost));
                }
                ui.label(RichText::new(s.cpu_boost_desc).size(12.0).color(TEXT_MUTED));
                if let Some(mhz) = self.telemetry.cpu_freq_mhz {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "Clock: {:.2} GHz  |  Governor: {}",
                            mhz as f32 / 1000.0,
                            self.telemetry.cpu_governor.as_deref().unwrap_or("—")
                        ))
                        .monospace()
                        .size(12.0)
                        .color(ACCENT_COOL),
                    );
                }
            });
        });

        ui.add_space(10.0);

        // 2. Direct Fan Control Card
        let has_fan = self.settings.has_feature("fan_speed");
        panel_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(s.fan_control).strong().size(15.0));
                if !has_fan {
                    ui.label(
                        RichText::new(format!("({})", s.feature_unavailable))
                            .size(12.0)
                            .color(ACCENT_WARN),
                    );
                }
            });
            ui.add_space(6.0);

            ui.add_enabled_ui(has_fan, |ui| {
                let cur = self.settings.fan_speed.unwrap_or_default();
                let is_auto = !self.settings.fan_curve.enabled && cur.cpu == 0 && cur.gpu == 0;
                let is_max = !self.settings.fan_curve.enabled && cur.cpu == 100 && cur.gpu == 100;

                ui.horizontal(|ui| {
                    let auto_btn = egui::Button::new(s.fan_auto)
                        .fill(if is_auto { ACCENT_COOL } else { BG_ELEVATED })
                        .min_size(egui::vec2(100.0, 32.0));
                    if ui.add(auto_btn).clicked() {
                        self.send(WorkerCommand::SetFanSpeed(0, 0));
                    }

                    let max_btn = egui::Button::new(s.fan_max)
                        .fill(if is_max { ACCENT_NITRO } else { BG_ELEVATED })
                        .min_size(egui::vec2(100.0, 32.0));
                    if ui.add(max_btn).clicked() {
                        self.send(WorkerCommand::SetFanSpeed(100, 100));
                    }

                    let rpm_info = format!(
                        "Active: CPU {}% ({} RPM)  |  GPU {}% ({} RPM)",
                        cur.cpu,
                        self.telemetry
                            .cpu_fan_rpm
                            .map(|r| r.to_string())
                            .unwrap_or_else(|| "—".into()),
                        cur.gpu,
                        self.telemetry
                            .gpu_fan_rpm
                            .map(|r| r.to_string())
                            .unwrap_or_else(|| "—".into()),
                    );
                    ui.label(RichText::new(rpm_info).monospace().size(12.0).color(TEXT_MUTED));
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label("CPU Fan %:");
                    ui.add(egui::Slider::new(&mut self.manual_cpu_fan, 0..=100).suffix("%"));
                    ui.add_space(16.0);
                    ui.label("GPU Fan %:");
                    ui.add(egui::Slider::new(&mut self.manual_gpu_fan, 0..=100).suffix("%"));
                });
                ui.add_space(6.0);
                if ui.button(s.apply_fans).clicked() {
                    self.send(WorkerCommand::SetFanSpeed(
                        self.manual_cpu_fan,
                        self.manual_gpu_fan,
                    ));
                }
            });
        });

        ui.add_space(10.0);

        // 3. Custom Temperature Fan Curve Editor
        panel_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(s.fan_curve_title).strong().size(15.0));
                if ui
                    .checkbox(&mut self.fan_curve_draft.enabled, s.enable_fan_curve)
                    .changed()
                {
                    self.fan_curve_dirty = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(s.preset_gaming).clicked() {
                        let en = self.fan_curve_draft.enabled;
                        self.fan_curve_draft = FanCurveConfig::preset_gaming();
                        self.fan_curve_draft.enabled = en;
                        self.fan_curve_dirty = true;
                    }
                    if ui.small_button(s.preset_balanced).clicked() {
                        let en = self.fan_curve_draft.enabled;
                        self.fan_curve_draft = FanCurveConfig::preset_balanced();
                        self.fan_curve_draft.enabled = en;
                        self.fan_curve_dirty = true;
                    }
                    if ui.small_button(s.preset_silent).clicked() {
                        let en = self.fan_curve_draft.enabled;
                        self.fan_curve_draft = FanCurveConfig::preset_silent();
                        self.fan_curve_draft.enabled = en;
                        self.fan_curve_dirty = true;
                    }
                });
            });
            ui.label(RichText::new(s.fan_curve_desc).size(12.0).color(TEXT_MUTED));
            ui.add_space(8.0);

            ui.columns(2, |cols| {
                paint_fan_curve_graph(
                    &mut cols[0],
                    &self.fan_curve_draft.cpu_points,
                    self.telemetry.cpu_temp_c,
                    self.fan_curve_draft.critical_temp_c,
                    ACCENT_NITRO,
                    "CPU Curve",
                );
                cols[0].add_space(6.0);
                for (i, pt) in self.fan_curve_draft.cpu_points.iter_mut().enumerate() {
                    cols[0].horizontal(|ui| {
                        ui.label(RichText::new(format!("P{}", i + 1)).monospace().size(11.5));
                        if ui
                            .add(egui::DragValue::new(&mut pt.temp_c).range(30..=100).suffix("°C"))
                            .changed()
                        {
                            self.fan_curve_dirty = true;
                        }
                        if ui
                            .add(egui::DragValue::new(&mut pt.fan_pct).range(0..=100).suffix("%"))
                            .changed()
                        {
                            self.fan_curve_dirty = true;
                        }
                    });
                }
                cols[0].horizontal(|ui| {
                    if ui
                        .add_enabled(
                            self.fan_curve_draft.cpu_points.len() < 8,
                            egui::Button::new(s.add_point).small(),
                        )
                        .clicked()
                    {
                        self.fan_curve_draft.cpu_points.push(FanCurvePoint {
                            temp_c: 85,
                            fan_pct: 90,
                        });
                        self.fan_curve_dirty = true;
                    }
                    if ui
                        .add_enabled(
                            self.fan_curve_draft.cpu_points.len() > 2,
                            egui::Button::new(s.remove_point).small(),
                        )
                        .clicked()
                    {
                        self.fan_curve_draft.cpu_points.pop();
                        self.fan_curve_dirty = true;
                    }
                });

                paint_fan_curve_graph(
                    &mut cols[1],
                    &self.fan_curve_draft.gpu_points,
                    self.telemetry.gpu_temp_c,
                    self.fan_curve_draft.critical_temp_c,
                    ACCENT_COOL,
                    "GPU Curve",
                );
                cols[1].add_space(6.0);
                for (i, pt) in self.fan_curve_draft.gpu_points.iter_mut().enumerate() {
                    cols[1].horizontal(|ui| {
                        ui.label(RichText::new(format!("P{}", i + 1)).monospace().size(11.5));
                        if ui
                            .add(egui::DragValue::new(&mut pt.temp_c).range(30..=100).suffix("°C"))
                            .changed()
                        {
                            self.fan_curve_dirty = true;
                        }
                        if ui
                            .add(egui::DragValue::new(&mut pt.fan_pct).range(0..=100).suffix("%"))
                            .changed()
                        {
                            self.fan_curve_dirty = true;
                        }
                    });
                }
                cols[1].horizontal(|ui| {
                    if ui
                        .add_enabled(
                            self.fan_curve_draft.gpu_points.len() < 8,
                            egui::Button::new(s.add_point).small(),
                        )
                        .clicked()
                    {
                        self.fan_curve_draft.gpu_points.push(FanCurvePoint {
                            temp_c: 82,
                            fan_pct: 90,
                        });
                        self.fan_curve_dirty = true;
                    }
                    if ui
                        .add_enabled(
                            self.fan_curve_draft.gpu_points.len() > 2,
                            egui::Button::new(s.remove_point).small(),
                        )
                        .clicked()
                    {
                        self.fan_curve_draft.gpu_points.pop();
                        self.fan_curve_dirty = true;
                    }
                });
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(s.hysteresis);
                if ui
                    .add(
                        egui::DragValue::new(&mut self.fan_curve_draft.hysteresis_c)
                            .range(1..=10)
                            .suffix("°C"),
                    )
                    .changed()
                {
                    self.fan_curve_dirty = true;
                }
                ui.add_space(16.0);
                ui.label(s.failsafe_temp);
                if ui
                    .add(
                        egui::DragValue::new(&mut self.fan_curve_draft.critical_temp_c)
                            .range(75..=100)
                            .suffix("°C"),
                    )
                    .changed()
                {
                    self.fan_curve_dirty = true;
                }
                ui.add_space(16.0);
                if ui
                    .add_enabled(
                        has_fan,
                        egui::Button::new(RichText::new(s.save_fan_curve).strong())
                            .fill(ACCENT_NITRO),
                    )
                    .clicked()
                {
                    self.fan_curve_dirty = false;
                    self.send(WorkerCommand::SetFanCurve(self.fan_curve_draft.clone()));
                }
            });
        });

        ui.add_space(10.0);

        // 4. Auto AC/Battery Profile Switching
        panel_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(s.auto_power_switch).strong().size(15.0));
                if ui
                    .checkbox(&mut self.power_rules_draft.enabled, s.enable_auto_power)
                    .changed()
                {
                    self.power_rules_dirty = true;
                }
            });
            ui.label(RichText::new(s.auto_power_desc).size(12.0).color(TEXT_MUTED));
            ui.add_space(6.0);

            let choices = self
                .settings
                .thermal_profile
                .as_ref()
                .map(|t| t.available.clone())
                .unwrap_or_else(|| {
                    vec![
                        "low-power".into(),
                        "balanced".into(),
                        "performance".into(),
                    ]
                });

            ui.horizontal(|ui| {
                ui.label(s.ac_profile);
                egui::ComboBox::from_id_salt("ac_prof_cb")
                    .selected_text(&self.power_rules_draft.ac_profile)
                    .show_ui(ui, |ui| {
                        for c in &choices {
                            if ui
                                .selectable_value(&mut self.power_rules_draft.ac_profile, c.clone(), c)
                                .changed()
                            {
                                self.power_rules_dirty = true;
                            }
                        }
                    });

                ui.add_space(16.0);
                ui.label(s.battery_profile);
                egui::ComboBox::from_id_salt("bat_prof_cb")
                    .selected_text(&self.power_rules_draft.battery_profile)
                    .show_ui(ui, |ui| {
                        for c in &choices {
                            if ui
                                .selectable_value(
                                    &mut self.power_rules_draft.battery_profile,
                                    c.clone(),
                                    c,
                                )
                                .changed()
                            {
                                self.power_rules_dirty = true;
                            }
                        }
                    });

                ui.add_space(16.0);
                if ui.button(s.save_rules).clicked() {
                    self.power_rules_dirty = false;
                    self.send(WorkerCommand::SetPowerProfileRules(
                        self.power_rules_draft.clone(),
                    ));
                }
            });
        });
    }

    fn render_keyboard(&mut self, ui: &mut Ui, time_sec: f64) {
        let s = strings(self.lang);
        let has_kb = self.settings.has_four_zone_kb;

        // Interactive 4-Zone Visual Preview + Quick LED ON/OFF + Live Apply
        panel_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(s.kb_preview_title).strong().size(15.0));
                if !has_kb {
                    ui.label(
                        RichText::new(format!("({})", s.feature_unavailable))
                            .size(12.0)
                            .color(ACCENT_WARN),
                    );
                } else if self.settings.has_enek5130_kb {
                    ui.label(
                        RichText::new("ENEK5130 HID")
                            .monospace()
                            .size(11.5)
                            .color(ACCENT_OK),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.checkbox(&mut self.preview_effect, s.kb_preview_effect);
                    ui.checkbox(&mut self.live_apply_rgb, s.kb_live_apply);
                    if ui
                        .add_enabled(
                            has_kb,
                            egui::Button::new(s.kb_led_off).fill(BG_ELEVATED).small(),
                        )
                        .clicked()
                    {
                        self.zone_brightness = 0;
                        self.effect_brightness = 0;
                        self.send(WorkerCommand::SetPerZone(self.current_per_zone_mode()));
                    }
                    if ui
                        .add_enabled(
                            has_kb,
                            egui::Button::new(RichText::new(s.kb_led_on).color(Color32::WHITE))
                                .fill(ACCENT_OK.gamma_multiply(0.8))
                                .small(),
                        )
                        .clicked()
                    {
                        self.zone_brightness = 100;
                        self.effect_brightness = 100;
                        if self.preview_effect {
                            self.send(WorkerCommand::SetFourZone(self.current_four_zone_mode()));
                        } else {
                            self.send(WorkerCommand::SetPerZone(self.current_per_zone_mode()));
                        }
                    }
                });
            });

            if let Some(ref hw_pz) = self.settings.per_zone_mode {
                ui.label(
                    RichText::new(format!("HW: {hw_pz}"))
                        .monospace()
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
            }

            if (!self.preview_effect && self.zone_brightness == 0)
                || (self.preview_effect && self.effect_brightness == 0)
            {
                ui.add_space(4.0);
                egui::Frame::new()
                    .fill(ACCENT_WARN.gamma_multiply(0.14))
                    .stroke(Stroke::new(1.0_f32, ACCENT_WARN))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.label(RichText::new(s.kb_zero_brightness_warn).size(12.0).color(ACCENT_WARN));
                    });
            }

            ui.add_space(6.0);

            let zcols = self
                .zone_colors
                .map(|[r, g, b]| Color32::from_rgb(r, g, b));
            let eff = if self.preview_effect {
                let [r, g, b] = self.effect_color;
                Some((
                    self.effect_mode,
                    self.effect_speed,
                    self.effect_direction,
                    Color32::from_rgb(r, g, b),
                ))
            } else {
                None
            };
            paint_keyboard_preview(
                ui,
                zcols,
                if self.preview_effect {
                    self.effect_brightness
                } else {
                    self.zone_brightness
                },
                eff,
                time_sec,
            );
        });

        ui.add_space(10.0);

        ui.columns(2, |cols| {
            // Left: Per-Zone Static Colors
            panel_frame().show(&mut cols[0], |ui| {
                ui.label(RichText::new(s.kb_per_zone).strong().size(14.5));
                ui.add_space(8.0);

                let mut zone_changed = false;
                ui.horizontal(|ui| {
                    for z in 0..4 {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(format!("Zone {}", z + 1)).size(12.0));
                            if ui.color_edit_button_srgb(&mut self.zone_colors[z]).changed() {
                                self.preview_effect = false;
                                if self.zone_brightness == 0 {
                                    self.zone_brightness = 100;
                                }
                                zone_changed = true;
                            }
                            let [r, g, b] = self.zone_colors[z];
                            ui.label(
                                RichText::new(format!("#{}", format_hex_rgb(r, g, b)))
                                    .monospace()
                                    .size(10.5)
                                    .color(TEXT_MUTED),
                            );
                        });
                        ui.add_space(10.0);
                    }
                });

                ui.add_space(8.0);
                // 8 Quick RGB presets
                ui.horizontal_wrapped(|ui| {
                    let presets: [(&str, [[u8; 3]; 4]); 7] = [
                        ("Nitro Red", [[230, 57, 70]; 4]),
                        ("Predator Cyan", [[56, 189, 248]; 4]),
                        (
                            "Phoenix Flame",
                            [[255, 40, 40], [255, 110, 20], [255, 190, 20], [255, 70, 120]],
                        ),
                        (
                            "Cyberpunk",
                            [[0, 240, 255], [130, 60, 255], [255, 30, 160], [255, 220, 30]],
                        ),
                        ("Matrix Green", [[34, 197, 94]; 4]),
                        (
                            "Vaporwave",
                            [[255, 113, 206], [185, 103, 255], [1, 205, 254], [5, 255, 161]],
                        ),
                        ("Warm White", [[255, 235, 205]; 4]),
                    ];
                    for (name, cols_arr) in presets {
                        if ui.small_button(name).clicked() {
                            self.zone_colors = cols_arr;
                            self.preview_effect = false;
                            if self.zone_brightness == 0 {
                                self.zone_brightness = 100;
                            }
                            zone_changed = true;
                        }
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(s.brightness);
                    let resp = ui.add(egui::Slider::new(&mut self.zone_brightness, 0..=100).suffix("%"));
                    if resp.changed() {
                        self.preview_effect = false;
                    }
                    if resp.drag_stopped() && self.live_apply_rgb {
                        zone_changed = true;
                    }
                });

                if zone_changed && self.live_apply_rgb && has_kb {
                    self.send(WorkerCommand::SetPerZone(self.current_per_zone_mode()));
                }

                ui.add_space(8.0);
                if ui
                    .add_enabled(
                        has_kb,
                        egui::Button::new(RichText::new(s.apply_zones).strong())
                            .fill(ACCENT_NITRO),
                    )
                    .clicked()
                {
                    self.send(WorkerCommand::SetPerZone(self.current_per_zone_mode()));
                }
            });

            // Right: Dynamic Lighting Effects
            panel_frame().show(&mut cols[1], |ui| {
                ui.label(RichText::new(s.kb_effects).strong().size(14.5));
                ui.add_space(8.0);

                let current_eff = LightingEffectMode::from_u8(self.effect_mode)
                    .unwrap_or(LightingEffectMode::Static);
                let eff_label = |m: LightingEffectMode| match self.lang {
                    Lang::En => m.name_en(),
                    Lang::Vi => m.name_vi(),
                };

                let mut eff_changed = false;
                ui.horizontal(|ui| {
                    ui.label(s.kb_effect_label);
                    egui::ComboBox::from_id_salt("rgb_effect_cb")
                        .selected_text(eff_label(current_eff))
                        .show_ui(ui, |ui| {
                            for m in LightingEffectMode::ALL {
                                if ui
                                    .selectable_value(&mut self.effect_mode, m as u8, eff_label(m))
                                    .changed()
                                {
                                    self.preview_effect = true;
                                    if self.effect_brightness == 0 {
                                        self.effect_brightness = 100;
                                    }
                                    eff_changed = true;
                                }
                            }
                        });
                });

                ui.add_space(6.0);
                if current_eff.supports_color() {
                    ui.horizontal(|ui| {
                        ui.label(s.kb_color_label);
                        if ui.color_edit_button_srgb(&mut self.effect_color).changed() {
                            self.preview_effect = true;
                            if self.effect_brightness == 0 {
                                self.effect_brightness = 100;
                            }
                            eff_changed = true;
                        }
                    });
                }

                ui.horizontal(|ui| {
                    ui.label(s.brightness);
                    let resp =
                        ui.add(egui::Slider::new(&mut self.effect_brightness, 0..=100).suffix("%"));
                    if resp.changed() {
                        self.preview_effect = true;
                    }
                    if resp.drag_stopped() && self.live_apply_rgb {
                        eff_changed = true;
                    }
                });

                if current_eff.supports_speed() {
                    ui.horizontal(|ui| {
                        ui.label(s.speed);
                        let resp = ui.add(egui::Slider::new(&mut self.effect_speed, 0..=9));
                        if resp.changed() {
                            self.preview_effect = true;
                        }
                        if resp.drag_stopped() && self.live_apply_rgb {
                            eff_changed = true;
                        }
                    });
                }

                if current_eff.supports_direction() {
                    ui.horizontal(|ui| {
                        ui.label(s.direction);
                        if ui
                            .radio_value(&mut self.effect_direction, 2, s.left_to_right)
                            .changed()
                        {
                            self.preview_effect = true;
                            eff_changed = true;
                        }
                        if ui
                            .radio_value(&mut self.effect_direction, 1, s.right_to_left)
                            .changed()
                        {
                            self.preview_effect = true;
                            eff_changed = true;
                        }
                    });
                }

                if eff_changed && self.live_apply_rgb && has_kb {
                    self.send(WorkerCommand::SetFourZone(self.current_four_zone_mode()));
                }

                ui.add_space(8.0);
                if ui
                    .add_enabled(
                        has_kb,
                        egui::Button::new(RichText::new(s.apply_effect).strong())
                            .fill(ACCENT_COOL),
                    )
                    .clicked()
                {
                    self.send(WorkerCommand::SetFourZone(self.current_four_zone_mode()));
                }
            });
        });

        ui.add_space(10.0);

        let has_to = self.settings.has_feature("backlight_timeout");
        panel_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                let mut val = self.settings.backlight_timeout.unwrap_or(false);
                if ui
                    .add_enabled(
                        has_to,
                        egui::Checkbox::new(&mut val, RichText::new(s.backlight_timeout).strong()),
                    )
                    .changed()
                {
                    self.send(WorkerCommand::SetBacklightTimeout(val));
                }
            });
            ui.label(
                RichText::new(s.backlight_timeout_desc)
                    .size(12.0)
                    .color(TEXT_MUTED),
            );
        });
    }

    fn render_power(&mut self, ui: &mut Ui) {
        let s = strings(self.lang);

        // Battery Health Summary Card
        if self.telemetry.has_battery {
            panel_frame().show(ui, |ui| {
                ui.label(RichText::new(s.battery_power).strong().size(15.0));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let pct = self.telemetry.battery_pct.unwrap_or(0);
                    ui.label(
                        RichText::new(format!("{pct}% ({})", self.telemetry.battery_status))
                            .monospace()
                            .strong()
                            .size(14.0),
                    );
                    if let Some(h) = self.telemetry.battery_health_pct {
                        ui.separator();
                        ui.label(
                            RichText::new(format!("{}: {h:.1}%", s.battery_health))
                                .monospace()
                                .color(ACCENT_OK),
                        );
                    }
                    if let Some(v) = self.telemetry.battery_voltage_v {
                        ui.separator();
                        ui.label(RichText::new(format!("{v:.2} V")).monospace().color(ACCENT_COOL));
                    }
                    if let Some(cyc) = self.telemetry.battery_cycles {
                        ui.separator();
                        ui.label(
                            RichText::new(format!("{}: {cyc}", s.battery_cycles))
                                .monospace()
                                .color(TEXT_MUTED),
                        );
                    }
                    if let Some(w) = self.telemetry.battery_power_w {
                        ui.separator();
                        ui.label(RichText::new(format!("{w:.1} W")).monospace().color(TEXT_MUTED));
                    }
                });
            });
            ui.add_space(10.0);
        }

        // Battery Limiter
        let has_lim = self.settings.has_feature("battery_limiter");
        panel_frame().show(ui, |ui| {
            let mut lim = self.settings.battery_limiter.unwrap_or(false);
            if ui
                .add_enabled(
                    has_lim,
                    egui::Checkbox::new(&mut lim, RichText::new(s.battery_limiter).strong().size(14.5)),
                )
                .changed()
            {
                self.send(WorkerCommand::SetBatteryLimiter(lim));
            }
            ui.label(RichText::new(s.battery_limiter_desc).size(12.0).color(TEXT_MUTED));
        });

        ui.add_space(10.0);

        // Battery Calibration
        let has_cal = self.settings.has_feature("battery_calibration");
        panel_frame().show(ui, |ui| {
            let active = self.settings.battery_calibration.unwrap_or(false);
            ui.horizontal(|ui| {
                ui.label(RichText::new(s.battery_calibration).strong().size(14.5));
                ui.label(
                    RichText::new(if active { s.active_label } else { s.idle_label })
                        .monospace()
                        .size(11.5)
                        .color(if active { ACCENT_WARN } else { TEXT_MUTED }),
                );
            });
            ui.label(
                RichText::new(s.battery_calibration_desc)
                    .size(12.0)
                    .color(TEXT_MUTED),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(has_cal && !active, egui::Button::new(s.start_calibration))
                    .clicked()
                {
                    self.send(WorkerCommand::SetBatteryCalibration(true));
                }
                if ui
                    .add_enabled(has_cal && active, egui::Button::new(s.stop_calibration))
                    .clicked()
                {
                    self.send(WorkerCommand::SetBatteryCalibration(false));
                }
            });
        });

        ui.add_space(10.0);

        // Power-off USB Charging
        let has_usb = self.settings.has_feature("usb_charging");
        panel_frame().show(ui, |ui| {
            ui.label(RichText::new(s.usb_charging).strong().size(14.5));
            ui.label(RichText::new(s.usb_charging_desc).size(12.0).color(TEXT_MUTED));
            ui.add_space(8.0);
            let cur_lvl = self.settings.usb_charging.unwrap_or(0);
            ui.add_enabled_ui(has_usb, |ui| {
                ui.horizontal(|ui| {
                    for (lvl, lbl) in [
                        (0, s.off_label),
                        (10, "10%"),
                        (20, "20%"),
                        (30, "30%"),
                    ] {
                        let btn = egui::Button::new(lbl)
                            .fill(if cur_lvl == lvl { ACCENT_COOL } else { BG_ELEVATED })
                            .min_size(egui::vec2(72.0, 30.0));
                        if ui.add(btn).clicked() {
                            self.send(WorkerCommand::SetUsbCharging(lvl));
                        }
                    }
                });
            });
        });

        ui.add_space(10.0);

        // LCD Override & Boot Sound
        ui.columns(2, |cols| {
            let has_lcd = self.settings.has_feature("lcd_override");
            panel_frame().show(&mut cols[0], |ui| {
                let mut lcd = self.settings.lcd_override.unwrap_or(false);
                if ui
                    .add_enabled(
                        has_lcd,
                        egui::Checkbox::new(&mut lcd, RichText::new(s.lcd_override).strong().size(14.0)),
                    )
                    .changed()
                {
                    self.send(WorkerCommand::SetLcdOverride(lcd));
                }
                ui.label(RichText::new(s.lcd_override_desc).size(12.0).color(TEXT_MUTED));
            });

            let has_boot = self.settings.has_feature("boot_animation_sound");
            panel_frame().show(&mut cols[1], |ui| {
                let mut boot = self.settings.boot_animation_sound.unwrap_or(false);
                if ui
                    .add_enabled(
                        has_boot,
                        egui::Checkbox::new(&mut boot, RichText::new(s.boot_sound).strong().size(14.0)),
                    )
                    .changed()
                {
                    self.send(WorkerCommand::SetBootSound(boot));
                }
                ui.label(RichText::new(s.boot_sound_desc).size(12.0).color(TEXT_MUTED));
            });
        });
    }

    fn render_system(&mut self, ctx: &egui::Context, ui: &mut Ui) {
        let s = strings(self.lang);

        // System Information & Diagnostics
        panel_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(s.diagnostics_title).strong().size(15.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(s.copy_diagnostics).clicked() {
                        let diag = serde_json::json!({
                            "settings": self.settings,
                            "telemetry": self.telemetry,
                            "health": self.health,
                            "nitro_service_active": self.nitro_service_active,
                            "nitro_keycode": self.nitro_keycode,
                        });
                        if let Ok(txt) = serde_json::to_string_pretty(&diag) {
                            ctx.copy_text(txt);
                            self.toast = Some(Toast {
                                ok: true,
                                message: "Diagnostics copied to clipboard".to_string(),
                                created: Instant::now(),
                            });
                        }
                    }
                    if ui.button(s.sync_from_hw).clicked() {
                        self.force_sync_drafts = true;
                        self.send(WorkerCommand::RefreshAll);
                    }
                });
            });
            ui.add_space(6.0);
            egui::Grid::new("sysinfo_grid")
                .num_columns(2)
                .spacing([24.0, 5.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Laptop Model").color(TEXT_MUTED));
                    ui.label(RichText::new(&self.telemetry.laptop_model).monospace());
                    ui.end_row();

                    ui.label(RichText::new("Detected Series").color(TEXT_MUTED));
                    ui.label(RichText::new(&self.settings.laptop_type).monospace());
                    ui.end_row();

                    ui.label(RichText::new("OS / Kernel").color(TEXT_MUTED));
                    ui.label(
                        RichText::new(format!(
                            "{} — {}",
                            self.telemetry.os_name, self.telemetry.kernel_version
                        ))
                        .monospace(),
                    );
                    ui.end_row();

                    ui.label(RichText::new("DAMX / Daemon / Driver").color(TEXT_MUTED));
                    ui.label(
                        RichText::new(format!(
                            "v{DAMX_VERSION} / v{} / {}",
                            self.settings.version, self.settings.driver_version
                        ))
                        .monospace(),
                    );
                    ui.end_row();

                    ui.label(RichText::new(s.nitro_key_status).color(TEXT_MUTED));
                    let nitro_str = match (self.nitro_service_active, self.nitro_keycode) {
                        (Some(true), Some(k)) => format!("Active (keycode {k})"),
                        (Some(true), None) => "Active (default keycode 425)".to_string(),
                        (Some(false), _) => "Inactive — run: sudo ./setup.sh --nitro-key".to_string(),
                        (None, _) => "Checking...".to_string(),
                    };
                    ui.label(RichText::new(nitro_str).monospace().size(12.0));
                    ui.end_row();

                    ui.label(RichText::new("Available Features").color(TEXT_MUTED));
                    ui.label(
                        RichText::new(self.settings.available_features.join(", "))
                            .monospace()
                            .size(12.0),
                    );
                    ui.end_row();
                });
        });

        ui.add_space(10.0);

        // User Presets Manager
        panel_frame().show(ui, |ui| {
            ui.label(RichText::new(s.presets).strong().size(15.0));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_preset_name)
                        .hint_text("e.g. Gaming, Silent Night, Travel...")
                        .desired_width(240.0),
                );
                if ui.button(s.save_current_preset).clicked() && !self.new_preset_name.trim().is_empty() {
                    let preset = Preset {
                        name: self.new_preset_name.trim().to_string(),
                        thermal_profile: self
                            .settings
                            .thermal_profile
                            .as_ref()
                            .map(|t| t.current.clone()),
                        fan_speed: self.settings.fan_speed.or(Some(FanSpeed {
                            cpu: self.manual_cpu_fan,
                            gpu: self.manual_gpu_fan,
                        })),
                        fan_curve_enabled: Some(self.settings.fan_curve.enabled),
                        battery_limiter: self.settings.battery_limiter,
                        per_zone_mode: Some(self.current_per_zone_mode()),
                        four_zone_mode: if self.preview_effect {
                            Some(self.current_four_zone_mode())
                        } else {
                            None
                        },
                    };
                    self.new_preset_name.clear();
                    self.send(WorkerCommand::SavePreset(preset));
                }
            });

            if !self.settings.presets.is_empty() {
                ui.add_space(8.0);
                let names: Vec<String> = self.settings.presets.keys().cloned().collect();
                for name in names {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&name).strong());
                        if ui.small_button(s.load_btn).clicked() {
                            self.force_sync_drafts = true;
                            self.send(WorkerCommand::LoadPreset(name.clone()));
                        }
                        if ui.small_button(s.delete_btn).clicked() {
                            self.send(WorkerCommand::DeletePreset(name));
                        }
                    });
                }
            }
        });

        ui.add_space(10.0);

        // Internals Manager
        panel_frame().show(ui, |ui| {
            ui.label(RichText::new(s.internals).strong().size(15.0));
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Force Nitro (nitro_v4)").clicked() {
                    self.force_sync_drafts = true;
                    self.send(WorkerCommand::ForceModel("nitro_v4".into()));
                }
                if ui.button("Force Predator (predator_v4)").clicked() {
                    self.force_sync_drafts = true;
                    self.send(WorkerCommand::ForceModel("predator_v4".into()));
                }
                if ui.button("Force Enable All").clicked() {
                    self.force_sync_drafts = true;
                    self.send(WorkerCommand::ForceModel("enable_all".into()));
                }
                ui.separator();
                if ui.button(s.reload_drivers).clicked() {
                    self.force_sync_drafts = true;
                    self.send(WorkerCommand::ReloadDrivers);
                }
                if ui.button(s.restart_daemon).clicked() {
                    self.send(WorkerCommand::RestartDaemon);
                }
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label("Permanent modprobe parameter:");
                let display = if self.selected_modprobe.is_empty() {
                    "None (Auto-detect)"
                } else {
                    self.selected_modprobe.as_str()
                };
                egui::ComboBox::from_id_salt("modprobe_cb")
                    .selected_text(display)
                    .show_ui(ui, |ui| {
                        for (val, lbl) in [
                            ("", "None (Auto-detect)"),
                            ("nitro_v4", "nitro_v4"),
                            ("predator_v4", "predator_v4"),
                            ("enable_all", "enable_all"),
                        ] {
                            if ui
                                .selectable_value(&mut self.selected_modprobe, val.to_string(), lbl)
                                .changed()
                            {
                                self.send(WorkerCommand::SetModprobeParam(val.to_string()));
                            }
                        }
                    });
            });
        });

        ui.add_space(10.0);

        // Embedded Live Daemon Logs Viewer
        panel_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(s.daemon_logs).strong().size(14.5));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(s.refresh_logs).clicked() {
                        self.send(WorkerCommand::FetchLogs);
                    }
                });
            });
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(BG_VOID)
                .stroke(Stroke::new(1.0_f32, BORDER_HAIR))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(180.0)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            if self.logs.is_empty() {
                                ui.label(
                                    RichText::new("No logs fetched yet. Click Refresh Logs.")
                                        .monospace()
                                        .size(11.5)
                                        .color(TEXT_MUTED),
                                );
                            } else {
                                for line in &self.logs {
                                    let col = if line.contains("[ERROR]") {
                                        ACCENT_NITRO
                                    } else if line.contains("[WARN]") {
                                        ACCENT_WARN
                                    } else {
                                        TEXT_PRIMARY
                                    };
                                    ui.label(RichText::new(line).monospace().size(11.0).color(col));
                                }
                            }
                        });
                });
        });
    }
}

impl eframe::App for DamxApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events();

        if self.tab == NavTab::Dashboard || (self.tab == NavTab::Keyboard && self.preview_effect) {
            ctx.request_repaint_after(Duration::from_millis(33));
        }

        let time_sec = ctx.input(|i| i.time);
        self.render_sidebar(ctx);

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_VOID).inner_margin(egui::Margin::same(18)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.render_banners(ui);
                    match self.tab {
                        NavTab::Dashboard => self.render_dashboard(ui, time_sec),
                        NavTab::Performance => self.render_performance(ui),
                        NavTab::Keyboard => self.render_keyboard(ui, time_sec),
                        NavTab::Power => self.render_power(ui),
                        NavTab::System => self.render_system(ctx, ui),
                    }
                });
            });
    }
}

fn load_embedded_logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let bytes = include_bytes!("../../../assets/iconTransparent.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture("damx_logo", color_img, egui::TextureOptions::LINEAR))
}
