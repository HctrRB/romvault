# ROMVault — Hoja de Ruta (Roadmap)

## Completado (v0.4.6)
- [x] **10 consolas 100% integradas** dentro de ROMVault (7 WASM + 3 Libretro GL embebidos vía `NativeFrameHub` WebGL2, 0 ventanas externas).
- [x] **Multidisco real (PS1, Dreamcast, PS2):** detección `Disc 1..N`, exclusión de `Passport`/`Bonus Disc`, descarga de todos los discos o individuales, playlists `.m3u` automáticas y cambio de disco en vivo en el HUD (`RETRO_ENVIRONMENT_SET_DISK_CONTROL_INTERFACE` / `EXT`).
- [x] **Descargas fiables sin cortes a los 15 s:** cliente HTTP dedicado sin timeout global, reanudación HTTP `Range` validada (`206` + `Content-Range`) en el mismo espejo ante fallos transitorios y fallback limpio solo ante errores permanentes o TTFB stall.
- [x] **Zero-Setup y `aria2` robusto:** descompresión `.7z` nativa en Rust (`sevenz-rust2`), `aria2c` opcional con resolución de metadatos magnet, 0 procesos huérfanos, fallback automático a HTTP directo y primer arranque autocontenido en equipos con `HOME` vacío.
- [x] **Importador local completo:** archivos y carpetas recursivos, Drag & Drop sobre la ventana, autodetección inteligente de consola, copia atómica de `.cue`/`.bin`/`.gdi`/`.m3u`, verificación DAT y enriquecimiento automático de portadas/sinopsis.
- [x] **Portadas Nintendo 3DS:** emparejamiento mejorado en `libretro-thumbnails`, soporte Virtual Console, integración gratuita de **GameTDB** (`3dstdb.txt` + `coverHQ`/`coverM`) y respaldo Wikipedia `pageimages` verificado con `HEAD`.
- [x] **Interfaz Big Picture sin recortes:** padding seguro en filas/cuadrículas, fondo ambiental difuminado detrás de carátulas completas (`object-contain`) y optimizaciones `loading="lazy"` + `content-visibility: auto`.
- [x] **Workspace profesional de Antigravity:** `AGENTS.md`, `.agents/rules/`, `.agents/skills/` y documentación viva.

## Próximos Pasos (Backlog Priorizado)
1. **Sincronización en la nube de partidas (SRAM / Save States):** respaldo opcional vía WebDAV / carpeta sincronizada (Syncthing/Nextcloud/Steam Deck).
2. **RetroAchievements integrado:** soporte opcional de logros en los núcleos Libretro nativos y WASM desde Ajustes.
3. **Empaquetado distribuible (.AppImage / Flatpak / PKGBUILD AUR):** automatizar artefactos portables para CachyOS, Arch Linux y SteamOS (bajo petición explícita).
4. **Colecciones personalizadas del usuario:** permitir crear estantes propios en Mi Lista (p. ej. "JRPGs", "Cooperativo sofá") y ordenarlos con mando.
5. **Shaders y perfiles por juego:** guardar sobrescrituras individuales de filtro/resolución por `rom_id` además de por consola.
