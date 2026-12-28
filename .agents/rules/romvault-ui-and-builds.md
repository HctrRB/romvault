---
description: Convenciones de interfaz Big Picture, accesibilidad con mando y disciplina de compilación en ROMVault.
---

# Reglas de UI y Builds en ROMVault

## Estándares de Interfaz (Svelte 5 + Tailwind v4)
- Usar exclusivamente Svelte 5 Runes (`$state`, `$derived`, `$effect`, `$props`).
- Toda cadena visible debe existir en español (`es`) e inglés (`en`) dentro de `src/lib/stores/i18n.svelte.ts`.
- Mantener textos cortos y limpios en Home, Explorar, Detalle, Mi Lista, Descargas y Reproductor; reservar explicaciones técnicas detalladas para la vista de Ajustes.
- Carátulas (`Card.svelte`, `DetailView.svelte`, Hero): usar siempre fondo ambiental difuminado (`blur-xl opacity-35 scale-110`) + imagen completa `object-contain` para soportar cajas horizontales (N64/SNES), cuadradas (PS1/DC) y verticales (3DS/PS2) sin huecos negros ni recortes del arte.
- Contenedores con scroll horizontal (`ShelfRow.svelte`, píldoras de consolas): mantener padding vertical seguro (`py-6 -my-3`) para no recortar nunca el borde `#00d4ff` ni la sombra al enfocar o pasar el ratón.
- Mantener bloqueado el pinch-to-zoom de dos dedos y `Ctrl+rueda`, y mantener la navegación con mando Big Picture pausada automáticamente en `/play/`.
- Aplicar `loading="lazy" decoding="async"` en carátulas y `content-visibility: auto` en filas y listas largas.

## Disciplina de Compilación y Calidad
- Nunca ejecutar `npm run tauri build` repetidamente en mitad del desarrollo.
- Ciclo obligatorio:
  1. `npm run check`
  2. `cargo test --manifest-path src-tauri/Cargo.toml --lib`
  3. `cargo check --manifest-path src-tauri/Cargo.toml --all-targets`
  4. Solo cuando todo está verde y verificado: `npm run tauri build -- --no-bundle` y copia a `/home/hector/.local/bin/romvault`.
