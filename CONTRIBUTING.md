# Guía de contribución

¡Gracias por tu interés en mejorar **ROMVault**!

## Reglas generales

1. **Todo el código nuevo y los textos de interfaz deben estar en español** (comentarios, mensajes de error y etiquetas de UI).
2. **Sin dependencias externas obligatorias ni Flatpaks:** los motores de emulación deben permanecer integrados y autocontenidos dentro de ROMVault (`~/.local/share/romvault/`).
3. **Sin ROMs ni BIOS propietarias:** nunca subas ROMs con derechos de autor, volcados de BIOS propietarios ni claves privadas al repositorio.
4. **Cero advertencias:** todos los PRs deben pasar `npm run check`, `cargo test --lib` y `cargo check --all-targets` sin errores ni advertencias.

## Flujo de trabajo

1. Haz un fork del repositorio y crea una rama descriptiva:
   ```bash
   git checkout -b fix/mi-mejora
   ```
2. Implementa tus cambios y añade tests unitarios en Rust (`#[cfg(test)]`) para cada corrección o nueva funcionalidad.
3. Ejecuta las validaciones antes de abrir el Pull Request:
   ```bash
   npm run check
   cargo test --manifest-path src-tauri/Cargo.toml --lib
   cargo check --manifest-path src-tauri/Cargo.toml --all-targets
   ```
4. Abre un Pull Request explicando claramente qué problema resuelve y cómo lo probaste.

## Reportar errores

Usa la plantilla de [Reporte de error](.github/ISSUE_TEMPLATE/bug_report.md) e incluye distribución Linux, sesión gráfica (Wayland/X11), consola afectada y logs relevantes.
