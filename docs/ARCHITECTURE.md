# Arquitectura de ROMVault

ROMVault es una aplicación de escritorio estilo Big Picture para Linux (Wayland/X11) construida con **Tauri 2 + Rust + Svelte 5 Runes + Tailwind CSS v4 + SQLite (`rusqlite`)**, con **10 consolas 100% integradas** dentro de una única ventana.

## Mapa de Módulos Backend (`src-tauri/src/`)

| Módulo | Responsabilidad |
|---|---|
| `lib.rs` / `main.rs` | Arranque Tauri 2, configuración WebKitGTK (Autoplay, bloqueo pinch-to-zoom), clientes HTTP separados (`http_client` 15 s vs `download_client` sin timeout global), tareas de precarga/zero-setup y comandos IPC. |
| `config.rs` | Persistencia en `~/.config/romvault/config.toml`, saneamiento automático (`AppConfig::sanitize()`), migración de colecciones obsoletas y creación automática de estructura en equipos limpios. |
| `consoles.rs` | Metadatos de las 10 consolas, parser No-Intro/Redump (`parse_rom_filename`) y detector multidisco (`parse_disc_info`: `Disc 1..N`, `CD 1`, `Disk 1`, exclusión de `Passport`/`Bonus Disc`). |
| `db/` | SQLite WAL (`romvault.db`), agrupación por `(console, game_key)`, variantes regionales/idioma/multidisco (`get_game_variants`, `get_discs_for_rom`, `get_ranked_mirrors_for_rom`) y cola de descargas. |
| `downloads/` | `DownloadManager` con concurrencia controlada, `build_download_http_client()` sin timeout global, reanudación HTTP `Range` en el mismo espejo (mín. 4 reintentos + backoff), detección de EOF truncado y `aria2.rs` con resolución de metadatos magnet, limpieza de procesos hijos y fallback automático a HTTP. |
| `sources/` | Conectores paralelos (`archive_org`, `retrostic`, `vimm`, `json_feed`, `minerva`, `romsfun`, `wowroms`, `lolroms`) y motor de puntuación adaptativa (`ranking.rs`). |
| `verify/` | `hasher.rs` (CRC32/MD5/SHA1 en una sola pasada + hash interno ZIP), `dat.rs` (No-Intro/Redump), `organizer.rs` (extracción nativa `.zip`/`.7z` vía `sevenz-rust2`, generación automática de `.m3u` multidisco e importador local `import_local_roms_with_client` con autodetección por magic bytes/cabeceras y copia atómica de pistas `.cue`/`.gdi`/`.m3u`). |
| `metadata/` | `libretro_thumbs.rs` (índice GitHub Trees + fallback `Named_Titles`/`Named_Snaps` + Virtual Console), `gametdb.rs` (portadas 3DS verificadas con `HEAD`), `openvgdb.rs`, `wikipedia.rs` (sinopsis + `pageimages`), `retroapi.rs`, `screenscraper.rs`, `igdb.rs`, `thegamesdb.rs`. |
| `player/` | `mod.rs` (`PlayerServer` HTTP embebido para 7 cores WASM, SRAM y save states), `cores.rs` (núcleos Libretro `.so`, descompresión `.7z` nativa `sevenz-rust2` y `.m3u` resueltos), `native_host.rs` (runner Libretro GL embebido vía `NativeFrameHub` WebGL2 + `RETRO_ENVIRONMENT_SET_DISK_CONTROL_INTERFACE` / `EXT`), `bios.rs` (BIOS open-source automáticas) y `presets.rs`. |

## Mapa de Frontend (`src/`)

- `src/app.css`: Tema oscuro Big Picture, responsive cards (`1280×800` a `2560×1440`) y estilos de foco `#00d4ff`.
- `src/lib/stores/`: `api.ts` (tipado Tauri IPC), `i18n.svelte.ts` (ES/EN completo), `library.svelte.ts`, `downloads.svelte.ts`, `gamepad.svelte.ts`.
- `src/lib/components/`: `Card.svelte` (encuadre ambiental sin huecos negros ni recortes), `ShelfRow.svelte` (scroll horizontal con padding seguro sin cortes), `DetailView.svelte` (regiones, idiomas y selector multidisco), `ImportModal.svelte` (importador de archivos/carpetas + Drag & Drop), `DownloadQueue.svelte`, `Navbar.svelte`, `SearchBar.svelte`.
- `src/routes/`: `/` (Home Hero + estantes), `/search`, `/detail/[id]`, `/mylist`, `/downloads`, `/play/[id]` (reproductor integrado 10 consolas con HUD unificado + cambio de disco en vivo) y `/settings`.
