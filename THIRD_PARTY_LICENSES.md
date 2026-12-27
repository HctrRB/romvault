# Licencias de Terceros y Atribuciones

ROMVault se distribuye bajo la licencia **MIT** (ver [LICENSE](LICENSE)).

El proyecto utiliza bibliotecas open-source en tiempo de compilación y puede descargar bajo demanda motores de emulación Libretro/EmulatorJS y BIOS open-source legales desde sus repositorios oficiales. Ninguno de esos binarios externos ni archivos con derechos de autor se incluye dentro del código fuente de este repositorio.

---

## 1. Frameworks y Bibliotecas Principales

| Componente | Licencia | Uso en ROMVault |
| :--- | :--- | :--- |
| [Tauri 2](https://github.com/tauri-apps/tauri) | MIT / Apache-2.0 | Marco de aplicación de escritorio Rust + WebKitGTK |
| [Svelte 5 & SvelteKit](https://github.com/sveltejs/svelte) | MIT | Interfaz reactiva estilo Big Picture |
| [Tailwind CSS v4](https://github.com/tailwindlabs/tailwindcss) | MIT | Sistema de estilos y diseño |
| [rusqlite](https://github.com/rusqlite/rusqlite) (SQLite bundled) | MIT / Public Domain | Base de datos local de biblioteca, cachés y descargas |
| [Tokio](https://github.com/tokio-rs/tokio) | MIT | Runtime asíncrono para descargas y servidor HTTP local |
| [Reqwest](https://github.com/seanmonstar/reqwest) | MIT / Apache-2.0 | Cliente HTTP/2 con `rustls` |
| [libloading](https://github.com/nagisa/rust_libloading) | ISC | Carga dinámica de núcleos Libretro `.so`, SDL2 y OpenGL |
| [webkit2gtk-rs](https://github.com/tauri-apps/webkit2gtk-rs) | MIT | Políticas de reproducción automática y WebAudio en Linux |
| [SDL2](https://www.libsdl.org/) (`libSDL2-2.0.so.0`, carga dinámica) | Zlib | Ventana nativa Wayland/X11, contexto OpenGL, audio y mandos |

---

## 2. Motores de Emulación (descargados bajo demanda)

ROMVault no empaqueta ni redistribuye estos núcleos en el repositorio; los descarga en local en `~/.local/share/romvault/` desde el CDN oficial de EmulatorJS o el buildbot oficial de Libretro (`buildbot.libretro.com`) cuando el usuario los utiliza o los precarga.

| Motor / Núcleo | Consola(s) | Licencia del proyecto original |
| :--- | :--- | :--- |
| [EmulatorJS](https://github.com/EmulatorJS/EmulatorJS) | Entorno WASM | GPL-3.0 |
| [Snes9x](https://github.com/snes9xgit/snes9x) | SNES | Licencia Snes9x (uso no comercial) |
| [Mupen64Plus-Next](https://github.com/libretro/mupen64plus-libretro-nx) | N64 | GPL-2.0 |
| [mGBA](https://github.com/mgba-emu/mgba) | GBA | MPL-2.0 |
| [Gambatte](https://github.com/libretro/gambatte-libretro) | GB / GBC | GPL-2.0 |
| [DeSmuME](https://github.com/TASEmulators/desmume) | Nintendo DS | GPL-2.0 |
| [melonDS](https://github.com/melonDS-emu/melonDS) | Nintendo DS | GPL-3.0 |
| [PCSX-ReARMed](https://github.com/libretro/pcsx_rearmed) | PlayStation (PS1) | GPL-2.0 |
| [Beetle PSX HW](https://github.com/libretro/beetle-psx-libretro) | PlayStation (PS1) | GPL-2.0 |
| [Flycast](https://github.com/flyinghead/flycast) | Sega Dreamcast | GPL-2.0 |
| [Play!](https://github.com/jpd002/Play-) | PlayStation 2 (PS2) | BSD-2-Clause |
| [LRPS2 / PCSX2](https://github.com/libretro/LRPS2) | PlayStation 2 (PS2) | GPL-3.0 |
| [Azahar](https://github.com/azahar-emu/azahar) / Citra | Nintendo 3DS | GPL-2.0 |

---

## 3. BIOS Open-Source (descargables opcionalmente desde Ajustes)

| BIOS | Consola | Origen y Licencia |
| :--- | :--- | :--- |
| **PCSX-Redux OpenBIOS** (`openbios.bin`) | PS1 | Debian `pcsx-redux-openbios` — MIT |
| **emibios** (`gba_bios.bin`) | GBA | [coolbho3k/emibios](https://github.com/coolbho3k/emibios) — Open-Source |
| **SameBoy Boot ROMs** (`gb_bios.bin`, `gbc_bios.bin`) | GB / GBC | [LIJI32/SameBoy](https://github.com/LIJI32/SameBoy) — MIT |
| **melonDS FreeBIOS** (`bios7.bin`, `bios9.bin`) | Nintendo DS | [melonDS-emu/melonDS](https://github.com/melonDS-emu/melonDS) — BSD-2-Clause |

---

## 4. Bases de Metadatos y Preservación

- **No-Intro** y **Redump** (DATs públicos de verificación por hash CRC32/MD5/SHA1).
- **Libretro Thumbnails** (`thumbnails.libretro.com` — portadas y capturas comunitarias).
- **OpenVGDB** (`OpenVGDB/OpenVGDB` — base de datos SQLite offline de metadatos).

---

## Aviso Legal

ROMVault es una herramienta de gestión, verificación y ejecución de copias de seguridad personales y software libre/homebrew. **Este repositorio no aloja ni distribuye ROMs comerciales ni BIOS propietarias.** El usuario es el único responsable de cumplir la legislación vigente en su jurisdicción y utilizar únicamente copias legales de sus propios juegos y consolas.
