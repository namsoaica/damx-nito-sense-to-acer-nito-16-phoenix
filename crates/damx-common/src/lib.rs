pub mod client;
pub mod protocol;
pub mod telemetry;
pub mod types;

pub const DAMX_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const DAEMON_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const SOCKET_PATH: &str = "/var/run/DAMX.sock";
pub const RUNTIME_DIR: &str = "/run/damx";
pub const RESTART_COUNTER_PATH: &str = "/run/damx/restart_attempts";
pub const MODPROBE_CONFIG_PATH: &str = "/etc/modprobe.d/linuwu-sense.conf";
pub const STATE_CONFIG_PATH: &str = "/etc/damx/state.toml";
pub const NITRO_KEY_CONFIG_PATH: &str = "/etc/damx/nitro_key.conf";

pub const SYSFS_ACER_WMI_BASE: &str =
    "/sys/module/linuwu_sense/drivers/platform:acer-wmi/acer-wmi";
pub const SYSFS_PREDATOR_SENSE: &str =
    "/sys/module/linuwu_sense/drivers/platform:acer-wmi/acer-wmi/predator_sense";
pub const SYSFS_NITRO_SENSE: &str =
    "/sys/module/linuwu_sense/drivers/platform:acer-wmi/acer-wmi/nitro_sense";
pub const SYSFS_FOUR_ZONED_KB: &str =
    "/sys/module/linuwu_sense/drivers/platform:acer-wmi/acer-wmi/four_zoned_kb";
pub const SYSFS_PLATFORM_PROFILE: &str = "/sys/firmware/acpi/platform_profile";
pub const SYSFS_PLATFORM_PROFILE_CHOICES: &str = "/sys/firmware/acpi/platform_profile_choices";

pub use client::DamxClient;
pub use protocol::{Request, Response};
pub use telemetry::TelemetryCollector;
pub use types::*;
