# Guía de Desarrollo y Compilación

## Requisitos previos

### Arch Linux / CachyOS
```bash
sudo pacman -S --needed base-devel rustup nodejs npm webkit2gtk-4.1 gtk3 libsoup3 \
  openssl libappindicator-gtk3 librsvg sqlite sdl2-compat gst-plugins-good \
  gst-plugin-pipewire p7zip unzip pkgconf
rustup default stable
```

### Debian / Ubuntu
```bash
sudo apt-get update && sudo apt-get install -y build-essential curl wget file libssl-dev \
  libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libgtk-3-dev \
  libsqlite3-dev libsdl2-2.0-0 gstreamer1.0-plugins-good gstreamer1.0-pipewire \
  p7zip-full unzip pkg-config
```

## Estructura del repositorio

```
romvault/
├── src/                        # Frontend Svelte 5 + SvelteKit + Tailwind v4
│   ├── lib/components/         # Card, DetailView, ShelfRow, DownloadDrawer, etc.
│   ├── lib/stores/             # api.ts, library.svelte.ts, downloads.svelte.ts
│   └── routes/                 # /, /search, /mylist, /downloads, /detail/[id], /play/[id], /settings
├── src-tauri/                  # Backend Rust + Tauri 2
│   ├── src/
│   │   ├── main.rs             # Punto de entrada (--internal-player + GST_PLUGIN_PATH + Tauri)
│   │   ├── lib.rs              # Comandos Tauri, WebKitGTK AutoplayPolicy, precarga
│   │   ├── config.rs           # Persistencia ~/.config/romvault/config.toml
│   │   ├── consoles.rs         # Metadatos y parser No-Intro/Redump para las 10 consolas
│   │   ├── db/                 # SQLite, migraciones, deduplicación por game_key
│   │   ├── downloads/          # DownloadManager asíncrono, resume HTTP, fallback, aria2
│   │   ├── metadata/           # OpenVGDB, Libretro Thumbnails, RetroAPI, ScreenScraper, IGDB
│   │   ├── player/             # PlayerServer WASM + host Libretro GL nativo + cores + BIOS
│   │   ├── sources/            # Archive.org, Retrostic, Vimm, Minerva, RomsFun, WowROMs, JSON Feeds
│   │   └── verify/             # Normalización por magic bytes, hasher CRC32/MD5/SHA1, DATs
│   └── Cargo.toml
├── docs/                       # Documentación técnica
├── install.sh                  # Instalador automático Linux
├── LICENSE                     # Licencia MIT
└── THIRD_PARTY_LICENSES.md     # Atribuciones y licencias de terceros
```

## Desarrollo en vivo

```bash
npm install
npm run tauri dev
```

## Validación y pruebas

```bash
# 1. Verificación de tipos Svelte / TypeScript (0 errores, 0 advertencias)
npm run check

# 2. Tests unitarios de Rust (55 tests)
cargo test --manifest-path src-tauri/Cargo.toml --lib

# 3. Comprobación completa de todos los targets Rust (0 advertencias)
cargo check --manifest-path src-tauri/Cargo.toml --all-targets
```

## Compilación release (Linux x86_64)

```bash
npm run tauri build -- --no-bundle
install -Dm755 src-tauri/target/release/romvault ~/.local/bin/romvault
```

## Probar el motor nativo embebido desde CLI

El binario compilado expone el modo interno `--internal-player` (utilizado internamente por ROMVault para Dreamcast, PS2, 3DS y PS1 `.7z`):

```bash
romvault --internal-player \
  --console dreamcast \
  --core-id flycast \
  --core ~/.local/share/romvault/cores/flycast_libretro.so \
  --rom "/ruta/al/juego.chd" \
  --rom-id demo \
  --title "Prueba Dreamcast" \
  --bios-dir ~/Games/BIOS \
  --saves-dir ~/Games/Saves/romvault \
  --states-dir ~/Games/States/romvault
```
