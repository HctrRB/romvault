---
name: romvault-sources
description: >-
  Procedimiento para auditar y depurar fuentes de ROMs, descargas HTTP con Range,
  espejos aria2c/Minerva, soporte multidisco y cobertura de portadas 3DS (Libretro + GameTDB + Wikipedia).
  Activar cuando fallen descargas, espejos, colecciones de Archive.org o carátulas.
---

# Auditoría de Fuentes, Descargas y Portadas en ROMVault

## 1. Arquitectura de Descargas
- **Clientes HTTP separados (`src-tauri/src/lib.rs`, `downloads/mod.rs`):**
  - `http_client`: timeout global 15 s (solo búsquedas y metadatos).
  - `download_client` (`build_download_http_client()`): **SIN timeout global**, `connect_timeout(15s)`, `read_timeout(60s)`, `tcp_keepalive(30s)`.
- **Política de reintentos y fallback (`downloads/mod.rs`):**
  - Ante cortes transitorios (EOF truncado, reset, `429`/`503`) con `> 0` bytes en `.part`, reanudar en el **mismo espejo** con `Range: bytes=<offset>-` (mín. 4 reintentos, backoff `1s → 2s → 4s → 8s`) validando `206 Partial Content` y `Content-Range`.
  - Cambiar de espejo solo ante error permanente (`401`/`403`/`404`/`410`, HTML anti-hotlink, URL inválida), TTFB stall (`20s` al `0%`) o agotamiento de reintentos.
  - Al cambiar de espejo, borrar el `.part` anterior y resetear `downloaded_bytes`/`progress_pct` a 0.

## 2. Auditoría de Colecciones Archive.org y `aria2c`
- Nunca mantener colecciones rotas o con archivos cifrados (`DreamcastSelfBoot`, `nds_apfix`, `3ds-cia-undatted-encrypted`); `AppConfig::sanitize()` las purga automáticamente.
- Verificar en vivo `Archive.org`, `Retrostic`, `Vimm's Lair`, `FC2 JSON` y `Minerva`.
- Para `aria2c` (`downloads/aria2.rs`): no pasar `--select-file` sobre `magnet:` sin resolver antes el `.torrent` con `--bt-metadata-only=true --bt-save-metadata=true`. Si `aria2c` no está instalado o falla, el gestor debe saltar automáticamente al siguiente espejo HTTP directo.

## 3. Cobertura de Portadas 3DS
Cadena de resolución en `src-tauri/src/metadata/`:
1. `libretro_thumbs.rs` (`Nintendo_-_Nintendo_3DS` `Named_Boxarts`, normalizando `(EU)`/`(US)`/`(JP)`, prefijos `2in1 -` y romanos `II`→`2`).
2. Virtual Console (`(GB)`, `(GBC)`, `(GBA)`, `(SNES)`) → índice `Named_Boxarts` de la consola original.
3. **GameTDB** (`gametdb.rs`): `3dstdb.txt` cacheado en SQLite + `art.gametdb.com/3ds/coverHQ/{REG}/{ID}.jpg` / `coverM`, verificado con `HEAD` (`200 OK` + `image/*`).
4. `libretro_thumbs.rs` `Named_Titles` / `Named_Snaps` (verificado con `HEAD`).
5. **OpenVGDB** local SQLite y **Wikipedia** `pageimages` (`wikipedia.rs`, verificado con `HEAD`).

Comprobar cobertura en SQLite:
```bash
sqlite3 ~/.local/share/romvault/romvault.db \
  "SELECT COUNT(*) total, SUM(CASE WHEN boxart_url IS NOT NULL AND boxart_url != '' THEN 1 ELSE 0 END) with_cover FROM roms WHERE console='3ds';"
```
