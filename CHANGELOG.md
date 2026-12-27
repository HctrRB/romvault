# Registro de cambios (Changelog)

Todos los cambios notables de **ROMVault** se documentan en este archivo siguiendo [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y [Versionado Semántico](https://semver.org/lang/es/).

---

## [0.4.0] — 2026-12-27

### Resumen
**Las 10 consolas funcionan ahora 100% integradas dentro de ROMVault** sin requerir apps externas ni Flatpaks. Se introduce un host Libretro GL nativo embebido en Rust (`--internal-player`) para **Dreamcast**, **PlayStation 2**, **Nintendo 3DS** y archivos **PS1 `.7z`**, se corrige por completo el audio y la reproducción automática en WebKitGTK 4.1 para los **7 núcleos WASM**, y se realiza una limpieza integral del catálogo y la documentación.

### Añadido
- **Motor Libretro GL nativo embebido (`src-tauri/src/player/native_host.rs` y `cores.rs`):**
  - Carga dinámica de núcleos oficiales Libretro x86_64 Linux (`~/.local/share/romvault/cores/`), `libSDL2-2.0.so.0` y `libGL.so.1` vía `libloading`.
  - Auto-invocación aislada del propio binario (`romvault --internal-player`) en el hilo principal para máxima compatibilidad con Wayland/EGL/SDL2 y aislamiento ante posibles fallos de ROMs corruptas.
  - Renderizado OpenGL 3.2–4.3 Core/Compat por FBO + `glBlitFramebuffer` con relación de aspecto y fallback software.
  - Audio SDL2 hacia PipeWire/PulseAudio, teclado, mandos `SDL_GameController` con hotplug, hotkeys (`F5`/`F7`/`F11`/`Esc` y combos `Select+Start`/`Select+R1`/`Select+L1`) y puntero táctil para 3DS con ratón.
  - **Sega Dreamcast (`flycast_libretro.so`):** HLE BIOS activado por defecto, mando virtual conectado automáticamente en puerto 0/1 y VMU `A1` por juego.
  - **PlayStation 2 (`play_libretro.so` + `pcsx2_libretro.so`):** arranca sin BIOS externa gracias a **Play! PS2 HLE** integrado; si el usuario añade un dump BIOS PS2 de 4 MB en `~/Games/BIOS/`, cambia automáticamente a **LRPS2 / PCSX2**.
  - **Nintendo 3DS (`azahar_libretro.so` / `citra_libretro.so`):** ejecuta ROMs `.3ds`/`.cci` descifradas (y `.cia` con Citra) con doble pantalla y táctil.
  - Extracción automática cacheada de discos `.zip`/`.7z` multipista (`.gdi`, `.cue`, `.3ds`, `.iso`).
- **Control en vivo desde `/play/[id]` y comandos Tauri:** `start_native_player`, `stop_native_player`, `native_player_command` (`SAVE_STATE`, `LOAD_STATE`, `TOGGLE_FULLSCREEN`, `QUIT`) y `get_native_player_status`, con telemetría por eventos `native-player-event` y limpieza garantizada sin procesos zombi.
- **Precarga offline completa de los 10 motores** (7 WASM + variantes `-legacy-wasm.data` + núcleos Libretro GL nativos) desde **Ajustes**.
- **Documentación y gobernanza open-source completa:** `LICENSE` (MIT), `THIRD_PARTY_LICENSES.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md`, `.gitignore`, plantillas de Issues, CI de GitHub Actions y guías técnicas en `docs/`.

### Corregido
- **Audio y vídeo WASM en WebKitGTK 4.1 (`src-tauri/src/lib.rs`, `src-tauri/src/player/mod.rs`):**
  - Activada política `AutoplayPolicy::Allow` y `set_media_playback_requires_user_gesture(false)` en el WebView principal de Tauri Linux para que `AudioContext` arranque en estado `running@44100` (antes quedaba en `interrupted`, silenciando y bloqueando cuadros).
  - Desbloqueo adicional de `AudioContext` en `render_player_html` y shim seguro de `navigator.wakeLock`.
  - Añadidos `cores/snes9x-legacy-wasm.data`, `cores/mgba-legacy-wasm.data` y `cores/gambatte-legacy-wasm.data` a `PRECACHE_EJS_FILES` (0 avisos de failsafe CDN).
  - Soporte de plugins GStreamer userspace (`autoaudiosink`, `pulseaudio`, `wavparse`, `deinterleave`) en `~/.local/share/romvault/gst-plugins/` → 0 errores `autoaudiosink` y 0 `GLib-GObject-CRITICAL`.
- **PlayStation 1 (`.chd` y BIOS):**
  - `openbios.bin` ya no se inyecta disfrazado como `scph5501.bin` en `mednafen_psx_hw`/`pcsx_rearmed` (provocaba `RuntimeError: call_indirect` y bloqueos).
  - Las imágenes PS1 `.chd`, `.zip`, `.bin`, `.cue` y `.pbp` arrancan ahora directamente con `pcsx_rearmed` en modo **HLE** (probado en vivo con *Breath of Fire IV.chd*), y las `.7z` multipista se ejecutan en el motor nativo `pcsx_rearmed_libretro.so`.
- **Normalización de archivos por *magic bytes* (`src-tauri/src/verify/organizer.rs`):** auto-extracción de ROMs de cartucho desde ZIPs disfrazados (ignorando `.txt`/`.nfo`), corrección de extensiones `.zip`/`.7z`/`.chd` y persistencia real de `file_size` en SQLite.
- **Filtrado de catálogo JSON (`src-tauri/src/sources/json_feed.rs`):** descartadas entradas de PS3, PSP, paquetes de BIOS y archivos inyectores `GBA-CIA-3DS` mal clasificados.
- **Migración automática de configuración (`src-tauri/src/config.rs`):** las referencias antiguas `flatpak run ...` en `config.toml` se migran automáticamente a `romvault-integrated`.

### Verificación
- `npm run check`: 0 errores, 0 advertencias.
- `cargo test --lib`: 55/55 tests en verde.
- `cargo check --all-targets`: 0 advertencias.
- Pruebas reales en vivo verificadas en las **10 consolas** (SNES, N64, GBA, GB, GBC, DS, PS1, Dreamcast, PS2 y 3DS) con captura de vídeo, audio activo y ciclo completo de Save State/SRAM.

---

## [0.3.0] — 2026-12-27

### Añadido
- Motor WASM integrado con EmulatorJS (`PlayerServer` local HTTP/1.1 con soporte `HEAD`/`Range`, SRAM, Save States y proxy de portadas `/media/`).
- Soporte de 8 fuentes de búsqueda en paralelo con ranking adaptativo (`SourceSpeedTracker`), deduplicación por `game_key`, selector de regiones y fallback automático en cascada.
- Gestión de BIOS open-source legales desde Ajustes (`openbios.bin`, `gba_bios.bin`, `gb_bios.bin`, `gbc_bios.bin`, `bios7.bin`, `bios9.bin`).
- Panel de gestión de almacenamiento (`StorageSummary` y limpieza de temporales/huérfanos).

---

## [0.1.0] — 2026-12-26

### Añadido
- Lanzamiento inicial de ROMVault con Tauri 2, Svelte 5, Tailwind CSS v4, Rust y SQLite.
- Interfaz estilo Big Picture con navegación por mando/teclado, biblioteca local, verificación DAT No-Intro/Redump y gestor de descargas con reanudación.
