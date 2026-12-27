# Registro de cambios (Changelog)

Todos los cambios notables de **ROMVault** se documentan en este archivo siguiendo [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y [Versionado Semántico](https://semver.org/lang/es/).

---

## [0.4.5] — 2026-12-27

### Resumen
Gran actualización de experiencia de usuario, configuración y calidad del catálogo: **5 perfiles generales de emulación** (incluyendo un perfil dedicado para **Steam Deck 800p**) más **ajustes individuales por consola**, interfaz bilingüe **Español / English**, **bloqueo nativo de pinch-to-zoom** en touchpad Wayland, menú de Ajustes rediseñado en 6 secciones lógicas sin duplicados, y auditoría completa del buscador con **paginación real**, ordenación, **0 duplicados**, reparación automática de portadas 404/hotlink y selector de **Región + Idioma** dentro de cada juego.

### Añadido
- **Perfiles generales de emulación + sobrescrituras individuales (`src-tauri/src/player/presets.rs`, `config.rs`, `settings/+page.svelte`):**
  - 5 perfiles con descripción clara y claves Libretro 100% verificadas contra los binarios reales `.so` y `.wasm.data`:
    - **Óptimo HD 2x** *(Recomendado — Batocera + RetroDECK + Libretro)*
    - **Steam Deck (800p · 16:10)** *(dedicado para pantalla 1280×800, APU AMD RDNA 2 a 15W, 3DS 2x píxel perfecto + trackpad, PS2 2x + MTVU + widescreen, Dreamcast 1280×960 anisotrópico 4x)*
    - **Fiel al original (1x)** *(Auténtico)*
    - **Máximo rendimiento** *(Ligero · 60 FPS)*
    - **Alta definición 3x** *(GPU potente)*
  - Pestañas individuales para las **10 consolas** (resolución 3D, relación de aspecto, distribución de pantallas DS/3DS, corrección de color LCD, calidad de audio, idioma de consola, opciones avanzadas `clave = valor` Libretro y vista previa en vivo de las claves efectivas).
  - Aplicación en caliente sin reiniciar ROMVault tanto en los 7 núcleos WASM como en el motor Libretro GL embebido.
- **Soporte multi-idioma Español / English (`src/lib/stores/i18n.svelte.ts`):**
  - Selector instantáneo en la barra superior (**ES / EN**) y en **Ajustes → 1. General**, persistido en `config.toml` y sincronizado con el idioma de EmulatorJS (`es-ES` / `en-US`).
- **Buscador paginado y ordenado (`search_local_roms_paged`, `search_roms_paged`, `src/routes/search/+page.svelte`):**
  - Eliminado el tope artificial de 60 resultados: paginación real con navegación arriba/abajo y contador exacto de juegos únicos.
  - Selector de ordenación: `A → Z` (por defecto), `Z → A`, `Año (recientes)` y `Descargados primero`.
- **Selector de Región + Idioma en cada ROM (`DetailView.svelte`, `get_game_variants`):**
  - Normalización automática de códigos de idioma (`Español`, `English`, `Français`, `Deutsch`, `Italiano`, `日本語`, etc.) y selección directa de región e idioma entre todas las fuentes disponibles del juego.

### Mejorado y Corregido
- **Bloqueo total de zoom con dos dedos / trackpad (`src-tauri/src/lib.rs`, `+layout.svelte`, `app.html`, `app.css`):**
  - Interceptación nativa de `gdk::EventType::TouchpadPinch` y `Ctrl+Scroll` en GTK3/Wayland, `zoom_level` fijado a `1.0`, `touch-action: pan-x pan-y`, `user-scalable=no` y bloqueo de atajos `Ctrl + / - / 0`.
- **Menú de Ajustes auditado y reorganizado en 6 secciones lógicas sin duplicados:**
  - Eliminado el bloque redundante/obsoleto de EmuDeck + instalación de Flatpaks + lista repetitiva de `romvault-integrated`.
  - Nuevo índice rápido superior: `1. General · 2. Emulación · 3. BIOS · 4. Biblioteca · 5. Fuentes · 6. Almacenamiento`.
- **Deduplicación real del catálogo (`libretro_thumbs.rs`, `db/queries.rs`):**
  - Normalización de tildes/diacríticos (`Pokémon` = `Pokemon`), corchetes truncados sin cerrar (`[E`, `[USA`, `[Europe`), versiones multipunto (`v0.2.1`–`v0.2.3`) y discos (`Disc 1/2`), con migración automática en el arranque (`recompute_all_game_keys`).
- **Reparación automática de portadas (`metadata/mod.rs`, `lib.rs`):**
  - Los índices de `libretro-thumbnails` se cargan primero en el arranque; las URLs 404 antiguas y los enlaces bloqueados por hotlink (`dl.vimm.net`) se reemplazan o limpian automáticamente (284 enlaces 404 y 69 hotlinks bloqueados → 0 en pruebas reales).
- **Motor real de descripciones sin cuenta (`metadata/openvgdb.rs`, `metadata/wikipedia.rs`, `metadata/mod.rs`):**
  - Relleno masivo offline desde `openvgdb.sqlite` en el arranque (emparejamiento normalizado por consola y título sin tildes ni artículos, propagado a todos los espejos del juego).
  - Nueva integración gratuita con la API REST de **Wikipedia (ES / EN)** como respaldo automático para Dreamcast, PS2, 3DS y juegos no cubiertos por OpenVGDB.
- **Interfaz limpia sin verborrea técnica fuera de Ajustes:** eliminados subtítulos y mensajes técnicos innecesarios en Inicio, Explorar, Descargas, Detalle y Reproductor (`"Descargando…"` en lugar de textos largos de estado).
- **Corrección de claves Libretro silenciosamente ignoradas:** sustituidas `azahar_*`/`citra_use_hw_shaders`/`play_res_factor`/`snes9x_gfx_hires`/`desmume_pointer_mouse` por las claves reales verificadas en cada núcleo (`citra_resolution_factor`, `citra_use_hw_shader`, `play_res_multi`, `snes9x_hires_blend`, `desmume_firmware_language`, `mupen64plus-BilinearMode = "3point"`, etc.).

### Verificación
- `npm run check` (`svelte-check`): 0 errores, 0 advertencias.
- `cargo test --lib`: **61/61 tests en verde**.
- `cargo check --all-targets`: 0 advertencias.
- Verificación en vivo en Wayland + auditoría SQLite: **0 portadas 404**, **0 enlaces `dl.vimm.net` bloqueados** y **0 grupos duplicados**.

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
