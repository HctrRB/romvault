// Evita ventana de consola adicional en builds release en Windows (no afecta a Linux).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Modo motor nativo embebido (auto-invocado por ROMVault para Dreamcast, PS2, 3DS y núcleos Libretro GL)
    let cli_args: Vec<String> = std::env::args().collect();
    if let Some(native_args) = romvault_lib::player::native_host::parse_internal_player_args(&cli_args) {
        if let Err(e) = romvault_lib::player::native_host::run_native_player_cli(native_args) {
            eprintln!("RV_NATIVE:{{\"event\":\"error\",\"message\":{}}}", serde_json::to_string(&e.to_string()).unwrap_or_else(|_| "\"error\"".into()));
            std::process::exit(1);
        }
        return;
    }

    // Asegura el plugin userspace `autoaudiosink` (sin requerir sudo) para audio WebKitGTK + PipeWire
    if let Some(home) = dirs::home_dir() {
        let gst_dir = home.join(".local/share/romvault/gst-plugins");
        if gst_dir.is_dir() {
            let new_val = match std::env::var("GST_PLUGIN_PATH") {
                Ok(prev) if !prev.trim().is_empty() => format!("{}:{prev}", gst_dir.display()),
                _ => gst_dir.display().to_string(),
            };
            std::env::set_var("GST_PLUGIN_PATH", new_val);
        }
    }
    romvault_lib::run();
}
