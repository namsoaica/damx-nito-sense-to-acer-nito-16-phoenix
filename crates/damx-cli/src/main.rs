mod key_listener;

use anyhow::Result;
use clap::{Parser, Subcommand};
use damx_common::{
    parse_hex_rgb, DamxClient, FourZoneMode, PerZoneMode, DAMX_VERSION, SOCKET_PATH,
};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "damx-cli",
    version = DAMX_VERSION,
    about = "DAMX Rust CLI & native Nitro/PredatorSense key listener"
)]
struct Cli {
    /// Daemon Unix socket path
    #[arg(long, default_value = SOCKET_PATH, global = true)]
    socket: PathBuf,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Show hardware telemetry, active profile, fan speeds, and driver status
    Status {
        /// Output machine-readable JSON (ideal for Waybar / Polybar / scripts)
        #[arg(long)]
        json: bool,
    },
    /// Get or set ACPI thermal profile (low-power, quiet, balanced, balanced-performance, performance)
    Profile {
        /// New profile name to set (omit to show current & available profiles)
        name: Option<String>,
    },
    /// Control CPU & GPU fan speeds
    Fan {
        #[command(subcommand)]
        action: FanAction,
    },
    /// Control 4-zone RGB keyboard lighting
    Rgb {
        #[command(subcommand)]
        action: RgbAction,
    },
    /// Control battery health limiter (80%) and calibration
    Battery {
        #[command(subcommand)]
        action: BatteryAction,
    },
    /// Control hardware toggles (backlight timeout, LCD override, boot sound, USB charging)
    System {
        #[command(subcommand)]
        action: SystemAction,
    },
    /// Driver health diagnostics, reload, and modprobe overrides
    Driver {
        #[command(subcommand)]
        action: DriverAction,
    },
    /// Show recent daemon logs
    Logs {
        #[arg(short, long, default_value_t = 50)]
        limit: usize,
    },
    /// Capture the physical Nitro/PredatorSense keycode (native replacement for evtest)
    KeyDetect {
        #[arg(long, default_value_t = 30)]
        timeout: u64,
        #[arg(long)]
        save: bool,
    },
    /// Run the native Rust Nitro/PredatorSense hardware key listener daemon
    KeyListen {
        #[arg(long)]
        user: Option<String>,
        #[arg(long, default_value = "/usr/local/bin/DAMX")]
        bin: String,
    },
}

#[derive(Subcommand, Debug)]
enum FanAction {
    /// Show current fan speeds
    Get,
    /// Set fans to automatic mode (0, 0)
    Auto,
    /// Set fans to maximum turbo speed (100, 100)
    Max,
    /// Set independent CPU and GPU fan percentages (0-100)
    Set { cpu: u8, gpu: u8 },
}

#[derive(Subcommand, Debug)]
enum RgbAction {
    /// Set per-zone static hex colors (e.g. damx-cli rgb zone ff0000 00ff00 0000ff ffff00)
    Zone {
        zone1: String,
        zone2: String,
        zone3: String,
        zone4: String,
        #[arg(short, long, default_value_t = 100)]
        brightness: u8,
    },
    /// Set dynamic lighting effect (mode 0-7)
    Effect {
        /// 0=static 1=breathing 2=neon 3=wave 4=shifting 5=zoom 6=meteor 7=twinkling
        mode: u8,
        #[arg(short, long, default_value_t = 5)]
        speed: u8,
        #[arg(short, long, default_value_t = 100)]
        brightness: u8,
        /// 1=right-to-left, 2=left-to-right
        #[arg(short, long, default_value_t = 1)]
        direction: u8,
        /// Hex RGB color (e.g. e63946)
        #[arg(short, long, default_value = "e63946")]
        color: String,
    },
}

#[derive(Subcommand, Debug)]
enum BatteryAction {
    /// Enable or disable 80% battery charge limiter (on/off)
    Limiter { state: String },
    /// Start or stop battery calibration (start/stop)
    Calibration { state: String },
}

#[derive(Subcommand, Debug)]
enum SystemAction {
    BacklightTimeout { state: String },
    LcdOverride { state: String },
    BootSound { state: String },
    CpuBoost { state: String },
    /// 0 (off), 10, 20, or 30
    UsbCharging { level: u8 },
}

#[derive(Subcommand, Debug)]
enum DriverAction {
    Health,
    Reload,
    /// One-time force: nitro_v4, predator_v4, or enable_all
    Force { mode: String },
    /// Permanent modprobe override: nitro_v4, predator_v4, enable_all, or clear
    Modprobe { param: String },
}

fn parse_toggle(s: &str) -> Result<bool> {
    match s.to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "enable" | "start" => Ok(true),
        "0" | "off" | "false" | "disable" | "stop" => Ok(false),
        _ => anyhow::bail!("Invalid state '{s}'. Use on/off, true/false, or 1/0."),
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    // Key detection/listening run locally without requiring the daemon socket
    match &cli.command {
        Commands::KeyDetect { timeout, save } => {
            let code = key_listener::detect_nitro_key(*timeout, *save)?;
            println!("{code}");
            return Ok(());
        }
        Commands::KeyListen { user, bin } => {
            return key_listener::run_key_listener(user.clone(), bin.clone());
        }
        _ => {}
    }

    let client = DamxClient::new(&cli.socket);

    match cli.command {
        Commands::Status { json } => {
            let settings = client.get_all_settings()?;
            let telemetry = client.get_telemetry().ok();
            let health = client.get_health().ok();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "settings": settings,
                        "telemetry": telemetry,
                        "health": health,
                    }))?
                );
            } else {
                println!("DAMX Suite v{} (Daemon v{})", DAMX_VERSION, settings.version);
                if let Some(ref t) = telemetry {
                    println!("Model:     {} ({})", t.laptop_model, settings.laptop_type);
                    println!("Kernel:    {} | {}", t.kernel_version, t.os_name);
                    println!(
                        "CPU:       {} | {:.1}% | {}{}{}",
                        t.cpu_name,
                        t.cpu_usage_pct,
                        t.cpu_temp_c
                            .map(|c| format!("{c:.1}°C"))
                            .unwrap_or_else(|| "N/A".into()),
                        t.cpu_freq_mhz
                            .map(|m| format!(" @ {:.2} GHz", m as f32 / 1000.0))
                            .unwrap_or_default(),
                        t.cpu_governor
                            .as_deref()
                            .map(|g| format!(" ({g})"))
                            .unwrap_or_default(),
                    );
                    println!(
                        "GPU:       {} | {} | {}",
                        t.gpu_name,
                        t.gpu_usage_pct
                            .map(|u| format!("{u:.0}%"))
                            .unwrap_or_else(|| "N/A".into()),
                        t.gpu_temp_c
                            .map(|c| format!("{c:.1}°C"))
                            .unwrap_or_else(|| "N/A".into())
                    );
                    println!(
                        "Fans RPM:  CPU {} | GPU {}{}",
                        t.cpu_fan_rpm
                            .map(|r| format!("{r} RPM"))
                            .unwrap_or_else(|| "N/A".into()),
                        t.gpu_fan_rpm
                            .map(|r| format!("{r} RPM"))
                            .unwrap_or_else(|| "N/A".into()),
                        t.system_temp_c
                            .map(|c| format!(" | System: {c:.1}°C"))
                            .unwrap_or_default(),
                    );
                    if t.has_battery {
                        println!(
                            "Battery:   {}% ({}) | Power: {}{}{}{}",
                            t.battery_pct.unwrap_or(0),
                            t.battery_status,
                            t.power_source,
                            t.battery_power_w
                                .map(|w| format!(" | {w:.1}W"))
                                .unwrap_or_default(),
                            t.battery_health_pct
                                .map(|h| format!(" | Health: {h:.0}%"))
                                .unwrap_or_default(),
                            t.battery_voltage_v
                                .map(|v| format!(" ({v:.2}V)"))
                                .unwrap_or_default(),
                        );
                    }
                }
                if let Some(ref tp) = settings.thermal_profile {
                    println!(
                        "Profile:   {} (available: {})",
                        tp.current,
                        tp.available.join(", ")
                    );
                }
                println!("Driver:    {}", settings.driver_version);
                println!("Features:  {}", settings.available_features.join(", "));
                if let Some(ref h) = health {
                    for w in &h.warnings {
                        println!("WARNING:   {w}");
                    }
                }
            }
        }

        Commands::Profile { name } => match name {
            None => {
                let s = client.get_all_settings()?;
                if let Some(tp) = s.thermal_profile {
                    println!("Current:   {}", tp.current);
                    println!("Available: {}", tp.available.join(", "));
                } else {
                    println!("Thermal profile not supported on this device.");
                }
            }
            Some(p) => {
                client.set_thermal_profile(&p)?;
                println!("Thermal profile set to '{p}'.");
            }
        },

        Commands::Fan { action } => match action {
            FanAction::Get => {
                let s = client.get_all_settings()?;
                if let Some(fs) = s.fan_speed {
                    println!("CPU: {}% | GPU: {}%", fs.cpu, fs.gpu);
                } else {
                    println!("Fan speed control not available (is linuwu_sense loaded?).");
                }
            }
            FanAction::Auto => {
                client.set_fan_speed(0, 0)?;
                println!("Fan mode set to Auto (0%, 0%).");
            }
            FanAction::Max => {
                client.set_fan_speed(100, 100)?;
                println!("Fan mode set to Max (100%, 100%).");
            }
            FanAction::Set { cpu, gpu } => {
                client.set_fan_speed(cpu, gpu)?;
                println!("Fan speed set to CPU={cpu}%, GPU={gpu}%.");
            }
        },

        Commands::Rgb { action } => match action {
            RgbAction::Zone {
                zone1,
                zone2,
                zone3,
                zone4,
                brightness,
            } => {
                let mode = PerZoneMode {
                    zone1,
                    zone2,
                    zone3,
                    zone4,
                    brightness,
                };
                client.set_per_zone_mode(&mode)?;
                println!("Applied per-zone RGB colors (brightness={brightness}%).");
            }
            RgbAction::Effect {
                mode,
                speed,
                brightness,
                direction,
                color,
            } => {
                let (red, green, blue) = parse_hex_rgb(&color)
                    .ok_or_else(|| anyhow::anyhow!("Invalid hex color: {color}"))?;
                let cfg = FourZoneMode {
                    mode,
                    speed,
                    brightness,
                    direction,
                    red,
                    green,
                    blue,
                };
                client.set_four_zone_mode(&cfg)?;
                println!("Applied four-zone lighting effect (mode={mode}).");
            }
        },

        Commands::Battery { action } => match action {
            BatteryAction::Limiter { state } => {
                let en = parse_toggle(&state)?;
                client.set_battery_limiter(en)?;
                println!("Battery 80% limiter: {}", if en { "ON" } else { "OFF" });
            }
            BatteryAction::Calibration { state } => {
                let en = parse_toggle(&state)?;
                client.set_battery_calibration(en)?;
                println!(
                    "Battery calibration: {}",
                    if en { "STARTED" } else { "STOPPED" }
                );
            }
        },

        Commands::System { action } => match action {
            SystemAction::BacklightTimeout { state } => {
                let en = parse_toggle(&state)?;
                client.set_backlight_timeout(en)?;
                println!("Backlight timeout: {}", if en { "ON" } else { "OFF" });
            }
            SystemAction::LcdOverride { state } => {
                let en = parse_toggle(&state)?;
                client.set_lcd_override(en)?;
                println!("LCD overdrive: {}", if en { "ON" } else { "OFF" });
            }
            SystemAction::BootSound { state } => {
                let en = parse_toggle(&state)?;
                client.set_boot_animation_sound(en)?;
                println!(
                    "Boot animation & sound: {}",
                    if en { "ON" } else { "OFF" }
                );
            }
            SystemAction::CpuBoost { state } => {
                let en = parse_toggle(&state)?;
                client.set_cpu_boost(en)?;
                println!("CPU Turbo Boost: {}", if en { "ON" } else { "OFF" });
            }
            SystemAction::UsbCharging { level } => {
                client.set_usb_charging(level)?;
                println!("USB power-off charging threshold: {level}%");
            }
        },

        Commands::Driver { action } => match action {
            DriverAction::Health => {
                let h = client.get_health()?;
                println!("{}", serde_json::to_string_pretty(&h)?);
            }
            DriverAction::Reload => {
                client.restart_drivers_and_daemon()?;
                println!("Driver reload completed.");
            }
            DriverAction::Force { mode } => {
                match mode.as_str() {
                    "nitro_v4" | "nitro" => client.force_nitro_model()?,
                    "predator_v4" | "predator" => client.force_predator_model()?,
                    "enable_all" | "all" => client.force_enable_all()?,
                    _ => anyhow::bail!(
                        "Unknown force mode '{mode}'. Use nitro_v4, predator_v4, or enable_all."
                    ),
                }
                println!("Forced driver mode '{mode}'.");
            }
            DriverAction::Modprobe { param } => {
                if param == "clear" || param == "none" || param.is_empty() {
                    client.remove_modprobe_parameter()?;
                    println!("Removed permanent modprobe parameter.");
                } else {
                    client.set_modprobe_parameter(&param)?;
                    println!("Set permanent modprobe parameter to '{param}'.");
                }
            }
        },

        Commands::Logs { limit } => {
            let lines = client.get_logs(limit)?;
            for line in lines {
                println!("{line}");
            }
        }

        Commands::KeyDetect { .. } | Commands::KeyListen { .. } => unreachable!(),
    }

    Ok(())
}
