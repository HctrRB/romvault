pub mod bios;
pub mod cores;
pub mod native_host;
pub mod presets;

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::config::{AppConfig, EmulationConfig};
use crate::db::queries::get_rom_by_id;
use crate::db::Database;

/// Lista oficial de los 7 cores WASM verificados (HTTP 200) en `cdn.emulatorjs.org/stable/data/`,
/// incluyendo variantes `-legacy-wasm.data` requeridas por WebKitGTK 4.1 para operación 100% offline.
pub const PRECACHE_EJS_FILES: &[&str] = &[
    "loader.js",
    "emulator.min.js",
    "emulator.min.css",
    "localization/es-ES.json",
    "compression/extract7z.js",
    "compression/extractzip.js",
    "cores/reports/snes9x.json",
    "cores/reports/mupen64plus_next.json",
    "cores/reports/mgba.json",
    "cores/reports/gambatte.json",
    "cores/reports/desmume.json",
    "cores/reports/pcsx_rearmed.json",
    "cores/reports/mednafen_psx_hw.json",
    "cores/snes9x-wasm.data",
    "cores/snes9x-legacy-wasm.data",
    "cores/mupen64plus_next-wasm.data",
    "cores/mgba-wasm.data",
    "cores/mgba-legacy-wasm.data",
    "cores/gambatte-wasm.data",
    "cores/gambatte-legacy-wasm.data",
    "cores/desmume-wasm.data",
    "cores/pcsx_rearmed-wasm.data",
    "cores/mednafen_psx_hw-wasm.data",
];

/// Información del motor integrado (WASM o Libretro Nativo GL embebido) para una ROM concreta.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerInfo {
    pub rom_id: String,
    pub console: String,
    pub supported_in_app: bool,
    /// `"wasm"` (EmulatorJS embebido) | `"native"` (Libretro GL embebido en ROMVault)
    pub engine_type: String,
    pub player_url: String,
    pub core_name: String,
    pub engine_label: String,
    pub core_installed: bool,
    pub is_downloaded: bool,
    pub needs_bios_warning: Option<String>,
    /// Ajustes estandarizados efectivos para esta consola (`fit`|`fill`|`integer`, `smooth`|`sharp`|`crt`, 0..100)
    pub display_mode: String,
    pub video_filter: String,
    pub volume: u8,
}

/// Comprueba si existen los archivos BIOS de Nintendo DS necesarios para melonDS.
pub fn has_full_nds_bios(bios_dir: &Path) -> bool {
    bios_dir.join("bios7.bin").exists()
        && bios_dir.join("bios9.bin").exists()
        && bios_dir.join("firmware.bin").exists()
}

/// Busca una BIOS retail real de PS1 (excluyendo `openbios.bin`, que cuelga PCSX-ReARMed/Beetle).
pub fn find_retail_ps1_bios(bios_dir: &Path) -> Option<(PathBuf, String)> {
    let openbios_bytes = std::fs::read(bios_dir.join("openbios.bin")).ok();
    for c in ["scph5501.bin", "scph5500.bin", "scph5502.bin", "scph1001.bin"] {
        let p = bios_dir.join(c);
        if p.exists() {
            if let Some(ref ob) = openbios_bytes {
                if std::fs::read(&p).ok().as_deref() == Some(ob.as_slice()) {
                    continue;
                }
            }
            return Some((p, c.to_string()));
        }
    }
    None
}

/// Busca una BIOS real u open-source compatible de la consola en `~/Games/BIOS/`.
pub fn find_bios_for_console(bios_dir: &Path, console: &str) -> Option<(PathBuf, String)> {
    if console == "ds" {
        if has_full_nds_bios(bios_dir) {
            return Some((bios_dir.join("bios7.bin"), "nds_bios.zip".to_string()));
        }
        return None;
    }
    if console == "ps1" {
        return find_retail_ps1_bios(bios_dir);
    }

    let candidates: &[&str] = match console {
        "gba" => &["gba_bios.bin"],
        "gb" => &["gb_bios.bin", "dmg_boot.bin"],
        "gbc" => &["gbc_bios.bin", "cgb_boot.bin"],
        _ => &[],
    };
    for c in candidates {
        let p = bios_dir.join(c);
        if p.exists() {
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("bios.bin")
                .to_string();
            return Some((p, name));
        }
    }
    None
}

/// Devuelve el núcleo EmulatorJS (Libretro WASM) óptimo según la consola, extensión y BIOS disponible.
pub fn ejs_core_for_console_and_file(
    console: &str,
    file_name: &str,
    has_bios: bool,
) -> Option<(&'static str, &'static str)> {
    let low_file = file_name.to_lowercase();
    match console {
        "snes" => Some(("snes9x", "Snes9x (Integrado WASM)")),
        "n64" => Some(("mupen64plus_next", "Mupen64Plus-Next HD (Integrado WASM)")),
        "gba" => Some(("mgba", "mGBA LCD (Integrado WASM)")),
        "gb" => Some(("gambatte", "Gambatte GB (Integrado WASM)")),
        "gbc" => Some(("gambatte", "Gambatte GBC (Integrado WASM)")),
        "ds" => {
            if has_bios {
                Some(("melonds", "melonDS (Integrado WASM)"))
            } else {
                // DeSmuME arranca al 100% sin archivos BIOS externos
                Some(("desmume", "DeSmuME HD 2x (Integrado WASM)"))
            }
        }
        "ps1" => {
            if low_file.ends_with(".7z") || has_bios {
                // Con BIOS retail PS1 usamos SwanStation GL embebido (PGXP + HD 2x/3x);
                // con .7z grandes usamos PCSX-ReARMed GL embebido
                None
            } else {
                // pcsx_rearmed WASM soporta .chd, .zip, .bin, .cue y .pbp con HLE BIOS integrado sin errores
                Some(("pcsx_rearmed", "PCSX-ReARMed HD (Integrado WASM)"))
            }
        }
        // Dreamcast, PS2 y 3DS utilizan el motor Libretro GL nativo embebido dentro de ROMVault
        _ => None,
    }
}

/// Wrapper de compatibilidad por consola.
pub fn ejs_core_for_console(console: &str) -> Option<(&'static str, &'static str)> {
    ejs_core_for_console_and_file(console, "", false)
}

/// Mejores settings por defecto verificados para cada núcleo EmulatorJS WASM
/// (usando el perfil general `optimal_hd` cuando no se pasan sobrescrituras).
pub fn default_options_for_core(console: &str, core: &str) -> Value {
    presets::build_wasm_options_json(console, core, &EmulationConfig::default())
}

pub fn build_player_info_for_rom(
    port: u16,
    rom_id: &str,
    console: &str,
    file_name: &str,
    is_downloaded: bool,
    has_bios: bool,
) -> PlayerInfo {
    build_player_info_for_rom_with_config(
        port,
        rom_id,
        console,
        file_name,
        is_downloaded,
        has_bios,
        &EmulationConfig::default(),
    )
}

pub fn build_player_info_for_rom_with_config(
    port: u16,
    rom_id: &str,
    console: &str,
    file_name: &str,
    is_downloaded: bool,
    has_bios: bool,
    emulation: &EmulationConfig,
) -> PlayerInfo {
    let bios_dir = dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("Games/BIOS");
    let display_mode = presets::effective_display_mode(console, emulation);
    let video_filter = presets::effective_video_filter(console, emulation);
    let volume = presets::effective_volume(emulation);

    if let Some(spec) = cores::native_core_for_console(console, file_name, &bios_dir) {
        let installed = cores::native_cores_dir().join(spec.file_name).exists();
        let needs_bios_warning = if console == "ps2" && spec.uses_hle_fallback {
            Some(
                "Modo Play! PS2 HLE integrado activo (arranca sin BIOS). Opcional: añade tu dump BIOS PS2 en ~/Games/BIOS/ para activar LRPS2/PCSX2 con máxima compatibilidad."
                    .to_string(),
            )
        } else {
            None
        };
        return PlayerInfo {
            rom_id: rom_id.to_string(),
            console: console.to_string(),
            supported_in_app: true,
            engine_type: "native".to_string(),
            player_url: if port != 0 {
                format!("http://127.0.0.1:{port}")
            } else {
                String::new()
            },
            core_name: spec.core_id.to_string(),
            engine_label: spec.engine_label.to_string(),
            core_installed: installed,
            is_downloaded,
            needs_bios_warning,
            display_mode,
            video_filter,
            volume,
        };
    }

    if port != 0 {
        if let Some((core, label)) = ejs_core_for_console_and_file(console, file_name, has_bios) {
            return PlayerInfo {
                rom_id: rom_id.to_string(),
                console: console.to_string(),
                supported_in_app: true,
                engine_type: "wasm".to_string(),
                player_url: format!("http://127.0.0.1:{port}/player/{}", urlencoding::encode(rom_id)),
                core_name: core.to_string(),
                engine_label: label.to_string(),
                core_installed: true,
                is_downloaded,
                needs_bios_warning: None,
                display_mode,
                video_filter,
                volume,
            };
        }
    }

    PlayerInfo {
        rom_id: rom_id.to_string(),
        console: console.to_string(),
        supported_in_app: false,
        engine_type: "external".to_string(),
        player_url: String::new(),
        core_name: console.to_string(),
        engine_label: if port == 0 {
            "Servidor interno no disponible".to_string()
        } else {
            "Consola no reconocida".to_string()
        },
        core_installed: false,
        is_downloaded,
        needs_bios_warning: None,
        display_mode,
        video_filter,
        volume,
    }
}

pub fn build_player_info(
    port: u16,
    rom_id: &str,
    console: &str,
    is_downloaded: bool,
) -> PlayerInfo {
    build_player_info_for_rom(port, rom_id, console, "", is_downloaded, false)
}

#[derive(Clone)]
pub struct PlayerServerState {
    pub db: Database,
    pub client: Client,
    pub config: Arc<RwLock<AppConfig>>,
    pub ejs_cache_dir: PathBuf,
    pub ejs_upstream_base: String,
    pub media_dir: PathBuf,
    pub states_dir: PathBuf,
    pub saves_dir: PathBuf,
    pub bios_dir: PathBuf,
}

fn normalize_ejs_base(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "https://cdn.emulatorjs.org/stable/data/".to_string()
    } else if trimmed.ends_with('/') {
        trimmed.to_string()
    } else {
        format!("{trimmed}/")
    }
}

/// Inicia el servidor HTTP/1.1 embebido en `127.0.0.1:0` para ejecutar EmulatorJS WASM
/// y servir ROMs, BIOS, portadas locales cacheadas, SRAM y save states dentro de ROMVault.
pub async fn start_player_server(
    db: Database,
    client: Client,
    config: Arc<RwLock<AppConfig>>,
) -> u16 {
    let cfg = config
        .read()
        .map(|c| c.clone())
        .unwrap_or_default();
    let base_data = AppConfig::expand_path(&cfg.paths.dats_dir)
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("/tmp/romvault"));
    let ejs_cache_dir = base_data.join("ejs-cache");
    let media_dir = AppConfig::expand_path(&cfg.paths.media_dir);
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/tmp"));
    let states_dir = home.join("Games/States/romvault");
    let saves_dir = home.join("Games/Saves/romvault");
    let bios_dir = home.join("Games/BIOS");

    let _ = std::fs::create_dir_all(&ejs_cache_dir);
    let _ = std::fs::create_dir_all(&media_dir);
    let _ = std::fs::create_dir_all(&states_dir);
    let _ = std::fs::create_dir_all(&saves_dir);
    let _ = std::fs::create_dir_all(&bios_dir);

    let listener = match TcpListener::bind("127.0.0.1:0").await {
        Ok(l) => l,
        Err(e) => {
            tracing::error!("No se pudo iniciar PlayerServer local: {e}");
            return 0;
        }
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let state = PlayerServerState {
        db,
        client,
        config,
        ejs_cache_dir,
        ejs_upstream_base: normalize_ejs_base(&cfg.general.emulatorjs_data_url),
        media_dir,
        states_dir,
        saves_dir,
        bios_dir,
    };

    tauri::async_runtime::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let _ = stream.set_nodelay(true);
            let st = state.clone();
            tauri::async_runtime::spawn(async move {
                let _ = handle_connection(stream, st).await;
            });
        }
    });

    port
}

/// Pre-descarga todos los archivos base de EmulatorJS y los 7 cores WASM al caché offline local.
pub async fn precache_all_wasm_cores(client: &Client, cfg: &AppConfig) -> Result<String, String> {
    let base_data = AppConfig::expand_path(&cfg.paths.dats_dir)
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("/tmp/romvault"));
    let ejs_cache_dir = base_data.join("ejs-cache");
    let upstream_base = normalize_ejs_base(&cfg.general.emulatorjs_data_url);
    std::fs::create_dir_all(&ejs_cache_dir).map_err(|e| e.to_string())?;

    let mut downloaded = 0usize;
    let mut cached = 0usize;
    let mut failed = Vec::new();

    let futs = PRECACHE_EJS_FILES.iter().map(|rel| {
        let cache_file = ejs_cache_dir.join(rel);
        let url = format!("{upstream_base}{rel}");
        let cli = client.clone();
        async move {
            if cache_file.exists()
                && std::fs::metadata(&cache_file)
                    .map(|m| m.len() > 64)
                    .unwrap_or(false)
            {
                return (*rel, Ok(false));
            }
            let resp = match cli.get(&url).timeout(Duration::from_secs(120)).send().await {
                Ok(r) if r.status().is_success() => r,
                Ok(r) => return (*rel, Err(format!("HTTP {}", r.status()))),
                Err(e) => return (*rel, Err(e.to_string())),
            };
            let bytes = match resp.bytes().await {
                Ok(b) if !b.is_empty() => b,
                Ok(_) => return (*rel, Err("respuesta vacía".to_string())),
                Err(e) => return (*rel, Err(e.to_string())),
            };
            if let Some(parent) = cache_file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(e) = std::fs::write(&cache_file, &bytes) {
                return (*rel, Err(e.to_string()));
            }
            (*rel, Ok(true))
        }
    });

    for (rel, res) in futures_util::future::join_all(futs).await {
        match res {
            Ok(true) => downloaded += 1,
            Ok(false) => cached += 1,
            Err(e) => failed.push(format!("{rel}: {e}")),
        }
    }

    if failed.is_empty() {
        Ok(format!(
            "Cores WASM listos offline: {downloaded} descargados, {cached} ya cacheados ({} archivos totales).",
            PRECACHE_EJS_FILES.len()
        ))
    } else {
        Ok(format!(
            "Pre-caché parcial: {downloaded} descargados, {cached} ya cacheados, {} fallaron ({}).",
            failed.len(),
            failed.join(", ")
        ))
    }
}

fn content_type_for_path(path: &str) -> &'static str {
    let low = path.to_lowercase();
    if low.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if low.ends_with(".js") || low.ends_with(".mjs") {
        "application/javascript; charset=utf-8"
    } else if low.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if low.ends_with(".wasm") {
        "application/wasm"
    } else if low.ends_with(".json") {
        "application/json; charset=utf-8"
    } else if low.ends_with(".png") {
        "image/png"
    } else if low.ends_with(".jpg") || low.ends_with(".jpeg") {
        "image/jpeg"
    } else if low.ends_with(".webp") {
        "image/webp"
    } else if low.ends_with(".svg") {
        "image/svg+xml"
    } else if low.ends_with(".zip") {
        "application/zip"
    } else {
        "application/octet-stream"
    }
}

async fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    extra_headers: &[(&str, &str)],
    body: &[u8],
    head_only: bool,
    keep_alive: bool,
) -> std::io::Result<()> {
    let conn_hdr = if keep_alive { "keep-alive" } else { "close" };
    let mut head = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Connection: {conn_hdr}\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    if !head_only && !body.is_empty() {
        stream.write_all(body).await?;
    }
    stream.flush().await
}

fn js_safe_string(raw: &str) -> String {
    serde_json::to_string(raw)
        .unwrap_or_else(|_| "\"\"".to_string())
        .replace("</", "<\\/")
}

fn html_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn render_player_html(
    rom_id: &str,
    console: &str,
    title: &str,
    core: &str,
    file_name: &str,
    bios_name: Option<&str>,
) -> String {
    render_player_html_with_options(
        rom_id,
        console,
        title,
        core,
        file_name,
        bios_name,
        &EmulationConfig::default(),
        "es",
    )
}

pub fn render_player_html_with_options(
    rom_id: &str,
    console: &str,
    title: &str,
    core: &str,
    file_name: &str,
    bios_name: Option<&str>,
    emulation: &EmulationConfig,
    ui_language: &str,
) -> String {
    let html_title = html_escape(title);
    let js_title = js_safe_string(title);
    let js_file = js_safe_string(file_name);
    let js_core = js_safe_string(core);
    let ejs_lang = if ui_language.starts_with("en") { "en-US" } else { "es-ES" };
    let enc_id = urlencoding::encode(rom_id);
    let enc_file = urlencoding::encode(file_name);
    let opts_json = serde_json::to_string(&presets::build_wasm_options_json(console, core, emulation))
        .unwrap_or_else(|_| "{}".to_string())
        .replace("</", "<\\/");
    let display_mode = presets::effective_display_mode(console, emulation);
    let video_filter = presets::effective_video_filter(console, emulation);
    let volume_f = format!("{:.2}", f64::from(presets::effective_volume(emulation)) / 100.0);
    let js_display_mode = js_safe_string(&display_mode);
    let js_video_filter = js_safe_string(&video_filter);

    let bios_block = if let Some(bname) = bios_name {
        if console == "ps1" {
            let ext_files = r#"window.EJS_externalFiles = {
      '/home/web_user/retroarch/system/scph5500.bin': '/bios/ps1/scph5500.bin',
      '/home/web_user/retroarch/system/scph5501.bin': '/bios/ps1/scph5501.bin',
      '/home/web_user/retroarch/system/scph5502.bin': '/bios/ps1/scph5502.bin'
    };"#;
            format!("window.EJS_biosUrl = '/bios/ps1/ps1_bios.zip';\n    {ext_files}")
        } else if console == "ds" {
            "window.EJS_biosUrl = '/bios/ds/nds_bios.zip';".to_string()
        } else {
            let enc_b = urlencoding::encode(bname);
            format!("window.EJS_biosUrl = '/bios/{console}/{enc_b}';")
        }
    } else {
        String::new()
    };

    format!(
        r#"<!doctype html>
<html lang="es">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no" />
  <title>{html_title} — ROMVault Player</title>
  <link rel="preload" href="/ejs/emulator.min.js" as="script" />
  <link rel="preload" href="/ejs/emulator.min.css" as="style" />
  <style>
    html, body {{
      margin: 0; padding: 0; width: 100vw; height: 100vh;
      overflow: hidden; background: #000000; color: #f8fafc;
      font-family: Inter, system-ui, sans-serif;
      touch-action: none;
    }}
    #game, .ejs_parent, .ejs_game, .ejs_canvas_parent {{
      width: 100vw !important;
      height: 100vh !important;
      max-width: none !important;
      max-height: none !important;
      margin: 0 !important;
      padding: 0 !important;
      background: #000000 !important;
    }}
    .ejs_canvas_parent {{
      display: flex !important;
      align-items: center !important;
      justify-content: center !important;
    }}
    #game canvas.ejs_canvas {{
      width: 100% !important;
      height: 100% !important;
      display: block !important;
      object-fit: contain;
    }}
    body.rv-mode-fill #game canvas.ejs_canvas {{
      object-fit: fill !important;
    }}
    body.rv-filter-sharp #game canvas.ejs_canvas {{
      image-rendering: pixelated !important;
      image-rendering: crisp-edges !important;
    }}
    body.rv-filter-crt::after {{
      content: "";
      position: fixed;
      inset: 0;
      pointer-events: none;
      z-index: 9998;
      background:
        repeating-linear-gradient(
          to bottom,
          rgba(0, 0, 0, 0) 0px,
          rgba(0, 0, 0, 0) 2px,
          rgba(0, 0, 0, 0.22) 3px
        ),
        radial-gradient(circle at center, rgba(0,0,0,0) 68%, rgba(0,0,0,0.38) 100%);
    }}
  </style>
</head>
<body>
  <div id="game"></div>
  <script>
    const ROM_ID = {js_rom_id};
    let rvDisplayMode = {js_display_mode};
    let rvVideoFilter = {js_video_filter};
    const applyDisplayStyle = () => {{
      document.body.classList.toggle('rv-mode-fill', rvDisplayMode === 'fill');
      document.body.classList.toggle('rv-filter-sharp', rvVideoFilter === 'sharp');
      document.body.classList.toggle('rv-filter-crt', rvVideoFilter === 'crt');
      const canvas = document.querySelector('#game canvas');
      if (canvas) {{
        const vw = window.innerWidth || 1280;
        const vh = window.innerHeight || 720;
        if (rvDisplayMode === 'fill') {{
          canvas.style.setProperty('width', '100vw', 'important');
          canvas.style.setProperty('height', '100vh', 'important');
          canvas.style.setProperty('object-fit', 'fill', 'important');
        }} else if (rvDisplayMode === 'integer' && canvas.width > 0 && canvas.height > 0) {{
          const scale = Math.floor(Math.min(vw / canvas.width, vh / canvas.height));
          if (scale >= 1) {{
            canvas.style.setProperty('width', (canvas.width * scale) + 'px', 'important');
            canvas.style.setProperty('height', (canvas.height * scale) + 'px', 'important');
            canvas.style.setProperty('object-fit', 'contain', 'important');
          }} else {{
            canvas.style.setProperty('width', '100vw', 'important');
            canvas.style.setProperty('height', '100vh', 'important');
            canvas.style.setProperty('object-fit', 'contain', 'important');
          }}
        }} else {{
          canvas.style.setProperty('width', '100vw', 'important');
          canvas.style.setProperty('height', '100vh', 'important');
          canvas.style.setProperty('object-fit', 'contain', 'important');
        }}
      }}
    }};
    applyDisplayStyle();
    window.addEventListener('resize', applyDisplayStyle);
    const reportTelemetry = (kind, message) => {{
      const payload = {{ rom_id: ROM_ID, core: {js_core}, kind, message: String(message || '') }};
      try {{
        fetch('/telemetry', {{
          method: 'POST',
          headers: {{ 'Content-Type': 'application/json' }},
          body: JSON.stringify(payload)
        }}).catch(() => {{}});
      }} catch (_) {{}}
      try {{
        window.parent && window.parent.postMessage({{ type: 'romvault:telemetry', ...payload }}, '*');
      }} catch (_) {{}}
    }};

    window.addEventListener('error', (ev) => {{
      const msg = String(ev.message || 'Error JS en el motor WASM');
      if (/permission was denied|notallowederror|screen-wake-lock|feature-policy|wakelock/i.test(msg)) {{
        reportTelemetry('warn', msg);
        return;
      }}
      reportTelemetry('error', msg);
    }});
    window.addEventListener('unhandledrejection', (ev) => {{
      const msg = String(ev.reason ? (ev.reason.message || ev.reason) : 'Promesa rechazada en el motor');
      if (/permission was denied|notallowederror|screen-wake-lock|feature-policy|audiocontext|user gesture|wakelock/i.test(msg)) {{
        reportTelemetry('warn', msg);
        return;
      }}
      reportTelemetry('error', msg);
    }});

    // Shim seguro de WakeLock para evitar NotAllowedError en WebKitGTK
    try {{
      const noopLock = {{
        released: false,
        type: 'screen',
        release: () => Promise.resolve(),
        addEventListener: () => {{}},
        removeEventListener: () => {{}}
      }};
      if (navigator.wakeLock && typeof navigator.wakeLock.request === 'function') {{
        const origReq = navigator.wakeLock.request.bind(navigator.wakeLock);
        navigator.wakeLock.request = (...args) => origReq(...args).catch(() => noopLock);
      }} else {{
        Object.defineProperty(navigator, 'wakeLock', {{
          configurable: true,
          value: {{ request: () => Promise.resolve(noopLock) }}
        }});
      }}
    }} catch (_) {{}}

    window.EJS_player = '#game';
    window.EJS_core = {js_core};
    window.EJS_gameName = {js_title};
    window.EJS_gameUrl = '/rom/{enc_id}/{enc_file}';
    window.EJS_pathtodata = '/ejs/';
    window.EJS_language = '{ejs_lang}';
    window.EJS_startOnLoaded = true;
    window.EJS_threads = false;
    window.EJS_disableDatabases = true;
    window.EJS_disableLocalStorage = true;
    window.EJS_volume = {volume_f};
    window.EJS_color = '#00d4ff';
    window.EJS_backgroundColor = '#000000';
    window.EJS_defaultOptions = {opts_json};
    window.EJS_Buttons = {{
      playPause: true, restart: true, mute: true, settings: true,
      fullscreen: true, saveState: true, loadState: true, screenshot: true,
      cacheManager: false, saveSavFiles: true, loadSavFiles: true,
      quickSave: true, quickLoad: true, cheat: true
    }};
    {bios_block}

    const persistSram = async () => {{
      try {{
        const emu = window.EJS_emulator;
        if (!emu || !emu.gameManager || !emu.gameManager.getSaveFile) return;
        const data = emu.gameManager.getSaveFile();
        if (!data || data.length === 0) return;
        await fetch('/sram/{enc_id}', {{ method: 'POST', body: data }});
        reportTelemetry('sram_saved', data.length + ' bytes');
      }} catch (err) {{
        console.warn('Error guardando SRAM:', err);
      }}
    }};

    const restoreSram = async () => {{
      try {{
        const r = await fetch('/sram/{enc_id}');
        if (!r.ok) return;
        const buf = new Uint8Array(await r.arrayBuffer());
        if (buf.length === 0) return;
        const emu = window.EJS_emulator;
        if (emu && emu.gameManager && emu.gameManager.getSaveFilePath && emu.gameManager.FS) {{
          const savePath = emu.gameManager.getSaveFilePath();
          if (savePath) {{
            emu.gameManager.FS.writeFile(savePath, buf);
            if (emu.gameManager.loadSaveFiles) emu.gameManager.loadSaveFiles();
            reportTelemetry('sram_loaded', buf.length + ' bytes');
          }}
        }}
      }} catch (err) {{
        console.warn('Error restaurando SRAM:', err);
      }}
    }};

    let sramInterval = null;
    window.EJS_ready = () => {{
      reportTelemetry('ready', 'Motor listo: ' + {js_core});
      window.parent && window.parent.postMessage({{ type: 'romvault:player-status', status: 'Iniciando núcleo ' + {js_core} + '…' }}, '*');
    }};
    window.EJS_onGameStart = () => {{
      reportTelemetry('started', 'Juego arrancado: ' + {js_file});
      window.parent && window.parent.postMessage({{ type: 'romvault:game-started', core: {js_core} }}, '*');
      applyDisplayStyle();
      setTimeout(applyDisplayStyle, 250);
      setTimeout(applyDisplayStyle, 1000);
      try {{
        const emu = window.EJS_emulator;
        if (emu && typeof emu.handleResize === 'function') emu.handleResize();
      }} catch (_) {{}}
      const unlockAudio = () => {{
        try {{
          const ctx = window.EJS_emulator?.gameManager?.Module?.AL?.currentCtx?.audioCtx;
          if (ctx && ctx.state !== 'running' && ctx.resume) ctx.resume().catch(() => {{}});
        }} catch (_) {{}}
      }};
      unlockAudio();
      window.addEventListener('pointerdown', unlockAudio, {{ passive: true }});
      window.addEventListener('keydown', unlockAudio, {{ passive: true }});
      setTimeout(restoreSram, 1500);
      if (sramInterval) clearInterval(sramInterval);
      sramInterval = setInterval(persistSram, 30000);
    }};
    window.addEventListener('beforeunload', () => {{ persistSram(); }});

    // Puente de save states, SRAM y controles de pantalla/volumen con el HUD de ROMVault
    window.addEventListener('message', async (ev) => {{
      const msg = ev.data || {{}};
      try {{
        if (msg.type === 'romvault:display-config') {{
          if (msg.displayMode) rvDisplayMode = String(msg.displayMode);
          if (msg.videoFilter) rvVideoFilter = String(msg.videoFilter);
          applyDisplayStyle();
          if (typeof msg.volume === 'number' && window.EJS_emulator) {{
            const v = Math.max(0, Math.min(1, msg.volume / 100));
            if (typeof window.EJS_emulator.setVolume === 'function') {{
              window.EJS_emulator.setVolume(v);
            }}
          }}
          return;
        }}
        const emu = window.EJS_emulator;
        if (!emu || !emu.gameManager) return;
        if (msg.type === 'romvault:save-state') {{
          const state = emu.gameManager.getState();
          await fetch('/state/{enc_id}', {{ method: 'POST', body: state }});
          ev.source && ev.source.postMessage({{ type: 'romvault:state-saved', ok: true }}, '*');
        }} else if (msg.type === 'romvault:load-state') {{
          const r = await fetch('/state/{enc_id}');
          if (r.ok) {{
            const buf = new Uint8Array(await r.arrayBuffer());
            emu.gameManager.loadState(buf);
            ev.source && ev.source.postMessage({{ type: 'romvault:state-loaded', ok: true }}, '*');
          }}
        }} else if (msg.type === 'romvault:save-sram') {{
          await persistSram();
          ev.source && ev.source.postMessage({{ type: 'romvault:sram-saved', ok: true }}, '*');
        }}
      }} catch (err) {{
        reportTelemetry('error', 'Error save state/sram: ' + err);
      }}
    }});

    reportTelemetry('boot', 'Cargando reproductor para ' + {js_file});
  </script>
  <script src="/ejs/loader.js"></script>
</body>
</html>"#,
        js_rom_id = js_safe_string(rom_id),
    )
}

async fn handle_connection(mut stream: TcpStream, state: PlayerServerState) -> std::io::Result<()> {
    let mut read_buf = Vec::with_capacity(8192);
    let mut tmp = [0u8; 4096];

    loop {
        // Leer cabeceras HTTP/1.1 (con timeout inactivo en conexiones Keep-Alive reutilizadas)
        let header_end = loop {
            if let Some(pos) = read_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
            if read_buf.len() > 64 * 1024 {
                return Ok(());
            }
            let read_res = tokio::time::timeout(Duration::from_secs(15), stream.read(&mut tmp)).await;
            let n = match read_res {
                Ok(Ok(0)) | Err(_) => return Ok(()),
                Ok(Ok(n)) => n,
                Ok(Err(e)) => return Err(e),
            };
            read_buf.extend_from_slice(&tmp[..n]);
        };

        let head_str = String::from_utf8_lossy(&read_buf[..header_end]).to_string();
        let mut lines = head_str.lines();
        let request_line = lines.next().unwrap_or("");
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or("GET");
        let head_only = method == "HEAD";
        let raw_path = parts.next().unwrap_or("/");
        let path = raw_path.split('?').next().unwrap_or("/");

        let mut content_length: usize = 0;
        let mut range_header: Option<String> = None;
        let mut explicit_keep_alive = false;
        let mut explicit_close = false;
        let mut has_user_agent = false;
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                let kl = k.trim().to_lowercase();
                if kl == "content-length" {
                    content_length = v.trim().parse().unwrap_or(0);
                } else if kl == "range" {
                    range_header = Some(v.trim().to_string());
                } else if kl == "connection" {
                    let vl = v.trim().to_lowercase();
                    if vl.contains("keep-alive") {
                        explicit_keep_alive = true;
                    }
                    if vl.contains("close") {
                        explicit_close = true;
                    }
                } else if kl == "user-agent" {
                    has_user_agent = true;
                }
            }
        }
        // Reutilizar socket TCP para navegadores/WebKitGTK (evita 60 handshakes/s en /native/input y /media/)
        let keep_alive = !explicit_close && (explicit_keep_alive || has_user_agent);

        // Separar el cuerpo ya leído del resto (posible pipeline)
        let mut body_prefix = read_buf.split_off(header_end);
        read_buf.clear();

        if method == "OPTIONS" {
            write_response(
                &mut stream,
                "204 No Content",
                "text/plain",
                &[("Access-Control-Allow-Methods", "GET, HEAD, POST, OPTIONS")],
                &[],
                true,
                keep_alive,
            )
            .await?;
            if !keep_alive {
                return Ok(());
            }
            continue;
        }

        if path == "/health" {
            write_response(
                &mut stream,
                "200 OK",
                "application/json",
                &[],
                b"{\"ok\":true}",
                head_only,
                keep_alive,
            )
            .await?;
            if !keep_alive {
                return Ok(());
            }
            continue;
        }

        // Stream binario de frames RGBA del motor Libretro GL embebido (1 sola escritura contigua por frame)
        if path == "/native/stream" {
            let head = "HTTP/1.1 200 OK\r\n\
                 Content-Type: application/octet-stream\r\n\
                 Cache-Control: no-store\r\n\
                 Access-Control-Allow-Origin: *\r\n\
                 Connection: close\r\n\r\n";
            stream.write_all(head.as_bytes()).await?;
            stream.flush().await?;
            if head_only {
                return Ok(());
            }

            let hub = native_host::native_frame_hub();
            let mut rx = hub.subscribe();
            let mut last_seq = 0u64;

            loop {
                let pkt = rx.borrow_and_update().clone();
                if pkt.seq != 0 && pkt.seq != last_seq && pkt.width > 0 && pkt.height > 0 && pkt.wire.len() > 16 {
                    last_seq = pkt.seq;
                    if stream.write_all(&pkt.wire).await.is_err() {
                        break;
                    }
                    if stream.flush().await.is_err() {
                        break;
                    }
                }
                if rx.changed().await.is_err() {
                    break;
                }
            }
            return Ok(());
        }

        // Canal ultrarrápido de entrada (teclado / ratón táctil 3DS / mando) con Keep-Alive persistente
        if path == "/native/input" && method == "POST" {
            let cap = content_length.min(512);
            while body_prefix.len() < cap {
                let n = stream.read(&mut tmp).await?;
                if n == 0 {
                    break;
                }
                body_prefix.extend_from_slice(&tmp[..n]);
            }
            if body_prefix.len() > cap {
                read_buf.extend_from_slice(&body_prefix[cap..]);
                body_prefix.truncate(cap);
            }
            let line = String::from_utf8_lossy(&body_prefix);
            let trimmed = line.trim();
            if trimmed.starts_with("IN ") || trimmed.starts_with("VOLUME ") {
                let _ = native_host::send_native_command(trimmed);
            }
            write_response(&mut stream, "200 OK", "text/plain", &[], b"ok", false, keep_alive).await?;
            if !keep_alive {
                return Ok(());
            }
            continue;
        }

        // Telemetría del reproductor embebido para diagnóstico real
        if path == "/telemetry" && method == "POST" {
            let cap = content_length.min(16 * 1024);
            while body_prefix.len() < cap {
                let n = stream.read(&mut tmp).await?;
                if n == 0 {
                    break;
                }
                body_prefix.extend_from_slice(&tmp[..n]);
            }
            if body_prefix.len() > cap {
                read_buf.extend_from_slice(&body_prefix[cap..]);
                body_prefix.truncate(cap);
            }
            let text = String::from_utf8_lossy(&body_prefix);
            if text.contains("\"error\"") {
                tracing::error!("[PlayerTelemetry] {text}");
            } else {
                tracing::info!("[PlayerTelemetry] {text}");
            }
            write_response(&mut stream, "200 OK", "application/json", &[], b"{\"ok\":true}", false, keep_alive).await?;
            if !keep_alive {
                return Ok(());
            }
            continue;
        }

        // Portadas y capturas cacheadas localmente (/media/{console}/{file}) con caché HTTP 24h
        if let Some(rel) = path.strip_prefix("/media/") {
            if rel.contains("..") || rel.starts_with('/') {
                write_response(&mut stream, "403 Forbidden", "text/plain", &[], b"Prohibido", head_only, keep_alive).await?;
                if !keep_alive { return Ok(()); }
                continue;
            }
            let decoded = urlencoding::decode(rel)
                .map(|c| c.into_owned())
                .unwrap_or_else(|_| rel.to_string());
            if decoded.contains("..") {
                write_response(&mut stream, "403 Forbidden", "text/plain", &[], b"Prohibido", head_only, keep_alive).await?;
                if !keep_alive { return Ok(()); }
                continue;
            }
            let file_path = state.media_dir.join(&decoded);
            if !tokio::fs::try_exists(&file_path).await.unwrap_or(false) {
                write_response(&mut stream, "404 Not Found", "text/plain", &[], b"Imagen no encontrada", head_only, keep_alive).await?;
                if !keep_alive { return Ok(()); }
                continue;
            }
            serve_file_with_range_and_cc(
                &mut stream,
                &file_path,
                content_type_for_path(&decoded),
                None,
                range_header.as_deref(),
                head_only,
                Some("public, max-age=86400"),
                keep_alive,
            )
            .await?;
            if !keep_alive { return Ok(()); }
            continue;
        }

        // 1. Página del reproductor integrado (sin COOP/COEP para compatibilidad total con WebKitGTK)
        if let Some(enc_id) = path.strip_prefix("/player/") {
            let rom_id = urlencoding::decode(enc_id.split('/').next().unwrap_or(enc_id))
                .unwrap_or_default()
                .to_string();
            let db_c = state.db.clone();
            let rid_c = rom_id.clone();
            let rom_opt = tokio::task::spawn_blocking(move || {
                db_c.with_read_conn(|c| get_rom_by_id(c, &rid_c)).ok().flatten()
            })
            .await
            .ok()
            .flatten();
            let Some(rom) = rom_opt else {
                write_response(&mut stream, "404 Not Found", "text/plain", &[], b"ROM no encontrada", head_only, keep_alive).await?;
                if !keep_alive { return Ok(()); }
                continue;
            };
            let bios_dir_c = state.bios_dir.clone();
            let console_c = rom.console.clone();
            let file_name_c = rom.file_name.clone();
            let local_path_c = rom.local_path.clone();
            let (has_bios, bios_name, effective_file_name) = tokio::task::spawn_blocking(move || {
                let hb = if console_c == "ds" {
                    has_full_nds_bios(&bios_dir_c)
                } else {
                    find_bios_for_console(&bios_dir_c, &console_c).is_some()
                };
                let bn = find_bios_for_console(&bios_dir_c, &console_c).map(|(_, n)| n);
                let mut fname = file_name_c;
                if let Some(ref lp) = local_path_c {
                    if let Ok(mut f) = std::fs::File::open(lp) {
                        use std::io::Read;
                        let mut magic = [0u8; 6];
                        if let Ok(n) = f.read(&mut magic) {
                            let low = fname.to_lowercase();
                            if n >= 4 && magic[..4] == [b'P', b'K', 0x03, 0x04] && !low.ends_with(".zip") {
                                fname.push_str(".zip");
                            } else if n >= 6 && magic[..6] == [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C] && !low.ends_with(".7z") {
                                fname.push_str(".7z");
                            }
                        }
                    }
                }
                (hb, bn, fname)
            })
            .await
            .unwrap_or((false, None, rom.file_name.clone()));

            let Some((core, _)) = ejs_core_for_console_and_file(&rom.console, &rom.file_name, has_bios) else {
                write_response(&mut stream, "400 Bad Request", "text/plain", &[], b"Consola no soportada en WASM", head_only, keep_alive).await?;
                if !keep_alive { return Ok(()); }
                continue;
            };
            let (emulation_cfg, ui_lang) = state
                .config
                .read()
                .map(|c| (c.emulation.clone(), c.general.language.clone()))
                .unwrap_or_else(|_| (EmulationConfig::default(), "es".to_string()));
            let html = render_player_html_with_options(
                &rom.id,
                &rom.console,
                &rom.clean_title,
                core,
                &effective_file_name,
                bios_name.as_deref(),
                &emulation_cfg,
                &ui_lang,
            );
            write_response(
                &mut stream,
                "200 OK",
                "text/html; charset=utf-8",
                &[("Cache-Control", "no-store")],
                html.as_bytes(),
                head_only,
                keep_alive,
            )
            .await?;
            if !keep_alive { return Ok(()); }
            continue;
        }

        // 2. Streaming local de la ROM con soporte real de HEAD y HTTP Range (/rom/{id} o /rom/{id}/{file})
        if let Some(rest) = path.strip_prefix("/rom/") {
            let enc_id = rest.split('/').next().unwrap_or(rest);
            let rom_id = urlencoding::decode(enc_id).unwrap_or_default().to_string();
            let db_c = state.db.clone();
            let rom_opt = tokio::task::spawn_blocking(move || {
                db_c.with_read_conn(|c| get_rom_by_id(c, &rom_id)).ok().flatten()
            })
            .await
            .ok()
            .flatten();
            let Some(rom) = rom_opt else {
                write_response(&mut stream, "404 Not Found", "text/plain", &[], b"ROM no encontrada", head_only, keep_alive).await?;
                if !keep_alive { return Ok(()); }
                continue;
            };
            let Some(lp) = rom.local_path else {
                write_response(&mut stream, "404 Not Found", "text/plain", &[], b"ROM no descargada", head_only, keep_alive).await?;
                if !keep_alive { return Ok(()); }
                continue;
            };
            let file_path = Path::new(&lp);
            if !tokio::fs::try_exists(file_path).await.unwrap_or(false) {
                write_response(&mut stream, "404 Not Found", "text/plain", &[], b"Archivo local no existe", head_only, keep_alive).await?;
                if !keep_alive { return Ok(()); }
                continue;
            }
            serve_file_with_range_and_cc(
                &mut stream,
                file_path,
                content_type_for_path(&rom.file_name),
                Some(&rom.file_name),
                range_header.as_deref(),
                head_only,
                None,
                keep_alive,
            )
            .await?;
            if !keep_alive { return Ok(()); }
            continue;
        }

        // 3. BIOS local / packs ZIP en memoria (/bios/{console} o /bios/{console}/{bios_name})
        if let Some(rest) = path.strip_prefix("/bios/") {
            let mut segs = rest.split('/');
            let seg = segs.next().unwrap_or(rest);
            let req_file = segs.next().unwrap_or("");
            let console = match seg {
                "psx" | "ps1" => "ps1",
                "nds" | "ds" => "ds",
                other => other,
            };

            if console == "ps1" {
                if req_file == "ps1_bios.zip" {
                    let bd = state.bios_dir.clone();
                    if let Ok(Some(zip_bytes)) = tokio::task::spawn_blocking(move || bios::build_ps1_bios_zip(&bd)).await {
                        write_response(&mut stream, "200 OK", "application/zip", &[("Cache-Control", "no-store")], &zip_bytes, head_only, keep_alive).await?;
                        if !keep_alive { return Ok(()); }
                        continue;
                    }
                    write_response(&mut stream, "404 Not Found", "text/plain", &[], b"Sin BIOS PS1", head_only, keep_alive).await?;
                    if !keep_alive { return Ok(()); }
                    continue;
                }
                if !req_file.is_empty() {
                    let bd = state.bios_dir.clone();
                    let rf = req_file.to_string();
                    if let Ok(Some(data)) = tokio::task::spawn_blocking(move || bios::resolve_ps1_bios_file(&bd, &rf)).await {
                        write_response(&mut stream, "200 OK", "application/octet-stream", &[("Cache-Control", "no-store")], &data, head_only, keep_alive).await?;
                        if !keep_alive { return Ok(()); }
                        continue;
                    }
                }
            }

            if console == "ds" && req_file == "nds_bios.zip" {
                let bd = state.bios_dir.clone();
                if let Ok(Some(zip_bytes)) = tokio::task::spawn_blocking(move || bios::build_nds_bios_zip(&bd)).await {
                    write_response(&mut stream, "200 OK", "application/zip", &[("Cache-Control", "no-store")], &zip_bytes, head_only, keep_alive).await?;
                    if !keep_alive { return Ok(()); }
                    continue;
                }
                write_response(&mut stream, "404 Not Found", "text/plain", &[], b"Sin BIOS NDS completa", head_only, keep_alive).await?;
                if !keep_alive { return Ok(()); }
                continue;
            }

            if let Some((bp, bname)) = find_bios_for_console(&state.bios_dir, console) {
                serve_file_with_range_and_cc(
                    &mut stream,
                    &bp,
                    "application/octet-stream",
                    Some(&bname),
                    range_header.as_deref(),
                    head_only,
                    None,
                    keep_alive,
                )
                .await?;
                if !keep_alive { return Ok(()); }
                continue;
            }
            write_response(&mut stream, "404 Not Found", "text/plain", &[], b"Sin BIOS", head_only, keep_alive).await?;
            if !keep_alive { return Ok(()); }
            continue;
        }

        // 4. Save states persistentes (GET / HEAD / POST)
        if let Some(enc_id) = path.strip_prefix("/state/") {
            let rom_id = urlencoding::decode(enc_id).unwrap_or_default().to_string();
            let safe_id: String = rom_id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            let state_path = state.states_dir.join(format!("{safe_id}.state"));
            handle_binary_store(&mut stream, method, head_only, &state_path, &mut body_prefix, &mut read_buf, content_length, 64 * 1024 * 1024, keep_alive).await?;
            if !keep_alive { return Ok(()); }
            continue;
        }

        // 5. Partidas guardadas SRAM persistentes (/sram/{id})
        if let Some(enc_id) = path.strip_prefix("/sram/") {
            let rom_id = urlencoding::decode(enc_id).unwrap_or_default().to_string();
            let safe_id: String = rom_id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            let sram_path = state.saves_dir.join(format!("{safe_id}.srm"));
            handle_binary_store(&mut stream, method, head_only, &sram_path, &mut body_prefix, &mut read_buf, content_length, 16 * 1024 * 1024, keep_alive).await?;
            if !keep_alive { return Ok(()); }
            continue;
        }

        // 6. Proxy + caché offline de EmulatorJS (WASM cores, UI y loader.js)
        if let Some(rel) = path.strip_prefix("/ejs/") {
            if rel.contains("..") {
                write_response(&mut stream, "403 Forbidden", "text/plain", &[], b"Prohibido", head_only, keep_alive).await?;
                if !keep_alive { return Ok(()); }
                continue;
            }
            let cache_file = state.ejs_cache_dir.join(rel);
            let ctype = content_type_for_path(rel);
            if tokio::fs::try_exists(&cache_file).await.unwrap_or(false) {
                serve_file_with_range_and_cc(
                    &mut stream,
                    &cache_file,
                    ctype,
                    None,
                    range_header.as_deref(),
                    head_only,
                    Some("public, max-age=31536000"),
                    keep_alive,
                )
                .await?;
                if !keep_alive { return Ok(()); }
                continue;
            }
            let upstream = format!("{}{rel}", state.ejs_upstream_base);
            if let Ok(resp) = state
                .client
                .get(&upstream)
                .timeout(Duration::from_secs(120))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(bytes) = resp.bytes().await {
                        if let Some(parent) = cache_file.parent() {
                            let _ = tokio::fs::create_dir_all(parent).await;
                        }
                        let _ = tokio::fs::write(&cache_file, &bytes).await;
                        write_response(
                            &mut stream,
                            "200 OK",
                            ctype,
                            &[("Cache-Control", "public, max-age=31536000")],
                            &bytes,
                            head_only,
                            keep_alive,
                        )
                        .await?;
                        if !keep_alive { return Ok(()); }
                        continue;
                    }
                }
            }
            write_response(&mut stream, "404 Not Found", "text/plain", &[], b"Recurso EmulatorJS no encontrado", head_only, keep_alive).await?;
            if !keep_alive { return Ok(()); }
            continue;
        }

        write_response(&mut stream, "404 Not Found", "text/plain", &[], b"Ruta no encontrada", head_only, keep_alive).await?;
        if !keep_alive {
            return Ok(());
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_binary_store(
    stream: &mut TcpStream,
    method: &str,
    head_only: bool,
    target_path: &Path,
    body: &mut Vec<u8>,
    leftover: &mut Vec<u8>,
    content_length: usize,
    max_bytes: usize,
    keep_alive: bool,
) -> std::io::Result<()> {
    if method == "POST" {
        if content_length > max_bytes {
            return write_response(
                stream,
                "413 Payload Too Large",
                "text/plain",
                &[],
                b"Archivo demasiado grande",
                false,
                false,
            )
            .await;
        }
        let mut tmp = [0u8; 16384];
        while body.len() < content_length {
            let n = stream.read(&mut tmp).await?;
            if n == 0 {
                break;
            }
            body.extend_from_slice(&tmp[..n]);
            if body.len() > max_bytes {
                return write_response(
                    stream,
                    "413 Payload Too Large",
                    "text/plain",
                    &[],
                    b"Archivo demasiado grande",
                    false,
                    false,
                )
                .await;
            }
        }
        if content_length > 0 && body.len() > content_length {
            leftover.extend_from_slice(&body[content_length..]);
            body.truncate(content_length);
        }
        let _ = tokio::fs::write(target_path, body.as_slice()).await;
        write_response(stream, "200 OK", "application/json", &[], b"{\"saved\":true}", false, keep_alive).await
    } else if tokio::fs::try_exists(target_path).await.unwrap_or(false) {
        serve_file_with_range_and_cc(stream, target_path, "application/octet-stream", None, None, head_only, None, keep_alive).await
    } else {
        write_response(stream, "404 Not Found", "text/plain", &[], b"No encontrado", head_only, keep_alive).await
    }
}

#[allow(clippy::too_many_arguments)]
async fn serve_file_with_range_and_cc(
    stream: &mut TcpStream,
    file_path: &Path,
    ctype: &str,
    download_name: Option<&str>,
    range_header: Option<&str>,
    head_only: bool,
    cache_control: Option<&str>,
    keep_alive: bool,
) -> std::io::Result<()> {
    let mut file = tokio::fs::File::open(file_path).await?;
    let total = file.metadata().await?.len();

    let (start, end, is_partial) = if let Some(rh) = range_header.and_then(|s| s.strip_prefix("bytes=")) {
        let mut sp = rh.split('-');
        let s: u64 = sp.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let e: u64 = sp
            .next()
            .and_then(|v| if v.is_empty() { None } else { v.parse().ok() })
            .unwrap_or_else(|| total.saturating_sub(1))
            .min(total.saturating_sub(1));
        (s, e, true)
    } else {
        (0, total.saturating_sub(1), false)
    };

    let len = if total == 0 { 0 } else { end.saturating_sub(start) + 1 };
    let conn_hdr = if keep_alive { "keep-alive" } else { "close" };
    let mut head = format!(
        "HTTP/1.1 {}\r\n\
         Content-Type: {ctype}\r\n\
         Content-Length: {len}\r\n\
         Accept-Ranges: bytes\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Connection: {conn_hdr}\r\n",
        if is_partial { "206 Partial Content" } else { "200 OK" }
    );
    if let Some(cc) = cache_control {
        head.push_str(&format!("Cache-Control: {cc}\r\n"));
    }
    if is_partial {
        head.push_str(&format!("Content-Range: bytes {start}-{end}/{total}\r\n"));
    }
    if let Some(name) = download_name {
        let safe = name.replace('"', "_");
        head.push_str(&format!("Content-Disposition: inline; filename=\"{safe}\"\r\n"));
    }
    head.push_str("\r\n");

    stream.write_all(head.as_bytes()).await?;
    if head_only {
        return stream.flush().await;
    }

    file.seek(std::io::SeekFrom::Start(start)).await?;
    let mut remaining = len;
    // Buffer de 512 KB (reduce 8x los roundtrips al pool bloqueante de Tokio al servir ISOs/CHDs grandes)
    let buf_cap = (remaining as usize).clamp(4096, 512 * 1024);
    let mut buf = vec![0u8; buf_cap];
    while remaining > 0 {
        let to_read = (remaining as usize).min(buf.len());
        let n = file.read(&mut buf[..to_read]).await?;
        if n == 0 {
            break;
        }
        stream.write_all(&buf[..n]).await?;
        remaining -= n as u64;
    }
    stream.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::queries::upsert_local_rom;
    use crate::models::RomEntry;

    #[test]
    fn mapea_consolas_y_extensiones_a_cores_wasm_reales() {
        assert_eq!(ejs_core_for_console_and_file("snes", "smw.sfc", false).map(|x| x.0), Some("snes9x"));
        assert_eq!(ejs_core_for_console_and_file("n64", "sm64.z64", false).map(|x| x.0), Some("mupen64plus_next"));
        assert_eq!(ejs_core_for_console_and_file("gba", "metroid.gba", false).map(|x| x.0), Some("mgba"));
        assert_eq!(ejs_core_for_console_and_file("gb", "tetris.gb", false).map(|x| x.0), Some("gambatte"));
        assert_eq!(ejs_core_for_console_and_file("ds", "mario.nds", false).map(|x| x.0), Some("desmume"));
        assert_eq!(ejs_core_for_console_and_file("ds", "mario.nds", true).map(|x| x.0), Some("melonds"));
        assert_eq!(ejs_core_for_console_and_file("ps1", "bof4.chd", false).map(|x| x.0), Some("pcsx_rearmed"));
        assert_eq!(ejs_core_for_console_and_file("ps1", "tekken3.zip", false).map(|x| x.0), Some("pcsx_rearmed"));
        assert!(ejs_core_for_console_and_file("ps1", "pepsiman.7z", false).is_none());
        assert!(ejs_core_for_console_and_file("dreamcast", "sonic.chd", false).is_none());
        assert!(ejs_core_for_console_and_file("ps2", "gow.iso", false).is_none());
        assert!(ejs_core_for_console_and_file("3ds", "oot.3ds", false).is_none());

        // Todas las 10 consolas deben figurar como supported_in_app: true y usar motor nativo x86_64 JIT por defecto
        for (c, fname, expected_engine) in [
            ("snes", "smw.sfc", "native"),
            ("n64", "mk64.z64", "native"),
            ("gba", "aladdin.gba", "native"),
            ("gb", "catrap.gb", "native"),
            ("gbc", "1942.gbc", "native"),
            ("ds", "uno.nds", "native"),
            ("ps1", "bof4.chd", "native"),
            ("ps1", "pepsi.7z", "native"),
            ("dreamcast", "sonic.gdi", "native"),
            ("ps2", "cvs2.iso", "native"),
            ("3ds", "zelda.3ds", "native"),
        ] {
            let info = build_player_info_for_rom(12345, "r1", c, fname, true, false);
            assert!(info.supported_in_app, "Consola {c} ({fname}) debe estar integrada");
            assert_eq!(info.engine_type, expected_engine, "Engine incorrecto para {c} ({fname})");
        }
    }

    #[test]
    fn renderiza_html_con_extension_real_sin_indexeddb_y_con_settings() {
        let html = render_player_html("rom_123", "ps1", "Breath of Fire IV", "mednafen_psx_hw", "bof4.chd", Some("scph5501.bin"));
        assert!(html.contains("window.EJS_core = \"mednafen_psx_hw\""));
        assert!(html.contains("window.EJS_gameUrl = '/rom/rom_123/bof4.chd'"));
        assert!(html.contains("window.EJS_biosUrl = '/bios/ps1/ps1_bios.zip'"));
        assert!(html.contains("'/home/web_user/retroarch/system/scph5501.bin': '/bios/ps1/scph5501.bin'"));
        assert!(html.contains("window.EJS_disableDatabases = true"));
        assert!(html.contains("window.EJS_disableLocalStorage = true"));
        assert!(html.contains("window.EJS_threads = false"));
        assert!(html.contains("romvault:display-config"));
        assert!(html.contains("beetle_psx_hw_pgxp_mode"));
        assert!(html.contains("/sram/rom_123"));
        assert!(html.contains("/telemetry"));
        assert!(html.contains("navigator.wakeLock"));
    }

    #[test]
    fn escapa_apostrofes_y_caracteres_especiales_en_js() {
        let html = render_player_html(
            "rom_yi",
            "snes",
            "Yoshi's Island: </script>\"Link's\"",
            "snes9x",
            "Yoshi's Island (USA).sfc",
            None,
        );
        assert!(html.contains(r#"window.EJS_gameName = "Yoshi's Island: <\/script>\"Link's\"";"#));
        assert!(!html.contains("</script>\"Link"));
    }

    #[tokio::test]
    async fn servidor_respeta_head_range_media_sram_y_sin_coep() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("srv.db")).unwrap();
        let rom_path = dir.path().join("game.sfc");
        let payload = b"0123456789ABCDEF0123456789abcdef";
        std::fs::write(&rom_path, payload).unwrap();

        let media_dir = dir.path().join("media");
        std::fs::create_dir_all(media_dir.join("snes")).unwrap();
        std::fs::write(media_dir.join("snes/box.png"), b"\x89PNGfakepng").unwrap();

        let now = chrono::Utc::now().to_rfc3339();
        let entry = RomEntry {
            id: "rom_test1".into(),
            title: "Test".into(),
            clean_title: "Test".into(),
            console: "snes".into(),
            region: None,
            language: None,
            year: None,
            genre: None,
            developer: None,
            description: None,
            source: "local".into(),
            source_id: None,
            file_name: "game.sfc".into(),
            file_size: payload.len() as i64,
            download_url: None,
            torrent_path: None,
            torrent_file_index: None,
            local_path: Some(rom_path.to_string_lossy().to_string()),
            crc32: None,
            md5: None,
            sha1: None,
            dat_verified: false,
            dat_name: None,
            dat_official_name: None,
            boxart_url: None,
            boxart_local: None,
            screenshot_url: None,
            screenshot_local: None,
            is_favorite: false,
            play_count: 0,
            last_played_at: None,
            status: "downloaded".into(),
            created_at: now.clone(),
            updated_at: now,
            game_key: "test".into(),
            available_regions: vec![],
            sources_count: 1,
            disc_number: None,
            disc_total: None,
            disc_count: 1,
        };
        db.with_conn(|c| upsert_local_rom(c, &entry)).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let cfg_arc = Arc::new(RwLock::new(AppConfig::default()));
        let state = PlayerServerState {
            db,
            client: Client::new(),
            config: cfg_arc.clone(),
            ejs_cache_dir: dir.path().join("ejs"),
            ejs_upstream_base: "https://cdn.emulatorjs.org/stable/data/".into(),
            media_dir,
            states_dir: dir.path().join("states"),
            saves_dir: dir.path().join("saves"),
            bios_dir: dir.path().join("bios"),
        };
        std::fs::create_dir_all(&state.saves_dir).unwrap();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let st = state.clone();
                tokio::spawn(async move { let _ = handle_connection(stream, st).await; });
            }
        });

        // 1. HEAD /rom/rom_test1/game.sfc => 0 bytes de cuerpo y Content-Length exacto
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(b"HEAD /rom/rom_test1/game.sfc HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await.unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.unwrap();
        let txt = String::from_utf8_lossy(&raw);
        assert!(txt.starts_with("HTTP/1.1 200 OK"));
        assert!(txt.contains("Content-Length: 32"));
        let (_, body) = txt.split_once("\r\n\r\n").unwrap();
        assert_eq!(body.len(), 0, "HEAD nunca debe devolver cuerpo");

        // 2. GET con Range => 206 Partial Content con 16 bytes
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(b"GET /rom/rom_test1/game.sfc HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes=0-15\r\n\r\n").await.unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.unwrap();
        let txt = String::from_utf8_lossy(&raw);
        assert!(txt.starts_with("HTTP/1.1 206 Partial Content"));
        let (_, body) = txt.split_once("\r\n\r\n").unwrap();
        assert_eq!(body, "0123456789ABCDEF");

        // 3. GET /player/rom_test1 => SIN COEP y refleja cambios en caliente del perfil de emulación
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(b"GET /player/rom_test1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await.unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.unwrap();
        let txt = String::from_utf8_lossy(&raw);
        assert!(txt.starts_with("HTTP/1.1 200 OK"));
        assert!(!txt.contains("Cross-Origin-Embedder-Policy"));
        assert!(txt.contains(r#""snes9x_audio_interpolation":"gaussian""#));

        cfg_arc.write().unwrap().emulation.preset = "performance".into();
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(b"GET /player/rom_test1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await.unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.unwrap();
        let txt = String::from_utf8_lossy(&raw);
        assert!(txt.contains(r#""snes9x_audio_interpolation":"simple""#));

        // 4. GET /media/snes/box.png => 200 OK y path traversal bloqueado
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(b"GET /media/snes/box.png HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await.unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.unwrap();
        assert!(raw.starts_with(b"HTTP/1.1 200 OK"));

        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(b"GET /media/../secret.txt HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await.unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.unwrap();
        assert!(raw.starts_with(b"HTTP/1.1 403 Forbidden"));

        // 5. POST y GET /sram/rom_test1
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(b"POST /sram/rom_test1 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 4\r\n\r\nSAVE").await.unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.unwrap();
        assert!(raw.starts_with(b"HTTP/1.1 200 OK"));

        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(b"GET /sram/rom_test1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await.unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.unwrap();
        assert!(raw.ends_with(b"SAVE"));

        // 6. GET /bios/ps1/ps1_bios.zip => pack ZIP válido desde openbios.bin
        let bios_dir = dir.path().join("bios");
        std::fs::create_dir_all(&bios_dir).unwrap();
        std::fs::write(bios_dir.join("openbios.bin"), vec![0x5Au8; 128]).unwrap();
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(b"GET /bios/ps1/ps1_bios.zip HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await.unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.unwrap();
        assert!(raw.starts_with(b"HTTP/1.1 200 OK"));
        let header_end = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let zip_body = &raw[header_end..];
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_body)).unwrap();
        let names: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().to_string())
            .collect();
        assert!(names.contains(&"scph5501.bin".to_string()));
        assert!(names.contains(&"openbios.bin".to_string()));
        // openbios.bin no debe devolverse como BIOS retail PS1 para PCSX-ReARMed/Beetle
        assert!(find_bios_for_console(&bios_dir, "ps1").is_none());
        // Una BIOS retail distinta de openbios sí se detecta
        std::fs::write(bios_dir.join("scph5501.bin"), vec![0x99u8; 128]).unwrap();
        assert_eq!(
            find_bios_for_console(&bios_dir, "ps1").map(|(_, n)| n),
            Some("scph5501.bin".to_string())
        );

        // 7. Reutilización de conexión HTTP/1.1 Keep-Alive en el mismo socket (ej. /native/input + /health)
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(
            b"POST /native/input HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: keep-alive\r\nContent-Length: 4\r\n\r\nIN 0",
        )
        .await
        .unwrap();
        let mut buf1 = [0u8; 512];
        let n1 = s.read(&mut buf1).await.unwrap();
        let r1 = String::from_utf8_lossy(&buf1[..n1]);
        assert!(r1.starts_with("HTTP/1.1 200 OK"));
        assert!(r1.contains("Connection: keep-alive"));
        // Segunda petición sobre el MISMO socket TCP
        s.write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut rest = Vec::new();
        s.read_to_end(&mut rest).await.unwrap();
        let r2 = String::from_utf8_lossy(&rest);
        assert!(r2.starts_with("HTTP/1.1 200 OK"));
        assert!(r2.contains("{\"ok\":true}"));
    }
}
