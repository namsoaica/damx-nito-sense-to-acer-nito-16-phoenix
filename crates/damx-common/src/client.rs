use crate::protocol::{Request, Response};
use crate::types::{
    AllSettings, FanCurveConfig, FourZoneMode, HealthReport, PerZoneMode, PowerProfileRules,
    Preset, TelemetrySnapshot,
};
use crate::SOCKET_PATH;
use anyhow::{anyhow, Context, Result};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct DamxClient {
    socket_path: PathBuf,
    timeout: Duration,
}

impl Default for DamxClient {
    fn default() -> Self {
        Self::new(SOCKET_PATH)
    }
}

impl DamxClient {
    pub fn new(socket_path: impl AsRef<Path>) -> Self {
        Self {
            socket_path: socket_path.as_ref().to_path_buf(),
            timeout: Duration::from_secs(5),
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn send(&self, request: &Request) -> Result<Response> {
        let mut stream = UnixStream::connect(&self.socket_path).with_context(|| {
            format!(
                "Cannot connect to DAMX daemon at {}",
                self.socket_path.display()
            )
        })?;
        stream.set_read_timeout(Some(self.timeout))?;
        stream.set_write_timeout(Some(self.timeout))?;

        let mut payload = serde_json::to_string(request)?;
        payload.push('\n');
        stream.write_all(payload.as_bytes())?;
        stream.flush()?;

        let mut buf = Vec::with_capacity(4096);
        let mut chunk = [0u8; 4096];
        loop {
            let n = stream
                .read(&mut chunk)
                .context("Failed reading response from DAMX daemon")?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.contains(&b'\n') || serde_json::from_slice::<Response>(&buf).is_ok() {
                break;
            }
        }
        if buf.is_empty() {
            return Err(anyhow!("DAMX daemon closed connection unexpectedly"));
        }

        let text = String::from_utf8_lossy(&buf);
        let first_line = text.lines().next().unwrap_or(text.as_ref()).trim();
        let resp: Response = serde_json::from_str(first_line)
            .with_context(|| format!("Invalid JSON response from daemon: {first_line}"))?;
        Ok(resp)
    }

    fn send_typed<T: DeserializeOwned>(&self, request: &Request) -> Result<T> {
        let resp = self.send(request)?;
        if !resp.success {
            return Err(anyhow!(
                "{}",
                resp.error.unwrap_or_else(|| "Daemon returned error".into())
            ));
        }
        let data = resp.data.unwrap_or(Value::Null);
        serde_json::from_value(data).context("Failed to deserialize daemon response data")
    }

    fn send_ok(&self, request: &Request) -> Result<()> {
        let resp = self.send(request)?;
        if !resp.success {
            return Err(anyhow!(
                "{}",
                resp.error.unwrap_or_else(|| "Daemon returned error".into())
            ));
        }
        Ok(())
    }

    pub fn ping(&self) -> Result<String> {
        #[derive(serde::Deserialize)]
        struct Ver {
            version: String,
        }
        let v: Ver = self.send_typed(&Request::new("get_version"))?;
        Ok(v.version)
    }

    pub fn get_all_settings(&self) -> Result<AllSettings> {
        self.send_typed(&Request::new("get_all_settings"))
    }

    pub fn get_telemetry(&self) -> Result<TelemetrySnapshot> {
        self.send_typed(&Request::new("get_telemetry"))
    }

    pub fn get_health(&self) -> Result<HealthReport> {
        self.send_typed(&Request::new("get_health"))
    }

    pub fn get_logs(&self, limit: usize) -> Result<Vec<String>> {
        #[derive(serde::Deserialize)]
        struct Logs {
            lines: Vec<String>,
        }
        let logs: Logs =
            self.send_typed(&Request::new("get_logs").with_param("limit", limit))?;
        Ok(logs.lines)
    }

    pub fn set_thermal_profile(&self, profile: &str) -> Result<()> {
        self.send_ok(&Request::new("set_thermal_profile").with_param("profile", profile))
    }

    pub fn set_fan_speed(&self, cpu: u8, gpu: u8) -> Result<()> {
        self.send_ok(
            &Request::new("set_fan_speed")
                .with_param("cpu", cpu)
                .with_param("gpu", gpu),
        )
    }

    pub fn set_fan_curve(&self, config: &FanCurveConfig) -> Result<()> {
        self.send_ok(&Request::new("set_fan_curve").with_param("config", config))
    }

    pub fn set_power_profile_rules(&self, rules: &PowerProfileRules) -> Result<()> {
        self.send_ok(&Request::new("set_power_profile_rules").with_param("rules", rules))
    }

    pub fn set_battery_limiter(&self, enabled: bool) -> Result<()> {
        self.send_ok(&Request::new("set_battery_limiter").with_param("enabled", enabled))
    }

    pub fn set_battery_calibration(&self, enabled: bool) -> Result<()> {
        self.send_ok(&Request::new("set_battery_calibration").with_param("enabled", enabled))
    }

    pub fn set_usb_charging(&self, level: u8) -> Result<()> {
        self.send_ok(&Request::new("set_usb_charging").with_param("level", level))
    }

    pub fn set_backlight_timeout(&self, enabled: bool) -> Result<()> {
        self.send_ok(&Request::new("set_backlight_timeout").with_param("enabled", enabled))
    }

    pub fn set_lcd_override(&self, enabled: bool) -> Result<()> {
        self.send_ok(&Request::new("set_lcd_override").with_param("enabled", enabled))
    }

    pub fn set_boot_animation_sound(&self, enabled: bool) -> Result<()> {
        self.send_ok(&Request::new("set_boot_animation_sound").with_param("enabled", enabled))
    }

    pub fn set_cpu_boost(&self, enabled: bool) -> Result<()> {
        self.send_ok(&Request::new("set_cpu_boost").with_param("enabled", enabled))
    }

    pub fn set_per_zone_mode(&self, mode: &PerZoneMode) -> Result<()> {
        self.send_ok(
            &Request::new("set_per_zone_mode")
                .with_param("zone1", &mode.zone1)
                .with_param("zone2", &mode.zone2)
                .with_param("zone3", &mode.zone3)
                .with_param("zone4", &mode.zone4)
                .with_param("brightness", mode.brightness),
        )
    }

    pub fn set_four_zone_mode(&self, mode: &FourZoneMode) -> Result<()> {
        self.send_ok(
            &Request::new("set_four_zone_mode")
                .with_param("mode", mode.mode)
                .with_param("speed", mode.speed)
                .with_param("brightness", mode.brightness)
                .with_param("direction", mode.direction)
                .with_param("red", mode.red)
                .with_param("green", mode.green)
                .with_param("blue", mode.blue),
        )
    }

    pub fn save_preset(&self, preset: &Preset) -> Result<()> {
        self.send_ok(&Request::new("save_preset").with_param("preset", preset))
    }

    pub fn load_preset(&self, name: &str) -> Result<()> {
        self.send_ok(&Request::new("load_preset").with_param("name", name))
    }

    pub fn delete_preset(&self, name: &str) -> Result<()> {
        self.send_ok(&Request::new("delete_preset").with_param("name", name))
    }

    pub fn force_nitro_model(&self) -> Result<()> {
        self.send_ok(&Request::new("force_nitro_model"))
    }

    pub fn force_predator_model(&self) -> Result<()> {
        self.send_ok(&Request::new("force_predator_model"))
    }

    pub fn force_enable_all(&self) -> Result<()> {
        self.send_ok(&Request::new("force_enable_all"))
    }

    pub fn set_modprobe_parameter(&self, param: &str) -> Result<()> {
        self.send_ok(&Request::new("set_modprobe_parameter").with_param("parameter", param))
    }

    pub fn remove_modprobe_parameter(&self) -> Result<()> {
        self.send_ok(&Request::new("remove_modprobe_parameter"))
    }

    pub fn restart_daemon(&self) -> Result<()> {
        self.send_ok(&Request::new("restart_daemon"))
    }

    pub fn restart_drivers_and_daemon(&self) -> Result<()> {
        self.send_ok(&Request::new("restart_drivers_and_daemon"))
    }
}
