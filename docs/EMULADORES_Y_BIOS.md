# Guía de Emuladores Integrados y BIOS

ROMVault integra las **10 consolas** directamente dentro de la aplicación. No necesitas instalar RetroArch, DuckStation, PCSX2, Flycast, Azahar ni paquetes Flatpak.

## 1. Matriz de núcleos, formatos y BIOS

| Consola | Núcleo por defecto | Formatos recomendados | Estado BIOS |
| :--- | :--- | :--- | :--- |
| **SNES** | Snes9x (WASM) | `.sfc`, `.smc`, `.zip`, `.7z` | No requiere BIOS |
| **N64** | Mupen64Plus-Next (WASM) | `.z64`, `.n64`, `.v64`, `.zip` | No requiere BIOS |
| **GBA** | mGBA (WASM) | `.gba`, `.zip`, `.7z` | HLE integrado; opcional `gba_bios.bin` (`emibios`, instalable desde Ajustes) |
| **GB** | Gambatte (WASM) | `.gb`, `.zip`, `.7z` | HLE integrado; opcional `gb_bios.bin` (`SameBoy`, instalable desde Ajustes) |
| **GBC** | Gambatte (WASM) | `.gbc`, `.zip`, `.7z` | HLE integrado; opcional `gbc_bios.bin` (`SameBoy`, instalable desde Ajustes) |
| **Nintendo DS** | DeSmuME (WASM) / melonDS (WASM) | `.nds`, `.zip`, `.7z` | DeSmuME no requiere BIOS. Si colocas `bios7.bin`, `bios9.bin` y `firmware.bin` en `~/Games/BIOS/`, se activa melonDS |
| **PS1** | PCSX-ReARMed (WASM HLE / GL nativo `.7z`) | `.chd`, `.zip`, `.bin`/`.cue`, `.pbp`, `.7z` | HLE integrado (funciona sin BIOS). Opcional: dump retail `scph5501.bin` en `~/Games/BIOS/` |
| **Dreamcast** | Flycast (Libretro GL embebido) | `.chd`, `.gdi`, `.cdi`, `.zip`, `.7z` | HLE BIOS activado por defecto + VMU `A1` automática. Opcional: `~/Games/BIOS/dc/dc_boot.bin` y `dc_flash.bin` |
| **PS2** | Play! HLE / LRPS2 (Libretro GL embebido) | `.iso`, `.chd`, `.cso`, `.bin` | **Play! HLE** arranca sin BIOS. Si añades tu dump BIOS PS2 de 4 MB (`scph39001.bin`, etc.) en `~/Games/BIOS/`, ROMVault activa automáticamente **LRPS2 / PCSX2** |
| **Nintendo 3DS** | Azahar / Citra (Libretro GL embebido) | `.3ds`, `.cci` (descifrados), `.3dsx`, `.cia` | No requiere BIOS (HLE integrado). Las ROMs cifradas requieren descifrado previo |

## 2. Perfiles generales y ajustes individuales (incluye Steam Deck)

Desde **Ajustes → 2. Emulación**, puedes elegir un perfil general para las 10 consolas y, además, personalizar individualmente cualquier consola:
- **Óptimo HD 2x (Recomendado):** equilibrio de nitidez, fidelidad y fluidez inspirado en Batocera + RetroDECK + Libretro.
- **Steam Deck (800p · 16:10):** perfil dedicado para pantalla 1280×800 y APU AMD RDNA 2 a 15W (3DS 2x píxel perfecto + trackpad/táctil, PS2 2x + MTVU + 16:9 widescreen, Dreamcast 1280×960 anisotrópico 4x).
- **Fiel al original (1x):** resolución nativa sin reescalado, dithering original y colorimetría LCD fiel.
- **Máximo rendimiento:** 1x en 3D, multihilo y filtros ligeros para 60 FPS en equipos modestos.
- **Alta definición 3x:** reescalado 3x y anisotrópico 16x para GPUs potentes.

## 3. Precarga 100% offline

Desde **Ajustes → 2. Emulación → Pre-descargar los 10 motores offline**, ROMVault descarga y guarda localmente:
- Los archivos base de EmulatorJS y los 7 núcleos WASM (incluidas las variantes `-legacy-wasm.data`) en `~/.local/share/romvault/ejs-cache/`.
- Los núcleos Libretro GL nativos (`flycast_libretro.so`, `azahar_libretro.so`, `citra_libretro.so`, `play_libretro.so`, `pcsx2_libretro.so`, `pcsx_rearmed_libretro.so`) en `~/.local/share/romvault/cores/`.

## 3. BIOS open-source opcionales

Desde **Ajustes → BIOS del sistema → Descargar / Verificar BIOS Open-Source**, ROMVault descarga e instala en `~/Games/BIOS/` únicamente firmware open-source legal (sin sobrescribir nunca tus volcados retail):
- `openbios.bin` (PS1, MIT)
- `gba_bios.bin` (GBA, `emibios`)
- `gb_bios.bin` y `gbc_bios.bin` (GB/GBC, `SameBoy` MIT)
- `bios7.bin` y `bios9.bin` (NDS, `melonDS FreeBIOS` BSD-2-Clause)

## 4. Solución de problemas frecuentes

### Sin audio en consolas WASM (WebKitGTK)
Asegúrate de tener instalados `gst-plugins-good` y `gst-plugin-pipewire` (en Arch/CachyOS) o `gstreamer1.0-plugins-good` y `gstreamer1.0-pipewire` (en Debian/Ubuntu). Si no tienes permisos `sudo`, puedes copiar `libgstautodetect.so`, `libgstpulseaudio.so`, `libgstwavparse.so` y `libgstinterleave.so` en `~/.local/share/romvault/gst-plugins/` y ROMVault los cargará automáticamente al arrancar.

### Un juego de 3DS no arranca
Verifica que la imagen `.3ds`/`.cci` esté **descifrada** (flag NCCH `NoCrypto`). Las imágenes cifradas requieren claves de consola.

### Mejorar compatibilidad en juegos exigentes de PS2
Por defecto ROMVault usa **Play! PS2 HLE** para que puedas jugar de inmediato sin BIOS. Si algún título concreto de PS2 presenta fallos gráficos o no arranca en Play!, coloca el volcado legal de la BIOS de tu consola PlayStation 2 (archivo de 4 MB, p. ej. `scph39001.bin`) en `~/Games/BIOS/` y ROMVault cambiará automáticamente al motor **LRPS2 / PCSX2**.
