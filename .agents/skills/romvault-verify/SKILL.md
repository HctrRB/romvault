---
name: romvault-verify
description: >-
  Runbook completo para validar cambios en ROMVault (typecheck Svelte, tests Rust,
  compilación sin advertencias, smoke test en HOME limpio, pruebas Wayland y build release único).
  Activar cuando se vayan a verificar cambios, depurar fallos de build o instalar el binario final.
---

# Verificación y Release de ROMVault

## 1. Entorno Obligatorio
Antes de ejecutar cualquier comando en shell:

```bash
export PATH="/home/hector/.cargo/bin:/home/hector/.local/bin:$PATH"
export WAYLAND_DISPLAY=wayland-1 XDG_RUNTIME_DIR=/run/user/1000 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus
cd /home/hector/Proyectos/romvault
```

## 2. Validación Rápida (antes de compilar release)
Ejecuta los tres checks y corrige cualquier error o advertencia antes de continuar:

```bash
npm run check
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo check --manifest-path src-tauri/Cargo.toml --all-targets
```

Criterio de aceptación:
- `svelte-check`: **0 errors and 0 warnings**.
- `cargo test --lib`: **100% passed, 0 failed**.
- `cargo check --all-targets`: **0 warnings**.

## 3. Prueba de Arranque en Equipo Limpio (`HOME` vacío)
Comprueba que ROMVault funciona de fábrica sin `aria2c`, sin `7z` y sin archivos previos:

```bash
rm -rf /tmp/rv_clean_home && mkdir -p /tmp/rv_clean_home
HOME=/tmp/rv_clean_home PATH="/usr/bin:/bin" /home/hector/.local/bin/romvault >/tmp/rv_clean.log 2>&1 &
PID=$!
sleep 6
kill -TERM "$PID" 2>/dev/null || true
wait "$PID" 2>/dev/null || true
ls -la /tmp/rv_clean_home/.config/romvault /tmp/rv_clean_home/.local/share/romvault /tmp/rv_clean_home/Games
```

Verifica que se crean `config.toml`, `romvault.db`, `Games/ROMs`, `Games/BIOS`, `cores/` y `ejs-cache/`, y que no quedan procesos `romvault` ni `aria2c` huérfanos (`ps aux | grep -E 'romvault|aria2c'`).

## 4. Compilación Release Única e Instalación
Solo cuando todas las validaciones anteriores hayan pasado:

```bash
npm run tauri build -- --no-bundle
cp src-tauri/target/release/romvault /home/hector/.local/bin/romvault
chmod +x /home/hector/.local/bin/romvault
```

Verifica el binario instalado arrancándolo brevemente en Wayland y comprobando `0` errores fatales y `0` procesos zombis al cerrar.
