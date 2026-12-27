# ROMVault

[![Versión](https://img.shields.io/badge/release-v0.4.5-00d4ff?style=for-the-badge)](https://github.com/HctrRB/romvault/releases/tag/v0.4.5)
[![Licencia](https://img.shields.io/badge/licencia-MIT-emerald?style=for-the-badge)](LICENSE)
[![Plataforma](https://img.shields.io/badge/Linux-Wayland%20%7C%20X11-16162b?style=for-the-badge)](docs/DESARROLLO.md)
[![Stack](https://img.shields.io/badge/Tauri%202-Rust%20%2B%20Svelte%205-f59e0b?style=for-the-badge)](docs/ARQUITECTURA.md)

**ROMVault** es un gestor de biblioteca, verificador No-Intro/Redump y **reproductor integrado de 10 consolas retro** para Linux (**CachyOS / Arch** y **Debian / Ubuntu**) con interfaz estilo **Big Picture / Netflix**, diseñado para usarse con mando o teclado y **sin necesidad de instalar emuladores externos ni Flatpaks**.

---

## Las 10 consolas integradas dentro de ROMVault

Todas las consolas arrancan directamente desde ROMVault con vídeo, audio, teclado, mando automático, **Save States** y **SRAM persistente**:

| Consola | Motor integrado | Tipo | BIOS requerida |
| :--- | :--- | :--- | :--- |
| **Super Nintendo (SNES)** | Snes9x | Libretro WASM | No requerida |
| **Nintendo 64 (N64)** | Mupen64Plus-Next (WebGL2) | Libretro WASM | No requerida |
| **Game Boy Advance (GBA)** | mGBA | Libretro WASM | Opcional (`emibios` open-source o HLE) |
| **Game Boy (GB)** | Gambatte | Libretro WASM | Opcional (`SameBoy` open-source o HLE) |
| **Game Boy Color (GBC)** | Gambatte | Libretro WASM | Opcional (`SameBoy` open-source o HLE) |
| **Nintendo DS (NDS)** | DeSmuME / melonDS | Libretro WASM | No requerida (`DeSmuME` HLE; `melonDS` con BIOS completa) |
| **PlayStation (PS1)** | PCSX-ReARMed (WASM HLE + GL nativo para `.7z`) | WASM + Libretro GL | No requerida (HLE integrado para `.chd`, `.zip`, `.bin`, `.pbp`, `.7z`; BIOS retail opcional) |
| **Sega Dreamcast (DC)** | Flycast (OpenGL 3.2) | Libretro GL embebido | No requerida (HLE BIOS + VMU automática; BIOS retail opcional) |
| **PlayStation 2 (PS2)** | Play! HLE / LRPS2 (OpenGL 3.2+) | Libretro GL embebido | No requerida (Play! HLE por defecto; activa LRPS2/PCSX2 si añades tu dump BIOS) |
| **Nintendo 3DS (3DS)** | Azahar / Citra (OpenGL 4.3 + táctil ratón) | Libretro GL embebido | No requerida (ROMs `.3ds`/`.cci` descifradas) |

> Consulta [docs/EMULADORES_Y_BIOS.md](docs/EMULADORES_Y_BIOS.md) para detalles de formatos, BIOS, VMU y resolución de problemas.

---

## Características principales

- **Todo integrado en un único binario:** los 7 núcleos WASM (incluyendo variantes `-legacy-wasm.data` para WebKitGTK 4.1) y los núcleos Libretro GL nativos se descargan automáticamente bajo demanda en `~/.local/share/romvault/` y pueden precargarse para uso 100% offline desde **Ajustes**.
- **Audio limpio en WebKitGTK + PipeWire:** política `AutoplayPolicy::Allow` activada en WebKitGTK 4.1 y soporte automático de plugins GStreamer userspace (`~/.local/share/romvault/gst-plugins/`) para evitar errores de `autoaudiosink`, `wavparse` o `deinterleave`.
- **5 perfiles generales de emulación + ajustes por consola:** elige entre **Óptimo HD 2x**, **Steam Deck (800p · 16:10)**, **Fiel al original (1x)**, **Máximo rendimiento** o **Alta definición 3x**, o personaliza individualmente cada una de las 10 consolas (resolución 3D, relación de aspecto, distribución DS/3DS, corrección LCD, audio, idioma y opciones avanzadas Libretro) con aplicación en caliente.
- **Interfaz bilingüe (Español / English) y experiencia escritorio/portátil pulida:** cambio instantáneo de idioma desde la barra superior o Ajustes, bloqueo nativo de pinch-to-zoom en touchpad Wayland y menú de Ajustes ordenado en 6 secciones lógicas sin duplicados.
- **Interfaz Big Picture / Netflix con buscador paginado:** filas por consola, buscador paginado y ordenado alfabéticamente sin límite de 60 juegos, ficha detallada con selector de **Región + Idioma** y contador de espejos, Mi Lista (Continuar jugando, Favoritos, Descargadas) y navegación completa con mando y teclado.
- **Descarga multi-fuente con ranking y fallback automático:** soporte para múltiples fuentes, reanudación HTTP (`Range`), normalización automática por *magic bytes* (`PK\x03\x04`, `7z`, `MComprHD`) para extraer cartuchos desde ZIPs e ignorar archivos basura, y feeds JSON personalizados con bloqueo de ejecutables inseguros.
- **Verificación y organización No-Intro / Redump:** cálculo de **CRC32**, **MD5** y **SHA1** (incluyendo el archivo interno en ZIPs), renombrado oficial y organización automática en `~/Games/ROMs/{consola}/{región}/`.
- **Metadatos y portadas:** OpenVGDB SQLite offline, Libretro Thumbnails (sin cuenta), RetroAPI, ScreenScraper.fr, IGDB y TheGamesDB, con caché local servida desde el `PlayerServer` interno.
- **Gestión de almacenamiento:** resumen de uso en disco y limpieza con un clic de temporales `.part`, rutas huérfanas y optimización `VACUUM` de SQLite.

---

## Instalación rápida (Linux x86_64)

### Opción A — Binario precompilado (Release v0.4.5)

Descarga `romvault-0.4.5-linux-x86_64.tar.gz` desde la [página de Releases](https://github.com/HctrRB/romvault/releases/tag/v0.4.5):

```bash
tar -xzf romvault-0.4.5-linux-x86_64.tar.gz
install -Dm755 romvault ~/.local/bin/romvault
romvault
```

Requisitos de sistema en tiempo de ejecución:
- **Arch / CachyOS:** `webkit2gtk-4.1`, `gtk3`, `sdl2-compat` (o `sdl2`), `mesa`, `gst-plugins-good`, `gst-plugin-pipewire`, `p7zip`, `unzip`.
- **Debian / Ubuntu:** `libwebkit2gtk-4.1-0`, `libgtk-3-0`, `libsdl2-2.0-0`, `gstreamer1.0-plugins-good`, `gstreamer1.0-pipewire`, `p7zip-full`, `unzip`.

### Opción B — Compilar e instalar con `install.sh`

```bash
git clone https://github.com/HctrRB/romvault.git
cd romvault
chmod +x install.sh
./install.sh
```

> Si ya tienes las dependencias instaladas y no quieres usar `sudo`, ejecuta `./install.sh --skip-deps`.

---

## Controles

### Navegación en la interfaz (Big Picture)

| Acción | Teclado | Mando (Xbox / DualSense / genérico) |
| :--- | :--- | :--- |
| Mover foco | Flechas | Cruceta / Stick izquierdo |
| Seleccionar / Abrir | `Enter` | `A` / Cruz |
| Volver | `Esc` | `B` / Círculo |
| Cola de descargas | `M` | `X` / Cuadrado |
| Favorito | `F` | `Y` / Triángulo |
| Cambiar sección | `Q` / `E` | `LB` / `RB` |

### Motor Libretro GL integrado (Dreamcast, PS2, 3DS, PS1 `.7z`)

| Acción | Teclado | Mando |
| :--- | :--- | :--- |
| Stick analógico izquierdo | `W` `A` `S` `D` | Stick izquierdo |
| Cruceta | Flechas | Cruceta |
| Botones principales (`B` / `A` / `Y` / `X`) | `Z`/`J`, `X`/`K`, `U`, `I` | `A` / `B` / `X` / `Y` |
| Gatillos (`L` / `R` / `L2` / `R2`) | `Q` / `E` / `1` / `3` | `LB` / `RB` / `LT` / `RT` |
| `Start` / `Select` | `Enter` / `Shift Der.` o `Backspace` | `Start` / `Select` |
| Pantalla táctil (3DS) | Clic y arrastre con ratón | — |
| Guardar / Cargar estado | `F5` / `F7` | `Select + R1` / `Select + L1` |
| Pantalla completa | `F11` o `Alt + Enter` | — |
| Pausar / Reanudar | `P` | — |
| Guardar SRAM y salir | `Esc` | `Select + Start` |

---

## Rutas locales

| Ruta | Contenido |
| :--- | :--- |
| `~/.config/romvault/config.toml` | Configuración persistente (editable desde Ajustes) |
| `~/.local/share/romvault/romvault.db` | Base de datos SQLite (catálogo, favoritos, historial, cachés) |
| `~/.local/share/romvault/ejs-cache/` | Caché offline de EmulatorJS y los 7 núcleos WASM |
| `~/.local/share/romvault/cores/` | Núcleos Libretro GL nativos (`.so`) |
| `~/.local/share/romvault/media/` | Portadas y capturas cacheadas localmente |
| `~/Games/ROMs/{consola}/{región}/` | Biblioteca organizada de ROMs |
| `~/Games/BIOS/` | BIOS open-source y dumps propios opcionales |
| `~/Games/Saves/romvault/` | Partidas guardadas SRAM / VMU / Memory Cards |
| `~/Games/States/romvault/` | Save States persistentes |

---

## Documentación

- [Arquitectura técnica](docs/ARQUITECTURA.md) — Backend Rust, `PlayerServer` HTTP/1.1, host Libretro GL embebido y frontend Svelte 5.
- [Guía de emuladores y BIOS](docs/EMULADORES_Y_BIOS.md) — Detalle por consola, HLE vs BIOS retail y solución de problemas.
- [Guía de desarrollo y pruebas](docs/DESARROLLO.md) — Compilación, tests unitarios (`60/60`), verificación en vivo y empaquetado.
- [Registro de cambios (CHANGELOG)](CHANGELOG.md) — Notas de parche detalladas por versión.
- [Licencias de terceros](THIRD_PARTY_LICENSES.md) — Atribuciones completas y aviso legal.
- [Contribuir](CONTRIBUTING.md) · [Seguridad](SECURITY.md) · [Código de Conducta](CODE_OF_CONDUCT.md).

---

## Licencia y aviso legal

Distribuido bajo licencia **MIT** — consulta [LICENSE](LICENSE) y [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).

> **Aviso:** ROMVault no incluye ni distribuye ROMs comerciales ni archivos BIOS propietarios. Está destinado únicamente a gestionar y ejecutar software libre/homebrew y copias de seguridad legales de tus propios juegos.
