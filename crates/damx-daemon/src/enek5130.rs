use anyhow::{anyhow, Result};
use damx_common::{parse_hex_rgb, FourZoneMode, PerZoneMode};
use std::fs::{self, OpenOptions};
use std::os::unix::io::AsRawFd;
use std::path::PathBuf;

/// Linux ioctl HIDIOCSFEATURE(len): _IOC(_IOC_WRITE|_IOC_READ, 'H', 0x06, len)
const fn hidiocsfeature(len: usize) -> libc::c_ulong {
    let dir: libc::c_ulong = 3; // _IOC_WRITE | _IOC_READ
    let ty: libc::c_ulong = b'H' as libc::c_ulong;
    let nr: libc::c_ulong = 0x06;
    let size: libc::c_ulong = len as libc::c_ulong;
    (dir << 30) | (size << 16) | (ty << 8) | nr
}

#[derive(Debug, Clone)]
pub struct Enek5130Controller {
    candidates: Vec<PathBuf>,
    active_device: Option<PathBuf>,
    last_per_zone: PerZoneMode,
    last_four_zone: FourZoneMode,
}

impl Default for Enek5130Controller {
    fn default() -> Self {
        Self::discover()
    }
}

#[derive(Debug, Clone, Copy)]
struct EnekReport {
    effect: u8,
    red: u8,
    green: u8,
    blue: u8,
    brightness: u8,
    speed: u8,
    direction: u8,
    zone_mask: u8,
}

impl Enek5130Controller {
    pub fn discover() -> Self {
        let candidates = find_enek5130_hid_candidates();
        let active_device = candidates.first().cloned();
        Self {
            candidates,
            active_device,
            last_per_zone: PerZoneMode::default(),
            last_four_zone: FourZoneMode::default(),
        }
    }

    pub fn is_available(&self) -> bool {
        !self.candidates.is_empty()
    }

    pub fn device_path_str(&self) -> Option<String> {
        self.active_device
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
    }

    pub fn get_per_zone(&self) -> PerZoneMode {
        self.last_per_zone.clone()
    }

    pub fn get_four_zone(&self) -> FourZoneMode {
        self.last_four_zone
    }

    fn send_feature_report(&mut self, cfg: EnekReport) -> Result<()> {
        if self.candidates.is_empty() {
            return Err(anyhow!("ENEK5130 HID RGB device not found"));
        }
        if cfg.brightness > 100 {
            return Err(anyhow!(
                "Invalid ENEK5130 brightness (0-100): {}",
                cfg.brightness
            ));
        }
        if cfg.zone_mask > 0x0f {
            return Err(anyhow!(
                "Invalid ENEK5130 zone mask (0x00-0x0f): {:#x}",
                cfg.zone_mask
            ));
        }

        // Confirmed Acer ENEK5130 packet format:
        // [0xa4, 0x21, effect, brightness, speed, direction, r, g, b, zone_mask, 0x00]
        let mut report: [u8; 11] = [
            0xa4,
            0x21,
            cfg.effect,
            cfg.brightness,
            cfg.speed,
            cfg.direction,
            cfg.red,
            cfg.green,
            cfg.blue,
            cfg.zone_mask,
            0x00,
        ];
        let req = hidiocsfeature(report.len());

        let mut last_err = None;
        for cand in &self.candidates {
            match OpenOptions::new().read(true).write(true).open(cand) {
                Ok(file) => {
                    let ret = unsafe {
                        libc::ioctl(file.as_raw_fd(), req as _, report.as_mut_ptr())
                    };
                    if ret >= 0 {
                        self.active_device = Some(cand.clone());
                        return Ok(());
                    } else {
                        let io_err = std::io::Error::last_os_error();
                        last_err = Some(format!("{}: {io_err}", cand.display()));
                    }
                }
                Err(e) => {
                    last_err = Some(format!("{}: {e}", cand.display()));
                }
            }
        }

        Err(anyhow!(
            "Failed sending ENEK5130 HID feature report: {}",
            last_err.unwrap_or_else(|| "no working hidraw candidate".into())
        ))
    }

    pub fn set_per_zone(&mut self, mode: &PerZoneMode) -> Result<()> {
        let zones = [&mode.zone1, &mode.zone2, &mode.zone3, &mode.zone4];
        let masks: [u8; 4] = [0x01, 0x02, 0x04, 0x08];
        for (hex, mask) in zones.iter().zip(masks.iter()) {
            let (r, g, b) =
                parse_hex_rgb(hex).ok_or_else(|| anyhow!("Invalid hex color: {hex}"))?;
            // Static zone color uses effect=0x02, speed=0, direction=0
            self.send_feature_report(EnekReport {
                effect: 0x02,
                red: r,
                green: g,
                blue: b,
                brightness: mode.brightness,
                speed: 0,
                direction: 0,
                zone_mask: *mask,
            })?;
        }
        self.last_per_zone = mode.clone();
        Ok(())
    }

    pub fn set_four_zone(&mut self, mode: &FourZoneMode) -> Result<()> {
        // Confirmed mapping for Acer Nitro ENEK5130:
        // 0 Static -> 0x02
        // 1 Breathing -> 0x04
        // 2 Neon -> 0x05
        // 3 Wave -> 0x07
        // 4 Shifting -> 0x07
        // 5 Zoom -> 0x09
        // 6 Meteor -> 0x0a
        // 7 Twinkling -> 0x0b
        let effect = match mode.mode {
            0 => 0x02,
            1 => 0x04,
            2 => 0x05,
            3 | 4 => 0x07,
            5 => 0x09,
            6 => 0x0a,
            7 => 0x0b,
            m => return Err(anyhow!("Invalid lighting mode: {m}")),
        };
        let speed = if mode.mode == 0 { 0 } else { mode.speed.min(9) };
        let dir = if matches!(mode.mode, 3 | 4) {
            mode.direction.clamp(1, 2)
        } else {
            0
        };
        self.send_feature_report(EnekReport {
            effect,
            red: mode.red,
            green: mode.green,
            blue: mode.blue,
            brightness: mode.brightness,
            speed,
            direction: dir,
            zone_mask: 0x0f,
        })?;
        self.last_four_zone = *mode;
        Ok(())
    }
}

fn find_enek5130_hid_candidates() -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/hidraw") else {
        return found;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();

    for name in names {
        let uevent_path = format!("/sys/class/hidraw/{name}/device/uevent");
        let Ok(uevent) = fs::read_to_string(&uevent_path) else {
            continue;
        };
        let upper = uevent.to_ascii_uppercase();
        let is_enek = upper.contains("ENEK5130")
            || (upper.contains("HID_NAME=") && upper.contains("ENEK5130"))
            || upper.contains("0000048D:0000"); // ENE Technology VID 048D fallback if named ENEK
        if upper.contains("ENEK5130") || (is_enek && upper.contains("ENE")) {
            let dev = PathBuf::from(format!("/dev/{name}"));
            if dev.exists() {
                found.push(dev);
            }
        }
    }
    found
}
