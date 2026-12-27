# Arquitectura Técnica de ROMVault

ROMVault está construido sobre **Tauri 2 (Rust)** en el backend, **Svelte 5 + SvelteKit + Tailwind CSS v4** en el frontend, y **SQLite (`rusqlite`)** para persistencia y cachés locales.

## Visión general

```
┌──────────────────────────────────────────────────────────────────────┐
│                         ROMVault (Tauri 2)                           │
│                                                                      │
│  ┌──────────────────────────────┐   ┌────────────────────────────┐   │
│  │  Frontend Svelte 5 (UI)      │   │  Backend Rust              │   │
│  │  - Home estilo Netflix       │◄─►│  - Comandos Tauri IPC      │   │
│  │  - Buscar / Mi Lista / Cola  │   │  - SQLite + Caché RAM      │   │
│  │  - Vista /play/[id]          │   │  - DownloadManager + Rank  │   │
│  │  - Ajustes / BIOS / Disco    │   │  - Verificador No-Intro    │   │
│  └──────────────┬───────────────┘   └──────────┬──────────┬──────┘   │
│                 │                              │          │          │
│     ┌───────────▼───────────┐                  │          │          │
│     │ iframe /player/{id}   │◄─────────────────┘          │          │
│     │ PlayerServer HTTP/1.1 │  (7 consolas WASM:          │          │
│     │ 127.0.0.1:efímero     │   SNES, N64, GBA, GB,       │          │
│     │ - /ejs/ (offline)     │   GBC, DS, PS1)             │          │
│     │ - /rom/ (HEAD+Range)  │                             │          │
│     │ - /bios/ /sram/ /state│                             │          │
│     │ - /media/ (portadas)  │                             │          │
│     └───────────────────────┘                             │          │
│                                                           ▼          │
│                                       ┌──────────────────────────┐   │
│                                       │ Subproceso aislado       │   │
│                                       │ romvault --internal-player│  │
│                                       │ Host Libretro GL (SDL2)  │   │
│                                       │ - Dreamcast (Flycast)    │   │
│                                       │ - PS2 (Play! / LRPS2)    │   │
│                                       │ - 3DS (Azahar / Citra)   │   │
│                                       │ - PS1 .7z (PCSX-ReARMed) │   │
│                                       └──────────────────────────┘   │
└──────────────────────────────────────────────────────────────────────┘
```

## 1. Arquitectura dual de emulación integrada

### A. Núcleos Libretro WASM (`src-tauri/src/player/mod.rs`)
- **Consolas:** SNES (`snes9x`), N64 (`mupen64plus_next`), GBA (`mgba`), GB/GBC (`gambatte`), DS (`desmume` / `melonds`) y PS1 (`pcsx_rearmed` en modo HLE para `.chd`, `.zip`, `.bin`, `.cue`, `.pbp`).
- **`PlayerServer` local HTTP/1.1:** escucha en `127.0.0.1:0` (puerto efímero) y sirve:
  - `/player/{id}`: HTML limpio sin cabeceras COOP/COEP restrictivas, con opciones óptimas por núcleo, shim seguro de `navigator.wakeLock`, telemetría `/telemetry` y desbloqueo automático de `AudioContext`.
  - `/rom/{id}/{file}`: streaming con soporte completo de `HEAD` y `Range` (HTTP `206 Partial Content`) y segunda defensa por *magic bytes*.
  - `/ejs/*`: proxy con caché offline permanente en `~/.local/share/romvault/ejs-cache/` (incluyendo variantes `-legacy-wasm.data` usadas por WebKitGTK 4.1).
  - `/sram/{id}` y `/state/{id}`: persistencia binaria en `~/Games/Saves/romvault/` y `~/Games/States/romvault/`.
  - `/media/*`: servicio seguro de portadas cacheadas localmente (bloquea `..`).
- **Audio WebKitGTK 4.1:**
  - En `src-tauri/src/main.rs`, si existe `~/.local/share/romvault/gst-plugins/`, se antepone a `GST_PLUGIN_PATH` antes de inicializar GTK/WebKitGTK.
  - En `src-tauri/src/lib.rs`, `setup()` activa `set_media_playback_requires_user_gesture(false)` y `AutoplayPolicy::Allow` vía `webkit2gtk` para que `AudioContext` arranque inmediatamente en `running@44100`.

### B. Host Libretro GL Nativo Embebido (`src-tauri/src/player/native_host.rs` y `cores.rs`)
- **Consolas:** Dreamcast (`flycast_libretro.so`), PS2 (`play_libretro.so` HLE / `pcsx2_libretro.so`), 3DS (`azahar_libretro.so` / `citra_libretro.so`) y PS1 `.7z` multipista (`pcsx_rearmed_libretro.so`).
- **Auto-invocación (`--internal-player`):** el proceso padre lanza su propio ejecutable (`std::env::current_exe()`) con el flag interno `--internal-player`. Esto ejecuta SDL2 y Wayland/EGL en el hilo principal del proceso hijo, evita conflictos de bucle de eventos con GTK3 y aísla la interfaz ante cualquier error de una ROM corrupta o cifrada.
- **Carga dinámica sin dependencias extra en compilación:** usa `libloading` para cargar en tiempo de ejecución `libSDL2-2.0.so.0`, `libGL.so.1` y el núcleo `*_libretro.so` desde `~/.local/share/romvault/cores/`.
- **Pipeline de vídeo, audio y entrada:**
  - OpenGL 3.2–4.3 Core/Compat (según lo solicitado por el núcleo en `RETRO_ENVIRONMENT_SET_HW_RENDER`) con FBO propio (`GL_RGBA8` + `GL_DEPTH24_STENCIL8`) y `glBlitFramebuffer` manteniendo relación de aspecto. Incluye ruta software (`XRGB8888`, `RGB565`, `0RGB1555`) para núcleos sin aceleración HW.
  - Audio en tiempo real mediante `SDL_OpenAudioDevice` + `SDL_QueueAudio` con control de latencia máxima (~140 ms).
  - Entrada unificada: teclado, mandos `SDL_GameController` (con hotplug y combos `Select+Start/R1/L1`), puntero `RETRO_DEVICE_POINTER` (pantalla táctil 3DS) y `retro_set_controller_port_device(0/1, JOYPAD)`.
  - Canal IPC ligero por `stdin`/`stdout` (`SAVE_STATE`, `LOAD_STATE`, `TOGGLE_FULLSCREEN`, `QUIT` y eventos JSON `RV_NATIVE:{...}`) consumido por `/play/[id]/+page.svelte`.

## 2. Catálogo, descargas y verificación

- **Base de datos (`src-tauri/src/db/`):** SQLite con agrupación canónica por `(console, game_key)` para mostrar 1 sola ficha por juego con selector de regiones y todos sus espejos ordenados.
- **Ranking adaptativo (`src-tauri/src/sources/ranking.rs`):** `SourceSpeedTracker` mantiene velocidad media exponencial (EMA) y latencia por fuente, penaliza temporalmente espejos fallidos y ejecuta fallback en cascada.
- **Normalización y verificación (`src-tauri/src/verify/`):** `normalize_rom_archive_on_disk()` inspecciona los primeros 8 bytes del archivo descargado, extrae cartuchos desde ZIPs ignorando archivos basura (`.txt`, `.nfo`), calcula CRC32/MD5/SHA1, verifica contra DATs No-Intro/Redump y organiza en `~/Games/ROMs/{consola}/{región}/`.
