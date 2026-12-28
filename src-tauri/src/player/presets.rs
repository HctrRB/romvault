//! Perfiles generales de emulación (inspirados en Batocera + RetroDECK + Libretro Docs + Emulation General Wiki)
//! y resolución de opciones reales verificadas contra los binarios `.so` y `.wasm.data` de las 10 consolas.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::config::{ConsoleEmulationOverride, EmulationConfig};
use crate::player::cores::has_dc_bios;
use crate::player::find_retail_ps1_bios;

/// Metadatos descriptivos de un perfil general de emulación para mostrar en Ajustes.
#[derive(Debug, Clone, Serialize)]
pub struct EmulationPresetMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub badge: &'static str,
    pub description: &'static str,
    pub highlights: &'static [&'static str],
}

/// Los 5 perfiles generales disponibles en ROMVault (incluyendo perfil dedicado Steam Deck).
pub const EMULATION_PRESETS: &[EmulationPresetMeta] = &[
    EmulationPresetMeta {
        id: "optimal_hd",
        name: "Óptimo HD 2x",
        badge: "Recomendado",
        description: "Mejor equilibrio entre nitidez, fidelidad y fluidez (referencia Batocera + RetroDECK + Libretro). Reescalado HD 2x en 3D, filtros fieles y consola en español.",
        highlights: &[
            "Dreamcast 1280×960 VGA (480p progresivo) + anisotrópico 8x",
            "3DS 2x HD (800×480) pantalla principal grande + caché de shaders",
            "PS2 2x HD (720p) + MTVU + Instant VU1 + antiblur",
            "N64 filtro 3-point auténtico · GBA/GBC color LCD · Audio sinc/gaussian",
        ],
    },
    EmulationPresetMeta {
        id: "steam_deck",
        name: "Steam Deck (800p)",
        badge: "Portátil · 16:10",
        description: "Perfil dedicado a la pantalla 1280×800 (16:10), APU AMD RDNA 2 y batería de Steam Deck: 60 FPS constantes, shaders en disco y táctil/trackpad para DS y 3DS.",
        highlights: &[
            "3DS 2x (800×480) encaje perfecto en 800p + pantalla principal grande + trackpad",
            "PS2 2x HD + MTVU + Instant VU1 + 16:9 widescreen + anisotrópico 4x",
            "Dreamcast 1280×960 VGA + anisotrópico 4x + per-triangle (60 FPS sin tirones)",
            "N64 3-point · DS 2x híbrido · GBA/GBC color LCD · eficiente en TDP 15W",
        ],
    },
    EmulationPresetMeta {
        id: "original",
        name: "Fiel al original (1x)",
        badge: "Auténtico",
        description: "Aspecto lo más cercano posible al hardware real: resolución nativa 1x sin reescalado, dithering original, colorimetría LCD fiel y sin hacks panorámicos.",
        highlights: &[
            "Resolución nativa 1x en todas las consolas (4:3 / pantalla original)",
            "Dithering y mezcla hi-res originales en PS1 y SNES",
            "Corrección de color LCD precisa en GBA, GB y GBC",
            "Audio de alta precisión (sinc / gaussian) sin frameskip",
        ],
    },
    EmulationPresetMeta {
        id: "performance",
        name: "Máximo rendimiento",
        badge: "Ligero · 60 FPS",
        description: "Prioriza fluidez constante en portátiles, mini-PCs o GPUs integradas modestas reduciendo resolución 3D y filtros pesados manteniendo buena calidad.",
        highlights: &[
            "Resolución 1x en 3D (Dreamcast 640×480, 3DS 1x, PS2 1x, N64 640×480)",
            "Renderizado multihilo, JIT activado y caché de shaders en disco",
            "MTVU + Instant VU1 + blending básico en PS2",
            "Filtros de audio y textura ligeros para mínima latencia",
        ],
    },
    EmulationPresetMeta {
        id: "ultra",
        name: "Alta definición 3x",
        badge: "GPU potente",
        description: "Máxima nitidez para ordenadores con GPU dedicada o integrada potente: reescalado 3x en 3D, filtrado anisotrópico 16x y mayor precisión visual.",
        highlights: &[
            "Dreamcast 1920×1440 (3x) VGA + anisotrópico 16x + per-pixel OIT",
            "3DS 3x (1200×720) + shaders precisos en caché",
            "PS2 3x (1080p) + anisotrópico 16x + antiblur",
            "N64 960×720 3-point · DS 768×576 (3x) · PS1 2x HD RGB32",
        ],
    },
];

pub fn all_emulation_presets() -> &'static [EmulationPresetMeta] {
    EMULATION_PRESETS
}

fn default_scale_for_preset(preset: &str) -> u8 {
    match preset {
        "original" | "performance" => 1,
        "ultra" => 3,
        _ => 2, // optimal_hd
    }
}

fn default_color_correction(preset: &str) -> bool {
    !matches!(preset, "performance")
}

fn default_audio_high(preset: &str) -> bool {
    !matches!(preset, "performance")
}

fn effective_scale(preset: &str, ov: Option<&ConsoleEmulationOverride>) -> u8 {
    ov.and_then(|o| o.resolution_scale)
        .unwrap_or_else(|| default_scale_for_preset(preset))
        .clamp(1, 3)
}

fn effective_language<'a>(ov: Option<&'a ConsoleEmulationOverride>) -> &'a str {
    ov.and_then(|o| o.language.as_deref())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Spanish")
}

fn effective_audio_high(preset: &str, ov: Option<&ConsoleEmulationOverride>) -> bool {
    match ov.and_then(|o| o.audio_quality.as_deref()) {
        Some("fast") => false,
        Some("high") => true,
        _ => default_audio_high(preset),
    }
}

fn effective_color_correction(preset: &str, ov: Option<&ConsoleEmulationOverride>) -> bool {
    ov.and_then(|o| o.color_correction)
        .unwrap_or_else(|| default_color_correction(preset))
}

fn effective_aspect<'a>(ov: Option<&'a ConsoleEmulationOverride>) -> &'a str {
    ov.and_then(|o| o.aspect_ratio.as_deref())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("4:3")
}

fn effective_layout<'a>(preset: &str, ov: Option<&'a ConsoleEmulationOverride>) -> &'a str {
    if let Some(l) = ov.and_then(|o| o.screen_layout.as_deref()).filter(|s| !s.trim().is_empty()) {
        return l;
    }
    if preset == "original" {
        "default"
    } else {
        "large_screen"
    }
}

pub fn effective_display_mode(console: &str, cfg: &EmulationConfig) -> String {
    let raw = cfg
        .per_console
        .get(console)
        .and_then(|o| o.display_mode.as_deref())
        .unwrap_or(cfg.display_mode.as_str());
    match raw {
        "fill" => "fill".to_string(),
        "integer" => "integer".to_string(),
        _ => "fit".to_string(),
    }
}

pub fn effective_video_filter(console: &str, cfg: &EmulationConfig) -> String {
    if let Some(f) = cfg
        .per_console
        .get(console)
        .and_then(|o| o.video_filter.as_deref())
    {
        return match f {
            "sharp" => "sharp".to_string(),
            "crt" => "crt".to_string(),
            _ => "smooth".to_string(),
        };
    }
    match cfg.video_filter.as_str() {
        "sharp" => "sharp".to_string(),
        "crt" => "crt".to_string(),
        _ => {
            if cfg.preset == "original" && matches!(console, "snes" | "gba" | "gb" | "gbc" | "ds") {
                "sharp".to_string()
            } else {
                "smooth".to_string()
            }
        }
    }
}

pub fn effective_volume(cfg: &EmulationConfig) -> u8 {
    cfg.volume.min(100)
}

/// Genera las opciones verificadas (claves reales de cada core WASM) combinando el perfil general
/// con las sobrescrituras individuales de la consola.
pub fn build_wasm_options(console: &str, core: &str, cfg: &EmulationConfig) -> BTreeMap<String, String> {
    let preset = cfg.preset.as_str();
    let ov = cfg.per_console.get(console);
    let scale = effective_scale(preset, ov);
    let audio_high = effective_audio_high(preset, ov);
    let color_corr = effective_color_correction(preset, ov);
    let aspect = effective_aspect(ov);
    let lang = effective_language(ov);
    let layout = effective_layout(preset, ov);
    let video_filter = effective_video_filter(console, cfg);

    let mut map = BTreeMap::new();
    let mut set = |k: &str, v: &str| {
        map.insert(k.to_string(), v.to_string());
    };

    if video_filter == "crt" {
        set("shader", "crt-easymode.glslp");
    }

    match core {
        "snes9x" => {
            set("snes9x_aspect", if aspect == "16:9" { "uncorrected" } else { "4:3" });
            set("snes9x_overscan", if preset == "original" { "disabled" } else { "auto" });
            set("snes9x_hires_blend", "merge");
            set("snes9x_reduce_sprite_flicker", if preset == "original" { "disabled" } else { "enabled" });
            set("snes9x_audio_interpolation", if audio_high { "gaussian" } else { "simple" });
            set("snes9x_blargg", "disabled");
        }
        "mupen64plus_next" => {
            let res_43 = match scale {
                1 => "640x480",
                3 => "960x720",
                _ => "640x480", // 640x480 es óptimo en WASM WebGL2; el usuario puede subir a 3x (960x720)
            };
            let res_169 = match scale {
                1 => "640x360",
                3 => "1280x720",
                _ => "960x540",
            };
            set("mupen64plus-cpucore", "cached_interpreter");
            set("mupen64plus-rdp-plugin", "gliden64");
            set("mupen64plus-aspect", if aspect == "16:9" { "16:9" } else { "4:3" });
            set("mupen64plus-43screensize", res_43);
            set("mupen64plus-169screensize", res_169);
            set("mupen64plus-BilinearMode", if preset == "performance" { "standard" } else { "3point" });
            set("mupen64plus-CorrectTexrectCoords", "Auto");
            set("mupen64plus-EnableNativeResTexrects", "Optimized");
            set("mupen64plus-EnableHWLighting", if preset == "performance" { "False" } else { "True" });
            set("mupen64plus-EnableLODEmulation", "True");
            set("mupen64plus-EnableFBEmulation", "True");
            set("mupen64plus-pak1", "memory");
        }
        "mgba" => {
            set("mgba_color_correction", if color_corr { "GBA" } else { "OFF" });
            set("mgba_interframe_blending", if preset == "performance" { "OFF" } else { "smart" });
            set("mgba_idle_optimization", "Remove Known");
            set("mgba_frameskip", "0");
            set("mgba_allow_opposing_directions", "no");
            set("mgba_solar_sensor_level", "0");
        }
        "gambatte" => {
            set("gambatte_audio_resampler", if audio_high { "sinc" } else { "cc" });
            set("gambatte_gb_bootloader", "enabled");
            set("gambatte_mix_frames", if preset == "performance" { "disabled" } else { "lcd_ghosting_fast" });
            if console == "gbc" {
                set("gambatte_gb_colorization", "GBC");
                set("gambatte_gbc_color_correction", if color_corr { "GBC only" } else { "disabled" });
                set("gambatte_gbc_color_correction_mode", "accurate");
            } else {
                set("gambatte_gb_colorization", "internal");
                set("gambatte_gb_internal_palette", "GB - DMG");
            }
        }
        "desmume" => {
            let ds_res = match scale {
                1 => "256x192",
                3 => "768x576",
                _ => "512x384",
            };
            let ds_layout = match layout {
                "default" => "top/bottom",
                "side_by_side" => "left/right",
                _ => "hybrid/top",
            };
            set("desmume_internal_resolution", ds_res);
            set("desmume_screens_layout", ds_layout);
            set("desmume_firmware_language", if lang == "Auto" { "Spanish" } else { lang });
            set("desmume_color_depth", if preset == "performance" { "16-bit" } else { "32-bit" });
            set("desmume_gfx_edgemark", "enabled");
            set("desmume_gfx_linehack", "enabled");
            set("desmume_gfx_txthack", "enabled");
            set("desmume_frameskip", "0");
        }
        "melonds" => {
            let m_layout = match layout {
                "default" => "Top/Bottom",
                "side_by_side" => "Left/Right",
                _ => "Hybrid Top",
            };
            set("melonds_screen_layout", m_layout);
            set("melonds_touch_mode", "Mouse");
        }
        "pcsx_rearmed" => {
            set("pcsx_rearmed_drc", "disabled");
            set("pcsx_rearmed_bios", "HLE");
            set("pcsx_rearmed_memcard1", "libretro");
            set("pcsx_rearmed_memcard2", "shared");
            set("pcsx_rearmed_dithering", if preset == "original" { "enabled" } else { "disabled" });
            set("pcsx_rearmed_spu_interpolation", if audio_high { "gaussian" } else { "simple" });
            set("pcsx_rearmed_spu_reverb", "enabled");
            set("pcsx_rearmed_pad1type", "analog");
            set("pcsx_rearmed_vibration", "enabled");
        }
        "mednafen_psx_hw" => {
            let ps_res = match scale {
                1 => "1x(native)",
                3 => "4x",
                _ => "2x(native)",
            };
            set("beetle_psx_hw_internal_resolution", ps_res);
            set("beetle_psx_hw_pgxp_mode", if preset == "original" { "disabled" } else { "memory only" });
            set("beetle_psx_hw_pgxp_vertex", if preset == "original" { "disabled" } else { "enabled" });
            set("beetle_psx_hw_pgxp_texture", if preset == "original" { "disabled" } else { "enabled" });
            set("beetle_psx_hw_dither_mode", if preset == "original" { "1x(native)" } else { "disabled" });
            set("beetle_psx_hw_widescreen_hack", if aspect == "16:9" { "enabled" } else { "disabled" });
            set("beetle_psx_hw_skip_bios", "enabled");
        }
        _ => {}
    }

    if let Some(o) = ov {
        for (k, v) in &o.custom_options {
            if !k.trim().is_empty() {
                map.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
    }

    map
}

/// Convierte `build_wasm_options` en `serde_json::Value` para inyectarlo en `EJS_defaultOptions`.
pub fn build_wasm_options_json(console: &str, core: &str, cfg: &EmulationConfig) -> Value {
    let mut obj = Map::new();
    for (k, v) in build_wasm_options(console, core, cfg) {
        obj.insert(k, Value::String(v));
    }
    Value::Object(obj)
}

/// Genera las opciones reales verificadas contra los `.so` nativos de Libretro
/// (`snes9x`, `mupen64plus_next`, `mgba`, `gambatte`, `desmume`, `melonds`,
/// `flycast`, `azahar`, `citra`, `play`, `pcsx2`, `pcsx_rearmed`, `swanstation`).
pub fn build_native_options(
    console: &str,
    core_id: &str,
    bios_dir: &Path,
    cfg: &EmulationConfig,
) -> BTreeMap<String, String> {
    let preset = cfg.preset.as_str();
    let ov = cfg.per_console.get(console);
    let scale = effective_scale(preset, ov);
    let audio_high = effective_audio_high(preset, ov);
    let color_corr = effective_color_correction(preset, ov);
    let aspect = effective_aspect(ov);
    let lang = effective_language(ov);
    let layout = effective_layout(preset, ov);

    let mut map = BTreeMap::new();
    let mut set = |k: &str, v: &str| {
        map.insert(k.to_string(), v.to_string());
    };

    match core_id {
        "snes9x" => {
            set("snes9x_aspect", if aspect == "16:9" { "uncorrected" } else { "4:3" });
            set("snes9x_overscan", if preset == "original" { "disabled" } else { "auto" });
            set("snes9x_hires_blend", "merge");
            set("snes9x_reduce_sprite_flicker", if preset == "original" { "disabled" } else { "enabled" });
            set("snes9x_audio_interpolation", if audio_high { "gaussian" } else { "simple" });
            set("snes9x_blargg", "disabled");
        }
        "mupen64plus_next" => {
            // Claves verificadas contra `mupen64plus_next_libretro.so`: dynarec x86_64 real + GLideN64 OpenGL.
            // Nota: `ThreadedRenderer=True` invoca el callback privado de RetroArch `0x800003` sin comprobar NULL
            // dentro de `retro_serialize`/`retro_unload_game`, provocando SIGSEGV en hosts Libretro estándar.
            let res_43 = match scale {
                1 => "640x480",
                3 => "1280x960",
                _ => "960x720",
            };
            let res_169 = match scale {
                1 => "640x360",
                3 => "1280x720",
                _ => "960x540",
            };
            set("mupen64plus-cpucore", "dynamic_recompiler");
            set("mupen64plus-rdp-plugin", "gliden64");
            set("mupen64plus-rsp-plugin", "hle");
            set("mupen64plus-ThreadedRenderer", "False");
            set("mupen64plus-aspect", if aspect == "16:9" { "16:9" } else { "4:3" });
            set("mupen64plus-43screensize", res_43);
            set("mupen64plus-169screensize", res_169);
            set("mupen64plus-BilinearMode", if preset == "performance" { "standard" } else { "3point" });
            set("mupen64plus-EnableHWLighting", if preset == "performance" { "False" } else { "True" });
            set("mupen64plus-EnableFBEmulation", "True");
            set("mupen64plus-pak1", "memory");
        }
        "mgba" => {
            set("mgba_color_correction", if color_corr { "GBA" } else { "OFF" });
            set("mgba_interframe_blending", if preset == "performance" { "OFF" } else { "smart" });
            set("mgba_idle_optimization", "Remove Known");
            set("mgba_frameskip", "0");
            set("mgba_allow_opposing_directions", "no");
        }
        "gambatte" => {
            set("gambatte_audio_resampler", if audio_high { "sinc" } else { "cc" });
            set("gambatte_gb_bootloader", "enabled");
            set("gambatte_mix_frames", if preset == "performance" { "disabled" } else { "lcd_ghosting_fast" });
            if console == "gbc" {
                set("gambatte_gb_colorization", "GBC");
                set("gambatte_gbc_color_correction", if color_corr { "GBC only" } else { "disabled" });
                set("gambatte_gbc_color_correction_mode", "accurate");
            } else {
                set("gambatte_gb_colorization", "internal");
                set("gambatte_gb_internal_palette", "GB - DMG");
            }
        }
        "desmume" => {
            // Claves verificadas contra `desmume_libretro.so`: JIT x86_64 + 4 hilos + OpenGL hardware
            let ds_res = match scale {
                1 => "256x192",
                3 => "768x576",
                _ => "512x384",
            };
            let ds_layout = match layout {
                "default" => "top/bottom",
                "side_by_side" => "left/right",
                _ => "hybrid/top",
            };
            set("desmume_cpu_mode", "jit");
            set("desmume_jit_block_size", "12");
            set("desmume_num_cores", "4");
            set("desmume_opengl_mode", "enabled");
            set("desmume_internal_resolution", ds_res);
            set("desmume_screens_layout", ds_layout);
            set("desmume_firmware_language", if lang == "Auto" { "Spanish" } else { lang });
            set("desmume_color_depth", if preset == "performance" { "16-bit" } else { "32-bit" });
            set("desmume_gfx_edgemark", "enabled");
            set("desmume_gfx_linehack", "enabled");
            set("desmume_gfx_txthack", "enabled");
            set("desmume_pointer_mouse", "enabled");
            set("desmume_pointer_type", "touch");
            set("desmume_frameskip", "0");
        }
        "melonds" => {
            // Claves verificadas contra `melonds_libretro.so`: JIT + fastmem + OpenGL + threaded
            let m_layout = match layout {
                "default" => "Top/Bottom",
                "side_by_side" => "Left/Right",
                _ => "Hybrid Top",
            };
            set("melonds_jit_enable", "enabled");
            set("melonds_jit_block_size", "32");
            set("melonds_jit_branch_optimisations", "enabled");
            set("melonds_jit_literal_optimisations", "enabled");
            set("melonds_jit_fast_memory", "enabled");
            set("melonds_opengl_renderer", "enabled");
            set("melonds_threaded_renderer", "enabled");
            set("melonds_boot_directly", "enabled");
            set("melonds_screen_layout", m_layout);
            set("melonds_touch_mode", "Touch");
        }
        "flycast" => {
            let dc_res = match scale {
                1 => "640x480",
                3 => "1920x1440",
                _ => "1280x960",
            };
            let aniso = match preset {
                "ultra" => "16",
                "steam_deck" => "4",
                "performance" | "original" => "off",
                _ => "8",
            };
            let alpha = if preset == "ultra" {
                "per-pixel (accurate)"
            } else {
                "per-triangle (normal)"
            };
            set("reicast_hle_bios", if has_dc_bios(bios_dir) { "disabled" } else { "enabled" });
            set("reicast_internal_resolution", dc_res);
            set("reicast_cable_type", if preset == "original" { "TV (RGB)" } else { "VGA" });
            set("reicast_language", if lang == "Auto" { "Spanish" } else { lang });
            set("reicast_region", "USA");
            set("reicast_broadcast", "NTSC");
            set("reicast_alpha_sorting", alpha);
            set("reicast_anisotropic_filtering", aniso);
            set("reicast_mipmapping", "enabled");
            set("reicast_fix_upscale_bleeding_edge", "enabled");
            set("reicast_gdrom_fast_loading", if preset == "original" { "disabled" } else { "enabled" });
            set("reicast_enable_dsp", if audio_high { "enabled" } else { "disabled" });
            set("reicast_threaded_rendering", "enabled");
            set("reicast_widescreen_hack", if aspect == "16:9" { "enabled" } else { "disabled" });
            set("reicast_widescreen_cheats", if aspect == "16:9" { "enabled" } else { "disabled" });
            set("reicast_device_port1_slot1", "VMU");
            set("reicast_device_port1_slot2", "Purupuru");
            set("reicast_per_content_vmus", "VMU A1");
        }
        "azahar" => {
            // Claves y valores exactos verificados contra `azahar_libretro.so`
            // CRÍTICO: activar CPU JIT (Dynarmic) + desactivar fastinterp + accurate_mul solo en ultra
            let azahar_layout = match layout {
                "default" => "default",
                "side_by_side" => "side_by_side",
                _ => "large_screen",
            };
            let res_str = scale.to_string(); // "1", "2", "3"
            set("citra_use_cpu_jit", "enabled");
            set("citra_use_fastinterp", "disabled");
            set("citra_language_value", if lang == "Auto" { "Spanish" } else { lang });
            set("citra_audio_emulation", "hle");
            set("citra_use_hw_shader", "enabled");
            set("citra_use_shader_jit", "enabled");
            set("citra_shaders_accurate_mul", if preset == "ultra" { "enabled" } else { "disabled" });
            set("citra_use_disk_shader_cache", "enabled");
            set("citra_resolution_factor", &res_str);
            set("citra_layout_option", azahar_layout);
            set("citra_enable_mouse_touchscreen", "enabled");
            set("citra_enable_touch_touchscreen", "enabled");
        }
        "citra" => {
            // Claves y valores exactos verificados contra `citra_libretro.so` (SET_VARIABLES)
            let citra_res = match scale {
                1 => "1x (Native)",
                3 => "3x",
                _ => "2x",
            };
            let citra_layout = match layout {
                "default" => "Default Top-Bottom Screen",
                "side_by_side" => "Side by Side",
                _ => "Large Screen, Small Screen",
            };
            set("citra_use_cpu_jit", "enabled");
            set("citra_use_hw_shaders", "enabled");
            set("citra_use_shader_jit", "enabled");
            set("citra_use_hw_shader_cache", "enabled");
            set("citra_use_acc_geo_shaders", if preset == "ultra" { "enabled" } else { "disabled" });
            set("citra_resolution_factor", citra_res);
            set("citra_layout_option", citra_layout);
            set("citra_mouse_touchscreen", "enabled");
            set("citra_touch_touchscreen", "enabled");
            set("citra_language", if lang == "Auto" { "Spanish" } else { lang });
        }
        "play" => {
            // Claves exactas verificadas en `play_libretro.so`
            // Play! HLE es exigente: 1x por defecto salvo sobrescritura explícita o perfil ultra
            let play_scale = ov
                .and_then(|o| o.resolution_scale)
                .unwrap_or(if preset == "ultra" { 2 } else { 1 })
                .clamp(1, 3);
            let res_str = play_scale.to_string();
            set("play_res_multi", &res_str);
            set("play_bilinear_filtering", if preset == "original" { "disabled" } else { "enabled" });
        }
        "pcsx2" => {
            // Claves y valores exactos verificados contra `pcsx2_libretro.so` (MTVU + Instant VU1 + Fastmem + EE Recompiler)
            let res_str = match scale {
                1 => "1x (Native)",
                3 => "4x",
                _ => "2x",
            };
            let aniso = match preset {
                "ultra" => "16x",
                "steam_deck" => "4x",
                "performance" | "original" => "disabled",
                _ => "8x",
            };
            let blend = match preset {
                "ultra" => "High",
                "performance" => "Minimum",
                _ => "Basic",
            };
            let ps2_widescreen = match ov.and_then(|o| o.aspect_ratio.as_deref()) {
                Some("16:9") => "enabled (16:9)",
                Some("4:3") => "disabled",
                _ if preset == "steam_deck" => "enabled (16:10)",
                _ => "disabled",
            };
            set("pcsx2_renderer", "OpenGL");
            set("pcsx2_ee_cpu", "Recompiler");
            set("pcsx2_mtvu", "enabled");
            set("pcsx2_instant_vu1", "enabled");
            set("pcsx2_fastmem", "enabled");
            set("pcsx2_upscale_multiplier", res_str);
            set("pcsx2_blending_accuracy", blend);
            set("pcsx2_anisotropic_filtering", aniso);
            set("pcsx2_deinterlace_mode", "Automatic");
            set("pcsx2_dithering", if preset == "original" { "Unscaled" } else { "disabled" });
            set("pcsx2_fastboot", "enabled");
            set("pcsx2_fastcdvd", "disabled");
            set("pcsx2_pcrtc_antiblur", if preset == "original" { "disabled" } else { "enabled" });
            set("pcsx2_widescreen_hint", ps2_widescreen);
            set("pcsx2_shared_memory_cards", "enabled");
            set("pcsx2_hle_emulation", "disabled");
        }
        "pcsx_rearmed" => {
            // Claves y valores exactos verificados contra `pcsx_rearmed_libretro.so`:
            // Lightrec x86_64 JIT + GPU async thread + SPU thread; NEON 2x software solo en ultra (es CPU-bound)
            let has_retail = find_retail_ps1_bios(bios_dir).is_some();
            set("pcsx_rearmed_bios", if has_retail { "auto" } else { "HLE" });
            set("pcsx_rearmed_memcard1", "libretro");
            set("pcsx_rearmed_memcard2", "shared");
            set("pcsx_rearmed_drc", "enabled");
            set("pcsx_rearmed_gpu_thread_rendering", "async");
            set("pcsx_rearmed_spu_thread", "enabled");
            set("pcsx_rearmed_neon_enhancement_enable", if scale >= 3 { "enabled" } else { "disabled" });
            set("pcsx_rearmed_neon_enhancement_no_main", "disabled");
            set("pcsx_rearmed_rgb32_output", if preset == "original" { "disabled" } else { "enabled" });
            set("pcsx_rearmed_dithering", if preset == "original" { "enabled" } else { "disabled" });
            set("pcsx_rearmed_spu_interpolation", if audio_high { "gaussian" } else { "simple" });
            set("pcsx_rearmed_spu_reverb", "enabled");
            set("pcsx_rearmed_cd_readahead", "12");
            set("pcsx_rearmed_vibration", "enabled");
        }
        "swanstation" => {
            // Claves y valores exactos verificados contra `swanstation_libretro.so`:
            // Recompiler x86_64 + OpenGL hardware + GPU thread
            let has_retail = find_retail_ps1_bios(bios_dir).is_some();
            let res_str = scale.to_string();
            set("swanstation_CPU_ExecutionMode", "Recompiler");
            set("swanstation_GPU_Renderer", "OpenGL");
            set("swanstation_GPU_UseThread", "true");
            set("swanstation_GPU_ResolutionScale", &res_str);
            set("swanstation_GPU_PGXPEnable", if preset == "original" { "false" } else { "true" });
            set("swanstation_GPU_PGXPTextureCorrection", if preset == "original" { "false" } else { "true" });
            set("swanstation_GPU_TrueColor", if preset == "original" { "false" } else { "true" });
            set("swanstation_Display_AspectRatio", if aspect == "16:9" { "16:9" } else { "4:3" });
            set("swanstation_GPU_WidescreenHack", if aspect == "16:9" { "true" } else { "false" });
            set("swanstation_MemoryCards_Card1Type", "Libretro");
            // PatchFastBoot solo es seguro con BIOS retail Sony; con OpenBIOS colgaría el arranque
            set("swanstation_BIOS_PatchFastBoot", if has_retail { "true" } else { "false" });
        }
        _ => {}
    }

    if let Some(o) = ov {
        for (k, v) in &o.custom_options {
            if !k.trim().is_empty() {
                map.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
    }

    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genera_claves_reales_verificadas_en_los_5_perfiles() {
        let dir = tempfile::tempdir().unwrap();
        for preset_id in ["optimal_hd", "steam_deck", "original", "performance", "ultra"] {
            let cfg = EmulationConfig {
                preset: preset_id.into(),
                ..Default::default()
            };
            let az = build_native_options("3ds", "azahar", dir.path(), &cfg);
            assert!(az.contains_key("citra_resolution_factor"));
            assert!(az.contains_key("citra_use_hw_shader"));
            assert!(az.contains_key("citra_enable_mouse_touchscreen"));
            assert_eq!(az.get("citra_use_cpu_jit").map(String::as_str), Some("enabled"));
            assert_eq!(az.get("citra_use_fastinterp").map(String::as_str), Some("disabled"));
            assert_eq!(az.get("citra_language_value").map(String::as_str), Some("Spanish"));

            let n64 = build_native_options("n64", "mupen64plus_next", dir.path(), &cfg);
            assert_eq!(n64.get("mupen64plus-cpucore").map(String::as_str), Some("dynamic_recompiler"));
            assert_eq!(n64.get("mupen64plus-ThreadedRenderer").map(String::as_str), Some("False"));

            let nds = build_native_options("ds", "desmume", dir.path(), &cfg);
            assert_eq!(nds.get("desmume_cpu_mode").map(String::as_str), Some("jit"));
            assert_eq!(nds.get("desmume_opengl_mode").map(String::as_str), Some("enabled"));

            let pcsx2 = build_native_options("ps2", "pcsx2", dir.path(), &cfg);
            assert_eq!(pcsx2.get("pcsx2_mtvu").map(String::as_str), Some("enabled"));
            assert_eq!(pcsx2.get("pcsx2_instant_vu1").map(String::as_str), Some("enabled"));
            assert_eq!(pcsx2.get("pcsx2_fastmem").map(String::as_str), Some("enabled"));

            let rearmed = build_native_options("ps1", "pcsx_rearmed", dir.path(), &cfg);
            assert_eq!(rearmed.get("pcsx_rearmed_drc").map(String::as_str), Some("enabled"));
            assert_eq!(rearmed.get("pcsx_rearmed_gpu_thread_rendering").map(String::as_str), Some("async"));
            assert_eq!(rearmed.get("pcsx_rearmed_spu_thread").map(String::as_str), Some("enabled"));

            let ci = build_native_options("3ds", "citra", dir.path(), &cfg);
            assert!(ci.get("citra_resolution_factor").unwrap().contains('x'));
            assert!(ci.contains_key("citra_use_hw_shaders"));
            assert_eq!(ci.get("citra_language").map(String::as_str), Some("Spanish"));

            let dc = build_native_options("dreamcast", "flycast", dir.path(), &cfg);
            assert_eq!(dc.get("reicast_hle_bios").map(String::as_str), Some("enabled"));
            assert_eq!(dc.get("reicast_device_port1_slot1").map(String::as_str), Some("VMU"));
            assert_eq!(dc.get("reicast_per_content_vmus").map(String::as_str), Some("VMU A1"));

            let ps2 = build_native_options("ps2", "play", dir.path(), &cfg);
            assert!(ps2.contains_key("play_res_multi"));
            assert!(!ps2.contains_key("play_res_factor"));

            let snes = build_wasm_options("snes", "snes9x", &cfg);
            assert!(snes.contains_key("snes9x_hires_blend"));
            assert!(!snes.contains_key("snes9x_gfx_hires"));

            let ds = build_wasm_options("ds", "desmume", &cfg);
            assert_eq!(ds.get("desmume_firmware_language").map(String::as_str), Some("Spanish"));
            assert!(!ds.contains_key("desmume_pointer_mouse"));

            let ss = build_native_options("ps1", "swanstation", dir.path(), &cfg);
            assert_eq!(ss.get("swanstation_BIOS_PatchFastBoot").map(String::as_str), Some("false"));
        }

        // Comprobación específica del perfil dedicado Steam Deck (800p / RDNA 2)
        let deck_cfg = EmulationConfig {
            preset: "steam_deck".into(),
            ..Default::default()
        };
        let deck_dc = build_native_options("dreamcast", "flycast", dir.path(), &deck_cfg);
        assert_eq!(deck_dc.get("reicast_internal_resolution").map(String::as_str), Some("1280x960"));
        assert_eq!(deck_dc.get("reicast_anisotropic_filtering").map(String::as_str), Some("4"));
        let deck_ps2 = build_native_options("ps2", "pcsx2", dir.path(), &deck_cfg);
        assert_eq!(deck_ps2.get("pcsx2_upscale_multiplier").map(String::as_str), Some("2x"));
        assert_eq!(deck_ps2.get("pcsx2_anisotropic_filtering").map(String::as_str), Some("4x"));
        assert_eq!(deck_ps2.get("pcsx2_widescreen_hint").map(String::as_str), Some("enabled (16:10)"));
        let deck_3ds = build_native_options("3ds", "azahar", dir.path(), &deck_cfg);
        assert_eq!(deck_3ds.get("citra_resolution_factor").map(String::as_str), Some("2"));
        assert_eq!(deck_3ds.get("citra_layout_option").map(String::as_str), Some("large_screen"));
    }

    #[test]
    fn sobrescritura_individual_prevalece_sobre_perfil_general() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = EmulationConfig {
            preset: "performance".into(),
            ..Default::default()
        };
        let mut ov = ConsoleEmulationOverride {
            resolution_scale: Some(3),
            screen_layout: Some("side_by_side".into()),
            language: Some("English".into()),
            display_mode: Some("fill".into()),
            video_filter: Some("crt".into()),
            ..Default::default()
        };
        ov.custom_options.insert("citra_texture_filter".into(), "xBRZ".into());
        cfg.per_console.insert("3ds".into(), ov);

        let az = build_native_options("3ds", "azahar", dir.path(), &cfg);
        assert_eq!(az.get("citra_resolution_factor").map(String::as_str), Some("3"));
        assert_eq!(az.get("citra_layout_option").map(String::as_str), Some("side_by_side"));
        assert_eq!(az.get("citra_language_value").map(String::as_str), Some("English"));
        assert_eq!(az.get("citra_texture_filter").map(String::as_str), Some("xBRZ"));
        assert_eq!(effective_display_mode("3ds", &cfg), "fill");
        assert_eq!(effective_video_filter("3ds", &cfg), "crt");
        assert_eq!(effective_display_mode("snes", &cfg), "fit");
    }
}
