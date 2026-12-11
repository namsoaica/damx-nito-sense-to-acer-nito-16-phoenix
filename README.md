# DAMX v2.0.0 (Rust Edition) — Acer Nitro & Predator Linux Suite

[![Rust](https://img.shields.io/badge/Rust-2021_Workspace-orange.svg)](#)
[![Kernel](https://img.shields.io/badge/Linux_Kernel-6.x%20%7C%207.x%20Ready-brightgreen.svg)](#)
[![Hardware](https://img.shields.io/badge/Hardware-Acer_Nitro_%26_Predator-red.svg)](#)
[![Version](https://img.shields.io/badge/DAMX-v2.0.0-blue.svg)](#)

Complete **Rust rewrite** of DAMX (*Div Acer Manager Max*) — a lightweight, native hardware control, thermal telemetry, fan curve, RGB keyboard, and power management suite for **Acer Nitro 16 (AN16-41 Phoenix)** and Acer Nitro/Predator gaming laptops on Linux.

---

## 🚀 What's New & Upgraded in v2.0.0 (Rust Edition)

### ⚡ Performance & Footprint Rewrite
- **Replaced 104 MB .NET Avalonia GUI** → Native Rust `eframe`/`egui` GPU-accelerated GUI (~5–8 MB stripped binary, instant startup, smooth 60fps telemetry without UI stalls).
- **Replaced 17 MB Python PyInstaller Daemon (~70 MB RAM)** → Native async Tokio Rust daemon `damx-daemon` (~2–3 MB binary, ~3–5 MB RAM).
- **Replaced `nitro-key-detection.sh` + `evtest` bash script** → Native Rust Linux `evdev` listener (`damx-cli key-listen` / `key-detect`) with zero `evtest` dependency, multi-keyboard discovery, and debounce.

### ✨ New Features & Upgrades
- 📈 **Custom Temperature Fan Curves**: Configure independent CPU & GPU temperature-vs-fan% curves with hysteresis and automatic emergency 100% thermal failsafe.
- 🔌 **Auto AC / Battery Profile Switching**: Automatically switch ACPI thermal profiles when plugging in or unplugging AC power.
- ⌨️ **Live 4-Zone RGB Keyboard Visualizer**: Real-time interactive 4-zone backlit keyboard preview (Static, Breathing, Neon, Wave, Shifting, Zoom, Meteor, Twinkling) supporting both `linuwu_sense` WMI sysfs and `ENEK5130` HID keyboards.
- 💻 **Native CLI Tool (`damx-cli`)**: Full terminal control + `--json` output ready for Waybar/Polybar/scripts.
- 💾 **Persistent State & User Presets**: Save/load named presets (profile + fan + RGB + battery limiter) and restore preferences cleanly across reboots (`/etc/damx/state.toml`).
- 🩺 **Built-in Health Diagnostics & Live Log Viewer**: Detects missing kernel modules after kernel updates, conflicting stock `acer_wmi`, and shows live daemon logs right inside the GUI.
- 🌐 **Bilingual UI**: Instant one-click switch between **Tiếng Việt** and **English**.
- 🔄 **DKMS Support (`Linuwu-Sense/dkms.conf`)**: Automatically rebuilds `linuwu_sense` across Linux kernel updates (e.g. CachyOS / Arch kernel upgrades).

### 🐛 Bugs Fixed
1. **Daemon `sudo rmmod` crash loop**: Removed invalid `sudo` invocation inside root systemd service; checks `/sys/module/linuwu_sense` before `rmmod` and cleanly unloads conflicting `acer_wmi`.
2. **Daemon double initialization**: Eliminated duplicate startup & duplicate power monitor thread initialization.
3. **Insecure `/tmp/damx_restart_attempts`**: Moved bounded restart counter to `/run/damx/restart_attempts`.
4. **Socket framing & concurrency**: Proper async multi-client newline-delimited JSON framing on `/var/run/DAMX.sock` (100% protocol backwards-compatible with v1 clients).
5. **Kernel Driver (`linuwu_sense.c`) NULL pointer dereference**: Fixed `obj->buffer.length` dereference when `obj == NULL` in `get_kb_status()`.
6. **Kernel Driver (`linuwu_sense.c`) invalid `acpi_status` return**: Fixed `-ENODEV` returned from `acpi_status` function `set_per_zone_color()` → `AE_ERROR`.
7. **Kernel Driver (`linuwu_sense.c`) zone parsing validation**: Added `i != 4` guard in `per_zoned_rgb_kb_store()` so malformed inputs cannot parse a zone token as brightness.
8. **GUI freeze & broken reconnect**: Moved all IPC & hardware polling to a dedicated background worker thread with automatic reconnection and direct local sysfs telemetry fallback.

---

## 🏗️ Workspace Architecture

```text
├── Cargo.toml
├── crates/
│   ├── damx-common/   # Shared IPC protocol, fan curve math, Linux telemetry collector
│   ├── damx-daemon/   # Async Tokio root daemon (sysfs, ENEK5130 HID, fan curves, power rules)
│   ├── damx-cli/      # CLI tool + native Rust evdev Nitro/PredatorSense key listener
│   └── damx-gui/      # Native egui/eframe GPU-accelerated desktop UI
├── Linuwu-Sense/      # Patched Linux kernel driver + dkms.conf
├── assets/            # App icons
└── setup.sh           # Automated Rust + DKMS installer
```

---

## 📦 Build & Install

### Prerequisites
- Rust toolchain (`cargo` / `rustc`): `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`
- Kernel build tools (Arch / CachyOS):
  ```bash
  sudo pacman -S --needed base-devel linux-headers clang llvm lld dkms
  ```

### Complete Installation
```bash
sudo ./setup.sh 1
```
Or interactive menu:
```bash
sudo ./setup.sh
```

### Build Manually (Development)
```bash
cargo test --workspace
cargo build --release --workspace
```

---

## 🎮 Usage

- **GUI**: Run `DAMX`, open **DAMX** from your Application Menu, or press the physical **Nitro / PredatorSense** key.
- **CLI Examples**:
  ```bash
  damx-cli status
  damx-cli status --json
  damx-cli profile performance
  damx-cli fan auto
  damx-cli fan set 65 70
  damx-cli rgb zone e63946 ff5733 38bdf8 22c55e --brightness 100
  damx-cli rgb effect 3 --speed 6 --brightness 100 --direction 2
  damx-cli battery limiter on
  damx-cli driver health
  damx-cli logs --limit 30
  ```

---

## 🗑️ Uninstallation
```bash
sudo ./setup.sh 3
```
