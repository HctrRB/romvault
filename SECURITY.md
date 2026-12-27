# Política de Seguridad

## Medidas de seguridad integradas en ROMVault

ROMVault aplica varias capas defensivas por defecto:

- **Feeds JSON seguros:** solo se aceptan URLs `https://` o `magnet:`; cualquier enlace que apunte a ejecutables peligrosos (`.exe`, `.msi`, `.bat`, `.cmd`, `.apk`, `.sh`, `.dll`, `.vbs`, `.ps1`, `.jar`, etc.) es bloqueado automáticamente.
- **Normalización por *magic bytes*:** los archivos descargados se validan por sus cabeceras binarias reales (`PK\x03\x04`, `7z`, `MComprHD`) antes de extraer o ejecutar.
- **Protección contra *path traversal*:** el servidor HTTP local (`127.0.0.1` efímero) rechaza rutas con `..` en `/media/`, `/ejs/` y `/bios/`, y la extracción ZIP usa `enclosed_name()` para evitar escrituras fuera del directorio destino.
- **Aislamiento de procesos nativos:** los núcleos C++ de Libretro se ejecutan en un subproceso aislado (`--internal-player`) sin privilegios elevados (`sudo` nunca es necesario en tiempo de ejecución).
- **Sin credenciales en texto plano en el repositorio:** las claves opcionales de ScreenScraper, IGDB o TheGamesDB se almacenan únicamente en `~/.config/romvault/config.toml` en el equipo del usuario.

## Reportar una vulnerabilidad

Si encuentras un problema de seguridad en ROMVault:

1. **No** publiques detalles explotables en un issue público.
2. Utiliza [GitHub Security Advisories](https://github.com/HctrRB/romvault/security/advisories/new) para reportarlo de forma privada al mantenedor.
3. Incluye pasos mínimos de reproducción y la versión afectada.
