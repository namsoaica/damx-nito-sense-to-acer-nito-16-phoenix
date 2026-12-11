#!/bin/bash

# DAMX Suite Installer v2.0.0 (Rust Edition)
# Components: Linuwu-Sense (C kernel driver + DKMS), damx-daemon (Rust), damx-gui (Rust), damx-cli (Rust)

set -u

SCRIPT_VERSION="2.0.0"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
INSTALL_DIR="/opt/damx"
BIN_DIR="/usr/local/bin"
SYSTEMD_DIR="/etc/systemd/system"
DAEMON_SERVICE_NAME="damx-daemon.service"
NITRO_SERVICE_NAME="nitro-key-detection.service"
DESKTOP_FILE_DIR="/usr/share/applications"
ICON_DIR="/usr/share/icons/hicolor/256x256/apps"

LEGACY_INSTALL_DIR="/opt/DAMX"
LEGACY_DAEMON_SERVICE_NAME="DAMX-Daemon.service"

RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[0;33m'
BLUE='\033[0;34m'
NC='\033[0m'

pause() {
  if [ -t 0 ]; then
    echo -e "${BLUE}Press any key to continue...${NC}"
    read -n 1 -s -r
  fi
}

check_root() {
  if [ "$EUID" -ne 0 ]; then
    echo -e "${YELLOW}This script requires root privileges.${NC}"
    if command -v sudo &> /dev/null; then
      echo -e "${BLUE}Attempting to run with sudo...${NC}"
      exec sudo "$0" "$@"
      exit $?
    else
      echo -e "${RED}Error: sudo not found. Please run this script as root.${NC}"
      pause
      exit 1
    fi
  fi
}

print_banner() {
  if [ -t 1 ]; then clear; fi
  echo -e "${BLUE}==================================================${NC}"
  echo -e "${BLUE}       DAMX Suite Installer v${SCRIPT_VERSION} (Rust)      ${NC}"
  echo -e "${BLUE}     Acer Nitro / Predator Controls for Linux    ${NC}"
  echo -e "${BLUE}==================================================${NC}"
  echo ""
}

detect_desktop_user() {
  if [ -n "${SUDO_USER:-}" ] && [ "$SUDO_USER" != "root" ] && id -u "$SUDO_USER" >/dev/null 2>&1; then
    echo "$SUDO_USER"
    return 0
  fi

  if command -v loginctl >/dev/null 2>&1; then
    local session_user
    session_user=$(loginctl list-sessions --no-legend 2>/dev/null | awk '$3 != "root" && $3 != "gdm" { print $3; exit }')
    if [ -n "$session_user" ] && id -u "$session_user" >/dev/null 2>&1; then
      echo "$session_user"
      return 0
    fi
  fi

  awk -F: '$3 >= 1000 && $3 < 60000 && $1 != "nobody" { print $1; exit }' /etc/passwd
}

cleanup_legacy_installation() {
  echo -e "${YELLOW}Checking for legacy installations...${NC}"
  local cleanup_performed=false

  if [ -f "${SYSTEMD_DIR}/${LEGACY_DAEMON_SERVICE_NAME}" ]; then
    systemctl stop "${LEGACY_DAEMON_SERVICE_NAME}" 2>/dev/null || true
    systemctl disable "${LEGACY_DAEMON_SERVICE_NAME}" 2>/dev/null || true
    rm -f "${SYSTEMD_DIR}/${LEGACY_DAEMON_SERVICE_NAME}"
    cleanup_performed=true
  fi

  if [ -d "${LEGACY_INSTALL_DIR}" ]; then
    rm -rf "${LEGACY_INSTALL_DIR}"
    cleanup_performed=true
  fi

  local legacy_artifacts=(
    "/usr/local/bin/DAMX-Daemon"
    "/usr/local/bin/nitro-key-detection.sh"
    "/usr/share/applications/DAMX.desktop"
    "/usr/share/icons/hicolor/256x256/apps/DAMX.png"
    "/opt/damx/daemon/DAMX-Daemon"
    "/opt/damx/gui/DivAcerManagerMax"
    "/tmp/damx_restart_attempts"
  )

  for artifact in "${legacy_artifacts[@]}"; do
    if [ -e "$artifact" ]; then
      echo "Removing legacy artifact: $artifact"
      rm -rf "$artifact"
      cleanup_performed=true
    fi
  done

  if [ "$cleanup_performed" = true ]; then
    systemctl daemon-reload
    echo -e "${GREEN}Legacy cleanup completed.${NC}"
  else
    echo -e "${GREEN}No legacy artifacts found.${NC}"
  fi
}

cleanup_nitro_service() {
  echo -e "${YELLOW}Cleaning up Nitro Key Detection Service...${NC}"
  systemctl stop "${NITRO_SERVICE_NAME}" 2>/dev/null || true
  systemctl disable "${NITRO_SERVICE_NAME}" 2>/dev/null || true
  rm -f "${SYSTEMD_DIR}/${NITRO_SERVICE_NAME}"
  rm -f "/usr/local/bin/nitro-key-detection.sh"
  rm -f "/etc/damx/nitro_key.conf"
  echo -e "${GREEN}Nitro Key Detection Service cleanup completed.${NC}"
}

comprehensive_cleanup() {
  echo -e "${YELLOW}Performing comprehensive cleanup...${NC}"

  systemctl stop "${DAEMON_SERVICE_NAME}" 2>/dev/null || true
  systemctl disable "${DAEMON_SERVICE_NAME}" 2>/dev/null || true
  rm -f "${SYSTEMD_DIR}/${DAEMON_SERVICE_NAME}"

  cleanup_nitro_service
  cleanup_legacy_installation

  rm -rf "${INSTALL_DIR}"
  rm -f "${BIN_DIR}/DAMX" "${BIN_DIR}/damx" "${BIN_DIR}/damx-cli" "${BIN_DIR}/damx-daemon"
  rm -f "${DESKTOP_FILE_DIR}/damx.desktop"
  rm -f "${ICON_DIR}/damx.png"

  if command -v dkms &>/dev/null && dkms status linuwu-sense 2>/dev/null | grep -q linuwu-sense; then
    echo "Removing Linuwu-Sense DKMS module..."
    dkms remove linuwu-sense/2.0.0 --all 2>/dev/null || true
    rm -rf /usr/src/linuwu-sense-2.0.0
  fi

  if [ -d "${SCRIPT_DIR}/Linuwu-Sense" ]; then
    echo "Uninstalling Linuwu-Sense kernel driver..."
    (cd "${SCRIPT_DIR}/Linuwu-Sense" && [ -f Makefile ] && make uninstall 2>/dev/null || true)
  fi

  rm -rf /etc/damx /run/damx
  systemctl daemon-reload
  echo -e "${GREEN}Comprehensive cleanup completed.${NC}"
}

is_llvm_kernel() {
  local kernel_release kernel_build config_file
  kernel_release=$(uname -r)
  kernel_build="/lib/modules/${kernel_release}/build"

  for config_file in "/boot/config-${kernel_release}" "${kernel_build}/.config"; do
    if [ -r "$config_file" ] && grep -q '^CONFIG_CC_IS_CLANG=y' "$config_file"; then
      return 0
    fi
  done

  if command -v zgrep &>/dev/null && [ -r /proc/config.gz ] && zgrep -q '^CONFIG_CC_IS_CLANG=y' /proc/config.gz; then
    return 0
  fi

  if grep -qsiE 'clang|llvm' /proc/version 2>/dev/null; then
    return 0
  fi

  if [ -r "${kernel_build}/include/generated/compile.h" ] && grep -qsiE 'clang|llvm' "${kernel_build}/include/generated/compile.h"; then
    return 0
  fi

  if [ -r /etc/os-release ] && grep -qi 'cachyos' /etc/os-release; then
    return 0
  fi

  return 1
}

install_build_deps() {
  if command -v pacman &>/dev/null; then
    pacman -S --needed --noconfirm base-devel
    if is_llvm_kernel; then
      pacman -S --needed --noconfirm clang llvm lld
    fi
  elif command -v apt-get &>/dev/null; then
    apt-get update && apt-get install -y build-essential
  elif command -v dnf &>/dev/null; then
    dnf install -y gcc make kernel-devel
  elif command -v zypper &>/dev/null; then
    zypper install -y gcc make kernel-devel
  fi
}

find_cargo_cmd() {
  local build_user="$1"
  local user_home
  user_home=$(getent passwd "$build_user" | cut -d: -f6)
  if [ -n "$user_home" ] && [ -x "${user_home}/.cargo/bin/cargo" ]; then
    echo "${user_home}/.cargo/bin/cargo"
    return 0
  fi
  if command -v cargo &>/dev/null; then
    command -v cargo
    return 0
  fi
  return 1
}

build_rust_suite() {
  echo -e "${YELLOW}Building DAMX Rust Suite (damx-daemon, damx-gui, damx-cli)...${NC}"
  local build_user cargo_bin
  build_user=$(detect_desktop_user)
  [ -z "$build_user" ] && build_user="root"

  if ! cargo_bin=$(find_cargo_cmd "$build_user"); then
    echo -e "${RED}Error: Rust toolchain (cargo) not found!${NC}"
    echo -e "Install Rust via: ${BLUE}curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh${NC}"
    return 1
  fi

  local cargo_dir
  cargo_dir="$(dirname "$cargo_bin")"
  echo -e "${BLUE}Using cargo: ${cargo_bin} (as user ${build_user})${NC}"

  if [ "$build_user" != "root" ]; then
    sudo -u "$build_user" env PATH="${cargo_dir}:${PATH}" \
      bash -c "cd \"\$1\" && cargo build --release --workspace" _ "${SCRIPT_DIR}"
  else
    (cd "${SCRIPT_DIR}" && PATH="${cargo_dir}:${PATH}" cargo build --release --workspace)
  fi

  local rc=$?
  if [ $rc -ne 0 ]; then
    echo -e "${RED}Error: Cargo build failed!${NC}"
    return 1
  fi

  echo -e "${GREEN}Rust binaries built successfully!${NC}"
  return 0
}

install_drivers() {
  local build_args=()
  local build_dir="/tmp/damx_linuwu_sense_build"

  echo -e "${YELLOW}Installing Linuwu-Sense kernel driver...${NC}"

  if [ ! -d "${SCRIPT_DIR}/Linuwu-Sense" ]; then
    echo -e "${RED}Error: Linuwu-Sense directory not found!${NC}"
    pause
    return 1
  fi

  if ! command -v make &>/dev/null; then
    install_build_deps || return 1
  fi

  if is_llvm_kernel; then
    echo -e "${YELLOW}Detected LLVM-compiled kernel, using Clang...${NC}"
    if ! command -v clang &>/dev/null; then
      install_build_deps || return 1
    fi
    build_args=(LLVM=1 CC=clang)
  fi

  # Prefer DKMS if available so kernel updates automatically rebuild linuwu_sense
  if command -v dkms &>/dev/null && [ -f "${SCRIPT_DIR}/Linuwu-Sense/dkms.conf" ]; then
    echo -e "${BLUE}DKMS detected — registering linuwu-sense/2.0.0 for automatic kernel-update rebuilds...${NC}"
    dkms remove linuwu-sense/2.0.0 --all 2>/dev/null || true
    rm -rf /usr/src/linuwu-sense-2.0.0
    cp -r "${SCRIPT_DIR}/Linuwu-Sense" /usr/src/linuwu-sense-2.0.0
    if dkms add -m linuwu-sense -v 2.0.0 && dkms build -m linuwu-sense -v 2.0.0 && dkms install -m linuwu-sense -v 2.0.0 --force; then
      rmmod acer_wmi 2>/dev/null || true
      echo "blacklist acer_wmi" > /etc/modprobe.d/blacklist-acer_wmi.conf
      echo "linuwu_sense" > /etc/modules-load.d/linuwu_sense.conf
      depmod -a
      modprobe linuwu_sense || true
      echo -e "${GREEN}Linuwu-Sense installed via DKMS!${NC}"
      return 0
    else
      echo -e "${YELLOW}DKMS build failed, falling back to direct Kbuild install...${NC}"
      dkms remove linuwu-sense/2.0.0 --all 2>/dev/null || true
      rm -rf /usr/src/linuwu-sense-2.0.0
    fi
  fi

  rm -rf "$build_dir"
  cp -r "${SCRIPT_DIR}/Linuwu-Sense" "$build_dir"

  if ! (cd "$build_dir" && make clean "${build_args[@]}" && make "${build_args[@]}"); then
    echo -e "${RED}Error: Failed to build Linuwu-Sense driver${NC}"
    rm -rf "$build_dir"
    pause
    return 1
  fi

  if ! (cd "$build_dir" && make install "${build_args[@]}"); then
    echo -e "${RED}Error: Failed to install Linuwu-Sense driver${NC}"
    rm -rf "$build_dir"
    pause
    return 1
  fi

  rm -rf "$build_dir"
  echo -e "${GREEN}Linuwu-Sense kernel driver installed successfully!${NC}"
  return 0
}

install_daemon() {
  echo -e "${YELLOW}Installing DAMX Rust Daemon...${NC}"
  local bin="${SCRIPT_DIR}/target/release/damx-daemon"
  if [ ! -x "$bin" ]; then
    echo -e "${RED}Error: Built binary not found at ${bin}${NC}"
    return 1
  fi

  systemctl stop "${DAEMON_SERVICE_NAME}" 2>/dev/null || true
  mkdir -p "${INSTALL_DIR}/daemon" /etc/damx /run/damx
  cp -f "$bin" "${INSTALL_DIR}/daemon/damx-daemon"
  chmod +x "${INSTALL_DIR}/daemon/damx-daemon"

  cat > "${SYSTEMD_DIR}/${DAEMON_SERVICE_NAME}" << EOL
[Unit]
Description=DAMX Rust Daemon for Acer Nitro & Predator laptops
After=local-fs.target systemd-modules-load.service

[Service]
Type=simple
ExecStart=${INSTALL_DIR}/daemon/damx-daemon
Restart=on-failure
RestartSec=3
User=root
StandardOutput=journal
StandardError=journal

[Install]
WantedBy=multi-user.target
EOL

  systemctl daemon-reload
  systemctl enable "${DAEMON_SERVICE_NAME}"
  systemctl restart "${DAEMON_SERVICE_NAME}"

  if systemctl is-active --quiet "${DAEMON_SERVICE_NAME}"; then
    echo -e "${GREEN}DAMX-Daemon installed and running!${NC}"
    return 0
  else
    echo -e "${RED}Warning: DAMX-Daemon service failed to start. Check 'systemctl status ${DAEMON_SERVICE_NAME}'.${NC}"
    return 1
  fi
}

install_gui_and_cli() {
  echo -e "${YELLOW}Installing DAMX Rust GUI & CLI...${NC}"
  local gui_bin="${SCRIPT_DIR}/target/release/damx-gui"
  local cli_bin="${SCRIPT_DIR}/target/release/damx-cli"

  if [ ! -x "$gui_bin" ] || [ ! -x "$cli_bin" ]; then
    echo -e "${RED}Error: Built Rust binaries missing in target/release/${NC}"
    return 1
  fi

  mkdir -p "${INSTALL_DIR}/gui" "${ICON_DIR}"
  rm -f "${INSTALL_DIR}/gui/icon.png" "${INSTALL_DIR}/gui/iconTransparent.png"
  cp -f "$gui_bin" "${INSTALL_DIR}/gui/damx-gui"
  chmod +x "${INSTALL_DIR}/gui/damx-gui"

  cp -f "$cli_bin" "${BIN_DIR}/damx-cli"
  chmod +x "${BIN_DIR}/damx-cli"

  if [ -f "${SCRIPT_DIR}/assets/icon.png" ]; then
    cp -f "${SCRIPT_DIR}/assets/icon.png" "${ICON_DIR}/damx.png"
  fi

  cat > "${DESKTOP_FILE_DIR}/damx.desktop" << EOL
[Desktop Entry]
Name=DAMX
Comment=Div Acer Manager Max (Rust Edition)
Exec=${INSTALL_DIR}/gui/damx-gui
Icon=damx
Terminal=false
Type=Application
Categories=System;HardwareSettings;
StartupWMClass=damx
Keywords=acer;nitro;predator;fan;rgb;laptop;system;
EOL

  cat > "${BIN_DIR}/DAMX" << EOL
#!/bin/bash
exec "${INSTALL_DIR}/gui/damx-gui" "\$@"
EOL
  chmod +x "${BIN_DIR}/DAMX"
  ln -sf "${BIN_DIR}/DAMX" "${BIN_DIR}/damx"

  if command -v update-desktop-database &>/dev/null; then
    update-desktop-database "${DESKTOP_FILE_DIR}" 2>/dev/null || true
  fi
  if command -v gtk-update-icon-cache &>/dev/null; then
    gtk-update-icon-cache -q /usr/share/icons/hicolor 2>/dev/null || true
  fi

  echo -e "${GREEN}DAMX GUI and damx-cli installed successfully!${NC}"
  return 0
}

configure_nitro_button() {
  local force_prompt="${1:-false}"
  if [ "$force_prompt" != "true" ]; then
    echo -e "${YELLOW}Do you want to setup your Nitro/PredatorSense hardware key? (y/N) - Waiting 10 seconds...${NC}"
    local response="N"
    if [ -t 0 ]; then
      read -t 10 -n 1 -r response || response="N"
      echo ""
    fi

    if [[ ! "$response" =~ ^[Yy]$ ]]; then
      echo -e "${BLUE}Skipping Nitro/PredatorSense key setup.${NC}"
      return 0
    fi
  fi

  mkdir -p /etc/damx
  echo -e "${YELLOW}>>> PLEASE PRESS YOUR NITRO / PREDATORSENSE BUTTON NOW (30s timeout)... <<<${NC}"
  if "${BIN_DIR}/damx-cli" key-detect --timeout 30 --save; then
    echo -e "${GREEN}Captured hardware keycode successfully!${NC}"
  else
    echo -e "${YELLOW}Timeout or no key detected. Falling back to default keycode 425.${NC}"
    echo "NITRO_KEY=425" > /etc/damx/nitro_key.conf
  fi

  local target_user
  target_user=$(detect_desktop_user)
  if [ -z "$target_user" ]; then
    echo -e "${RED}Error: Could not determine desktop user.${NC}"
    return 1
  fi

  cat > "${SYSTEMD_DIR}/${NITRO_SERVICE_NAME}" << EOF
[Unit]
Description=DAMX Native Rust Nitro/PredatorSense Key Listener
After=multi-user.target

[Service]
Type=simple
ExecStart=${BIN_DIR}/damx-cli key-listen --user ${target_user} --bin ${BIN_DIR}/DAMX
Restart=always
RestartSec=5
StandardOutput=journal
StandardError=journal
User=root
Environment=DAMX_TARGET_USER=${target_user}

[Install]
WantedBy=multi-user.target
EOF

  systemctl daemon-reload
  systemctl enable "${NITRO_SERVICE_NAME}"
  systemctl restart "${NITRO_SERVICE_NAME}"
  echo -e "${GREEN}Native Rust Nitro/PredatorSense key listener service started!${NC}"
}

perform_install() {
  local skip_drivers=$1
  local is_update=$2

  if [ "$is_update" = true ]; then
    comprehensive_cleanup
  else
    cleanup_legacy_installation
  fi

  if ! build_rust_suite; then
    pause
    return 1
  fi

  local driver_rc=0
  if [ "$skip_drivers" = false ]; then
    install_drivers
    driver_rc=$?
    if [ $driver_rc -ne 0 ]; then
      echo -e "${RED}Driver installation failed.${NC}"
      return $driver_rc
    fi
  fi

  install_daemon
  local daemon_rc=$?
  install_gui_and_cli
  local gui_rc=$?

  configure_nitro_button

  if [ $driver_rc -eq 0 ] && [ $daemon_rc -eq 0 ] && [ $gui_rc -eq 0 ]; then
    echo -e "${GREEN}DAMX Suite v${SCRIPT_VERSION} (Rust Edition) installed successfully!${NC}"
    echo -e "Launch GUI: ${BLUE}DAMX${NC} | CLI: ${BLUE}damx-cli status${NC}"
    systemctl status "${DAEMON_SERVICE_NAME}" --no-pager -l || true
    pause
    return 0
  fi
  pause
  return 1
}

check_system() {
  if ! command -v systemctl &>/dev/null; then
    echo -e "${RED}Error: systemd is required.${NC}"
    return 1
  fi
  return 0
}

main_menu() {
  check_system || exit 1
  while true; do
    print_banner
    echo -e "Select an option:"
    echo -e "  ${GREEN}1${NC}) Install DAMX Rust Suite (complete + driver)"
    echo -e "  ${GREEN}2${NC}) Install DAMX Rust Suite (without driver)"
    echo -e "  ${GREEN}3${NC}) Uninstall DAMX Suite"
    echo -e "  ${GREEN}4${NC}) Reinstall/Update DAMX Rust Suite"
    echo -e "  ${GREEN}5${NC}) Check service status"
    echo -e "  ${GREEN}q${NC}) Quit"
    echo ""
    read -r -p "Enter your choice [1-5 or q]: " choice
    case "$choice" in
      1) perform_install false false ;;
      2) perform_install true false ;;
      3) comprehensive_cleanup; pause ;;
      4) perform_install false true ;;
      5) systemctl status "${DAEMON_SERVICE_NAME}" --no-pager -l || true; pause ;;
      q|Q) exit 0 ;;
      *) echo -e "${RED}Invalid option.${NC}"; sleep 1 ;;
    esac
  done
}

check_root "$@"

if [ -n "${1:-}" ]; then
  check_system || exit 1
  case "$1" in
    1|--install|install) perform_install false false; exit $? ;;
    2|--no-drivers) perform_install true false; exit $? ;;
    3|--uninstall|uninstall) comprehensive_cleanup; exit 0 ;;
    4|--reinstall|reinstall|--update|update) perform_install false true; exit $? ;;
    5|--status|status) systemctl status "${DAEMON_SERVICE_NAME}" --no-pager -l; exit 0 ;;
    --nitro-key|nitro-key) configure_nitro_button true; exit $? ;;
  esac
fi

main_menu
