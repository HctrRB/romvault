#!/usr/bin/env bash
# ROMVault v0.4.0 — Instalador de dependencias y compilación para Linux (CachyOS/Arch y Debian/Ubuntu)
set -euo pipefail

APP_NAME="ROMVault"
PROJECT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
INSTALL_BIN_DIR="${HOME}/.local/bin"
DESKTOP_DIR="${HOME}/.local/share/applications"
ICON_DIR="${HOME}/.local/share/icons/hicolor/128x128/apps"
ICON_DIR_256="${HOME}/.local/share/icons/hicolor/256x256/apps"
SKIP_DEPS=0

for arg in "$@"; do
  case "${arg}" in
    --skip-deps) SKIP_DEPS=1 ;;
  esac
done

echo "============================================"
echo "  Instalador de ${APP_NAME} v0.4.0"
echo "============================================"

detect_distro() {
  if [[ -f /etc/os-release ]]; then
    # shellcheck disable=SC1091
    source /etc/os-release
    echo "${ID:-unknown}:${ID_LIKE:-}"
  else
    echo "unknown:"
  fi
}

install_arch_deps() {
  echo "[1/5] Instalando dependencias en Arch / CachyOS..."
  sudo pacman -S --needed --noconfirm \
    base-devel \
    rustup \
    nodejs \
    npm \
    webkit2gtk-4.1 \
    gtk3 \
    libsoup3 \
    openssl \
    libappindicator-gtk3 \
    librsvg \
    sqlite \
    sdl2-compat \
    gst-plugins-good \
    gst-plugin-pipewire \
    curl \
    wget \
    p7zip \
    unzip \
    pkgconf

  if command -v rustup >/dev/null 2>&1; then
    rustup default stable
  fi
}

install_debian_deps() {
  echo "[1/5] Instalando dependencias en Debian / Ubuntu..."
  sudo apt-get update
  sudo apt-get install -y \
    build-essential \
    curl \
    wget \
    file \
    libssl-dev \
    libwebkit2gtk-4.1-dev \
    libayatana-appindicator3-dev \
    librsvg2-dev \
    libgtk-3-dev \
    libsqlite3-dev \
    libsdl2-2.0-0 \
    gstreamer1.0-plugins-good \
    gstreamer1.0-pipewire \
    p7zip-full \
    unzip \
    pkg-config

  if ! command -v cargo >/dev/null 2>&1; then
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile default
    # shellcheck disable=SC1091
    source "${HOME}/.cargo/env"
  fi

  if ! command -v node >/dev/null 2>&1; then
    curl -fsSL https://deb.nodesource.com/setup_22.x | sudo -E bash -
    sudo apt-get install -y nodejs
  fi
}

DISTRO_INFO="$(detect_distro)"
if [[ "${SKIP_DEPS}" -eq 1 ]]; then
  echo "[1/5] Omitiendo instalación de dependencias del sistema (--skip-deps)."
elif [[ "${DISTRO_INFO}" == *"arch"* || "${DISTRO_INFO}" == *"cachyos"* || "${DISTRO_INFO}" == *"manjaro"* || "${DISTRO_INFO}" == *"endeavouros"* ]]; then
  install_arch_deps
elif [[ "${DISTRO_INFO}" == *"debian"* || "${DISTRO_INFO}" == *"ubuntu"* || "${DISTRO_INFO}" == *"pop"* ]]; then
  install_debian_deps
else
  echo "Distribución no reconocida (${DISTRO_INFO}). Asegúrate de tener instalados:"
  echo "  Rust/Cargo, Node.js 20+, npm, webkit2gtk-4.1, gtk3, sdl2, gst-plugins-good, openssl, librsvg, sqlite, p7zip, unzip."
fi

export PATH="${HOME}/.cargo/bin:${HOME}/.local/bin:${PATH}"

echo "[2/5] Verificando herramientas..."
rustc --version
cargo --version
node --version
npm --version

echo "[3/5] Creando directorios locales de ROMVault..."
mkdir -p \
  "${HOME}/.config/romvault" \
  "${HOME}/.local/share/romvault/downloads" \
  "${HOME}/.local/share/romvault/media" \
  "${HOME}/.local/share/romvault/dats" \
  "${HOME}/.local/share/romvault/torrents" \
  "${HOME}/.local/share/romvault/ejs-cache" \
  "${HOME}/.local/share/romvault/cores" \
  "${HOME}/Games/BIOS" \
  "${HOME}/Games/Saves/romvault" \
  "${HOME}/Games/States/romvault" \
  "${HOME}/Games/ROMs"/{snes,n64,gba,gb,gbc,ds,ps1,dreamcast,ps2,3ds} \
  "${INSTALL_BIN_DIR}" \
  "${DESKTOP_DIR}" \
  "${ICON_DIR}" \
  "${ICON_DIR_256}"

echo "[4/5] Instalando paquetes npm y compilando ${APP_NAME}..."
cd "${PROJECT_DIR}"
npm install
npm run tauri build -- --no-bundle

BINARY_PATH="${PROJECT_DIR}/src-tauri/target/release/romvault"
if [[ ! -f "${BINARY_PATH}" ]]; then
  echo "Error: no se encontró el binario compilado en ${BINARY_PATH}"
  exit 1
fi

echo "[5/5] Instalando binario y acceso directo de escritorio..."
install -Dm755 "${BINARY_PATH}" "${INSTALL_BIN_DIR}/romvault"

if [[ -f "${PROJECT_DIR}/src-tauri/icons/128x128.png" ]]; then
  cp "${PROJECT_DIR}/src-tauri/icons/128x128.png" "${ICON_DIR}/romvault.png"
fi
if [[ -f "${PROJECT_DIR}/src-tauri/icons/128x128@2x.png" ]]; then
  cp "${PROJECT_DIR}/src-tauri/icons/128x128@2x.png" "${ICON_DIR_256}/romvault.png"
fi

cat > "${DESKTOP_DIR}/romvault.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=ROMVault
Comment=Gestor y reproductor integrado de 10 consolas estilo Big Picture
Exec=${INSTALL_BIN_DIR}/romvault
Icon=romvault
Terminal=false
Categories=Game;Emulator;
StartupWMClass=romvault
EOF

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "${DESKTOP_DIR}" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "${HOME}/.local/share/icons/hicolor" >/dev/null 2>&1 || true
fi

echo ""
echo "¡Instalación completada!"
echo "Ejecuta 'romvault' o ábrelo desde el menú de aplicaciones."
echo "Las 10 consolas (SNES, N64, GBA, GB, GBC, DS, PS1, Dreamcast, PS2 y 3DS)"
echo "funcionan integradas dentro de ROMVault sin necesidad de apps externas ni Flatpaks."
