use anyhow::{anyhow, Result};
use damx_common::NITRO_KEY_CONFIG_PATH;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::io::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const EV_KEY: u16 = 1;

#[repr(C)]
#[derive(Copy, Clone, Debug)]
struct InputEvent {
    tv_sec: libc::time_t,
    tv_usec: libc::suseconds_t,
    type_: u16,
    code: u16,
    value: i32,
}

/// Discovers input event devices likely to emit Nitro/PredatorSense hardware keys.
pub fn find_keyboard_event_devices() -> Vec<(String, PathBuf)> {
    let Ok(content) = fs::read_to_string("/proc/bus/input/devices") else {
        return Vec::new();
    };
    let mut primary = Vec::new();
    let mut secondary = Vec::new();

    for block in content.split("\n\n") {
        let mut name = String::new();
        let mut handlers = String::new();
        for line in block.lines() {
            if let Some(n) = line.strip_prefix("N: Name=") {
                name = n.trim().trim_matches('"').to_string();
            } else if let Some(h) = line.strip_prefix("H: Handlers=") {
                handlers = h.trim().to_string();
            }
        }
        let Some(event_tok) = handlers
            .split_whitespace()
            .find(|tok| tok.starts_with("event"))
        else {
            continue;
        };
        let dev_path = PathBuf::from(format!("/dev/input/{event_tok}"));
        if !dev_path.exists() {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if lower.contains("at translated set 2 keyboard")
            || lower.contains("acer wmi")
            || lower.contains("acer wireless")
        {
            primary.push((name, dev_path));
        } else if handlers.contains("kbd") || lower.contains("keyboard") {
            secondary.push((name, dev_path));
        }
    }

    primary.extend(secondary);
    primary
}

pub fn read_configured_nitro_key() -> u16 {
    if let Ok(content) = fs::read_to_string(NITRO_KEY_CONFIG_PATH) {
        for line in content.lines() {
            if let Some(val) = line.trim().strip_prefix("NITRO_KEY=") {
                if let Ok(code) = val.trim().parse::<u16>() {
                    return code;
                }
            }
        }
    }
    425
}

pub fn save_configured_nitro_key(code: u16) -> Result<()> {
    if let Some(parent) = Path::new(NITRO_KEY_CONFIG_PATH).parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(NITRO_KEY_CONFIG_PATH, format!("NITRO_KEY={code}\n"))?;
    Ok(())
}

/// Captures the first key-down event across all detected keyboard / Acer WMI input devices.
pub fn detect_nitro_key(timeout_secs: u64, save: bool) -> Result<u16> {
    let devices = find_keyboard_event_devices();
    if devices.is_empty() {
        return Err(anyhow!(
            "No keyboard input devices found (are you running as root?)"
        ));
    }

    let mut files: Vec<(String, File)> = Vec::new();
    for (name, path) in devices {
        if let Ok(f) = File::open(&path) {
            files.push((format!("{name} ({})", path.display()), f));
        }
    }
    if files.is_empty() {
        return Err(anyhow!(
            "Could not open any /dev/input/event* device. Run with sudo."
        ));
    }

    eprintln!(
        "Monitoring {} input device(s). Press your Nitro / PredatorSense key within {timeout_secs}s...",
        files.len()
    );

    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let mut pollfds: Vec<libc::pollfd> = files
        .iter()
        .map(|(_, f)| libc::pollfd {
            fd: f.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();

    let ev_size = std::mem::size_of::<InputEvent>();
    let mut buf = vec![0u8; ev_size];

    while Instant::now() < deadline {
        let remaining_ms = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(500) as libc::c_int;

        let ret = unsafe { libc::poll(pollfds.as_mut_ptr(), pollfds.len() as _, remaining_ms) };
        if ret <= 0 {
            continue;
        }
        for (idx, pfd) in pollfds.iter().enumerate() {
            if (pfd.revents & libc::POLLIN) != 0 && files[idx].1.read_exact(&mut buf).is_ok() {
                let ev: InputEvent = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const _) };
                if ev.type_ == EV_KEY && ev.value == 1 {
                    eprintln!("Captured keycode {} from {}", ev.code, files[idx].0);
                    if save {
                        save_configured_nitro_key(ev.code)?;
                        eprintln!("Saved NITRO_KEY={} to {NITRO_KEY_CONFIG_PATH}", ev.code);
                    }
                    return Ok(ev.code);
                }
            }
        }
    }

    Err(anyhow!("Timeout waiting for Nitro/PredatorSense key press"))
}

/// Long-running native Rust key listener service (replaces nitro-key-detection.sh + evtest).
pub fn run_key_listener(target_user: Option<String>, gui_bin: String) -> Result<()> {
    let keycode = read_configured_nitro_key();
    let user = target_user
        .or_else(|| std::env::var("DAMX_TARGET_USER").ok())
        .or_else(detect_desktop_user)
        .ok_or_else(|| anyhow!("Could not determine target desktop user"))?;

    let (uid, gid, home) = lookup_user(&user)?;
    let devices = find_keyboard_event_devices();
    let mut files: Vec<(String, File)> = Vec::new();
    for (name, path) in devices {
        if let Ok(f) = File::open(&path) {
            files.push((format!("{name} ({})", path.display()), f));
        }
    }
    if files.is_empty() {
        return Err(anyhow!(
            "Failed to open any keyboard /dev/input/event* device"
        ));
    }

    println!(
        "DAMX native key listener watching keycode {keycode} across {} device(s) for user '{user}' (uid={uid})",
        files.len()
    );

    let mut pollfds: Vec<libc::pollfd> = files
        .iter()
        .map(|(_, f)| libc::pollfd {
            fd: f.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();

    let ev_size = std::mem::size_of::<InputEvent>();
    let mut buf = vec![0u8; ev_size];
    let mut last_trigger = Instant::now() - Duration::from_secs(10);

    loop {
        let ret = unsafe { libc::poll(pollfds.as_mut_ptr(), pollfds.len() as _, 1000) };
        if ret <= 0 {
            continue;
        }
        for (idx, pfd) in pollfds.iter().enumerate() {
            if (pfd.revents & libc::POLLIN) != 0 && files[idx].1.read_exact(&mut buf).is_ok() {
                let ev: InputEvent = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const _) };
                if ev.type_ == EV_KEY && ev.code == keycode && ev.value == 1 {
                    if last_trigger.elapsed() < Duration::from_millis(800) {
                        continue;
                    }
                    last_trigger = Instant::now();
                    if is_gui_already_running() {
                        println!("DAMX GUI is already running");
                    } else {
                        println!("Nitro/PredatorSense key pressed — launching {gui_bin}");
                        if let Err(e) = launch_gui_for_user(uid, gid, &home, &gui_bin) {
                            eprintln!("Failed launching DAMX GUI: {e}");
                        }
                    }
                }
            }
        }
    }
}

fn is_gui_already_running() -> bool {
    let Ok(entries) = fs::read_dir("/proc") else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if let Ok(cmdline) = fs::read_to_string(entry.path().join("cmdline")) {
            if cmdline.contains("damx-gui") || cmdline.contains("DivAcerManagerMax") {
                return true;
            }
        }
    }
    false
}

fn detect_desktop_user() -> Option<String> {
    if let Ok(u) = std::env::var("SUDO_USER") {
        if !u.is_empty() && u != "root" {
            return Some(u);
        }
    }
    let passwd = fs::read_to_string("/etc/passwd").ok()?;
    for line in passwd.lines() {
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() >= 6 {
            if let Ok(uid) = parts[2].parse::<u32>() {
                if (1000..60000).contains(&uid) && parts[0] != "nobody" {
                    return Some(parts[0].to_string());
                }
            }
        }
    }
    None
}

fn lookup_user(username: &str) -> Result<(u32, u32, String)> {
    let passwd = fs::read_to_string("/etc/passwd")?;
    for line in passwd.lines() {
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() >= 6 && parts[0] == username {
            let uid: u32 = parts[2].parse()?;
            let gid: u32 = parts[3].parse()?;
            return Ok((uid, gid, parts[5].to_string()));
        }
    }
    Err(anyhow!("User '{username}' not found in /etc/passwd"))
}

fn discover_user_session_env(uid: u32, home: &str) -> HashMap<String, String> {
    let mut env = HashMap::new();
    let runtime_dir = format!("/run/user/{uid}");
    env.insert("XDG_RUNTIME_DIR".to_string(), runtime_dir.clone());
    env.insert(
        "DBUS_SESSION_BUS_ADDRESS".to_string(),
        format!("unix:path={runtime_dir}/bus"),
    );
    env.insert("HOME".to_string(), home.to_string());

    // Inspect processes owned by uid to discover live WAYLAND_DISPLAY / DISPLAY / XAUTHORITY
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let fname = entry.file_name();
            if !fname.to_string_lossy().chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let Ok(meta) = fs::metadata(entry.path()) else {
                continue;
            };
            use std::os::unix::fs::MetadataExt;
            if meta.uid() != uid {
                continue;
            }
            let Ok(raw) = fs::read(entry.path().join("environ")) else {
                continue;
            };
            for item in raw.split(|&b| b == 0) {
                if let Ok(s) = std::str::from_utf8(item) {
                    if let Some((k, v)) = s.split_once('=') {
                        if matches!(k, "WAYLAND_DISPLAY" | "DISPLAY" | "XAUTHORITY")
                            && !v.is_empty()
                        {
                            env.entry(k.to_string()).or_insert_with(|| v.to_string());
                        }
                    }
                }
            }
            if env.contains_key("WAYLAND_DISPLAY") && env.contains_key("DISPLAY") {
                break;
            }
        }
    }

    env.entry("DISPLAY".to_string()).or_insert_with(|| ":0".to_string());
    if !env.contains_key("WAYLAND_DISPLAY") && Path::new(&format!("{runtime_dir}/wayland-0")).exists()
    {
        env.insert("WAYLAND_DISPLAY".to_string(), "wayland-0".to_string());
    }
    env
}

fn launch_gui_for_user(uid: u32, gid: u32, home: &str, gui_bin: &str) -> Result<()> {
    let env_map = discover_user_session_env(uid, home);
    let mut cmd = Command::new(gui_bin);
    cmd.env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .envs(&env_map)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .uid(uid)
        .gid(gid);

    cmd.spawn()?;
    Ok(())
}
