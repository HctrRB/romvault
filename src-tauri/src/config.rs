use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::consoles::all_consoles;

fn default_emulatorjs_data_url() -> String {
    "https://cdn.emulatorjs.org/stable/data/".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneralConfig {
    pub fullscreen: bool,
    pub language: String,
    #[serde(default = "default_emulatorjs_data_url")]
    pub emulatorjs_data_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PathsConfig {
    pub roms_dir: String,
    pub downloads_dir: String,
    pub media_dir: String,
    pub dats_dir: String,
    pub db_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonFeedEntry {
    pub name: String,
    pub url: String,
    pub enabled: bool,
    pub default_console: Option<String>,
}

fn default_json_feeds() -> Vec<JsonFeedEntry> {
    vec![
        JsonFeedEntry {
            name: "WebRetro Classics Catalog (gamesforsite/webretro)".into(),
            url: "https://raw.githubusercontent.com/gamesforsite/webretro/main/roms.json".into(),
            enabled: true,
            default_console: None,
        },
        JsonFeedEntry {
            name: "RomGoGetter Community JSON (GitHub)".into(),
            url: "https://raw.githubusercontent.com/shokoe/RomGoGetter/main/RomGoGetter_groups.json"
                .into(),
            enabled: true,
            default_console: None,
        },
    ]
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourcesConfig {
    pub enable_archive_org: bool,
    #[serde(default = "default_true")]
    pub enable_retrostic: bool,
    #[serde(default = "default_true")]
    pub enable_romsfun: bool,
    #[serde(default = "default_true")]
    pub enable_vimm: bool,
    #[serde(default = "default_true")]
    pub enable_wowroms: bool,
    pub enable_minerva: bool,
    pub enable_lolroms: bool,
    pub wayback_fallback: bool,
    pub minerva_base_url: String,
    pub lolroms_base_url: String,
    pub archive_org_collections: BTreeMap<String, Vec<String>>,
    #[serde(default = "default_json_feeds")]
    pub json_feeds: Vec<JsonFeedEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetadataConfig {
    pub screenscraper_dev_id: String,
    pub screenscraper_dev_password: String,
    pub screenscraper_user_id: String,
    pub screenscraper_user_password: String,
    pub thegamesdb_api_key: String,
    pub retroapi_url: String,
    pub use_libretro_thumbnails: bool,
    #[serde(default)]
    pub igdb_client_id: String,
    #[serde(default)]
    pub igdb_client_secret: String,
    #[serde(default = "default_true")]
    pub use_openvgdb: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadsConfig {
    pub max_concurrent: usize,
    pub max_retries: i32,
    pub aria2_path: String,
    pub verify_after_download: bool,
    pub auto_rename: bool,
    pub auto_organize: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmulatorConfig {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub supports_save_states: bool,
}

fn default_emulation_preset() -> String {
    "optimal_hd".into()
}

fn default_display_mode() -> String {
    "fit".into()
}

fn default_video_filter() -> String {
    "smooth".into()
}

fn default_volume() -> u8 {
    85
}

/// Ajustes individuales opcionales por consola que sobrescriben el perfil general.
/// Cualquier campo `None` hereda el valor del perfil general seleccionado.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConsoleEmulationOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution_scale: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aspect_ratio: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_filter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_layout: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_correction: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_quality: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Opciones avanzadas Libretro (clave = valor exacto del núcleo) para sobrescritura manual.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub custom_options: BTreeMap<String, String>,
}

/// Perfil general de emulación + ajustes estandarizados de vídeo/audio + sobrescrituras por consola.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EmulationConfig {
    /// `"optimal_hd"` | `"steam_deck"` | `"original"` | `"performance"` | `"ultra"`
    #[serde(default = "default_emulation_preset")]
    pub preset: String,
    /// Modo de escalado en ventana/pantalla completa: `"fit"` | `"fill"` | `"integer"`
    #[serde(default = "default_display_mode")]
    pub display_mode: String,
    /// Filtro visual unificado (WASM + Nativo GL): `"smooth"` | `"sharp"` | `"crt"`
    #[serde(default = "default_video_filter")]
    pub video_filter: String,
    /// Volumen maestro de emulación (0–100) compartido entre WASM y Nativo GL
    #[serde(default = "default_volume")]
    pub volume: u8,
    #[serde(default)]
    pub per_console: BTreeMap<String, ConsoleEmulationOverride>,
}

impl Default for EmulationConfig {
    fn default() -> Self {
        Self {
            preset: default_emulation_preset(),
            display_mode: default_display_mode(),
            video_filter: default_video_filter(),
            volume: default_volume(),
            per_console: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub general: GeneralConfig,
    pub paths: PathsConfig,
    pub sources: SourcesConfig,
    pub metadata: MetadataConfig,
    pub downloads: DownloadsConfig,
    pub emulators: BTreeMap<String, EmulatorConfig>,
    #[serde(default)]
    pub emulation: EmulationConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut collections = BTreeMap::new();
        for c in all_consoles() {
            collections.insert(
                c.id.to_string(),
                c.default_archive_collections
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
            );
        }

        let mut emulators = BTreeMap::new();
        for (cid, label) in [
            ("snes", "ROMVault Integrado (Snes9x WASM)"),
            ("n64", "ROMVault Integrado (Mupen64Plus-Next WASM)"),
            ("gba", "ROMVault Integrado (mGBA WASM)"),
            ("gb", "ROMVault Integrado (Gambatte WASM)"),
            ("gbc", "ROMVault Integrado (Gambatte WASM)"),
            ("ds", "ROMVault Integrado (DeSmuME / melonDS WASM)"),
            ("ps1", "ROMVault Integrado (PCSX-ReARMed WASM / GL)"),
            ("dreamcast", "ROMVault Integrado (Flycast GL)"),
            ("ps2", "ROMVault Integrado (Play! HLE / LRPS2 GL)"),
            ("3ds", "ROMVault Integrado (Azahar / Citra GL)"),
        ] {
            emulators.insert(
                cid.into(),
                EmulatorConfig {
                    name: label.into(),
                    command: "romvault-integrated".into(),
                    args: vec![],
                    supports_save_states: true,
                },
            );
        }

        Self {
            general: GeneralConfig {
                fullscreen: false,
                language: "es".into(),
                emulatorjs_data_url: default_emulatorjs_data_url(),
            },
            paths: PathsConfig {
                roms_dir: "~/Games/ROMs".into(),
                downloads_dir: "~/.local/share/romvault/downloads".into(),
                media_dir: "~/.local/share/romvault/media".into(),
                dats_dir: "~/.local/share/romvault/dats".into(),
                db_path: "~/.local/share/romvault/romvault.db".into(),
            },
            sources: SourcesConfig {
                enable_archive_org: true,
                enable_retrostic: true,
                enable_romsfun: true,
                enable_vimm: true,
                enable_wowroms: true,
                enable_minerva: true,
                enable_lolroms: true,
                wayback_fallback: true,
                minerva_base_url: "https://minerva-archive.org".into(),
                lolroms_base_url: "https://lolroms.com".into(),
                archive_org_collections: collections,
                json_feeds: default_json_feeds(),
            },
            metadata: MetadataConfig {
                screenscraper_dev_id: String::new(),
                screenscraper_dev_password: String::new(),
                screenscraper_user_id: String::new(),
                screenscraper_user_password: String::new(),
                thegamesdb_api_key: String::new(),
                retroapi_url: "https://retroapi.konsumer.workers.dev".into(),
                use_libretro_thumbnails: true,
                igdb_client_id: String::new(),
                igdb_client_secret: String::new(),
                use_openvgdb: true,
            },
            downloads: DownloadsConfig {
                max_concurrent: 3,
                max_retries: 3,
                aria2_path: "aria2c".into(),
                verify_after_download: true,
                auto_rename: true,
                auto_organize: true,
            },
            emulators,
            emulation: EmulationConfig::default(),
        }
    }
}

impl AppConfig {
    /// Ruta del archivo de configuración: `~/.config/romvault/config.toml`.
    pub fn config_path() -> PathBuf {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/romvault/config.toml")
    }

    /// Expande `~` al directorio personal del usuario.
    pub fn expand_path(raw: &str) -> PathBuf {
        if let Some(rest) = raw.strip_prefix("~/") {
            return dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(rest);
        }
        if raw == "~" {
            return dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        }
        PathBuf::from(raw)
    }

    pub fn load_or_create() -> Result<Self> {
        let path = Self::config_path();
        if path.exists() {
            let content = std::fs::read_to_string(&path)?;
            let mut cfg: AppConfig = toml::from_str(&content)?;
            // Garantizar que cualquier consola nueva tenga colecciones y emulador por defecto
            let defaults = Self::default();
            let mut dirty = false;
            for (k, v) in defaults.sources.archive_org_collections {
                if !cfg.sources.archive_org_collections.contains_key(&k) {
                    cfg.sources.archive_org_collections.insert(k, v);
                    dirty = true;
                }
            }
            for (k, v) in defaults.emulators {
                if !cfg.emulators.contains_key(&k) {
                    cfg.emulators.insert(k, v);
                    dirty = true;
                }
            }
            for feed in defaults.sources.json_feeds {
                if !cfg.sources.json_feeds.iter().any(|f| f.url == feed.url) {
                    cfg.sources.json_feeds.push(feed);
                    dirty = true;
                }
            }
            if cfg.general.emulatorjs_data_url.trim().is_empty() {
                cfg.general.emulatorjs_data_url = default_emulatorjs_data_url();
                dirty = true;
            }
            if cfg.sanitize() {
                dirty = true;
            }
            if dirty {
                let _ = cfg.save();
            }
            Ok(cfg)
        } else {
            let cfg = Self::default();
            cfg.save()?;
            Ok(cfg)
        }
    }

    /// Normaliza límites seguros de configuración y restaura rutas/URLs inválidas.
    /// Devuelve `true` si se corrigió algún campo.
    pub fn sanitize(&mut self) -> bool {
        let mut changed = false;
        let clamped_conc = self.downloads.max_concurrent.clamp(1, 6);
        if self.downloads.max_concurrent != clamped_conc {
            self.downloads.max_concurrent = clamped_conc;
            changed = true;
        }
        let clamped_retries = self.downloads.max_retries.clamp(1, 8);
        if self.downloads.max_retries != clamped_retries {
            self.downloads.max_retries = clamped_retries;
            changed = true;
        }
        // Migrar y purgar feeds FC2 con códigos crípticos MAME (2020bb, 3ninja, 18wheelr) que duplicaban el catálogo
        let before_feeds = self.sources.json_feeds.len();
        self.sources
            .json_feeds
            .retain(|f| !f.url.contains("fabricioanciaes/fc2json"));
        if self.sources.json_feeds.len() != before_feeds {
            changed = true;
        }
        // Migrar y purgar colecciones rotas o problemáticas de Archive.org (selfboot incompletos, apfix, CIA cifrados)
        const DEPRECATED_COLLECTIONS: &[&str] = &[
            "DreamcastSelfBoot",
            "nds_apfix",
            "3ds-cia-undatted-encrypted",
            "MySnesRoms",
        ];
        for cols in self.sources.archive_org_collections.values_mut() {
            let before = cols.len();
            cols.retain(|c| !DEPRECATED_COLLECTIONS.iter().any(|bad| c.eq_ignore_ascii_case(bad)));
            if cols.len() != before {
                changed = true;
            }
        }
        let defaults_for_cols = Self::default();
        for (cid, def_cols) in &defaults_for_cols.sources.archive_org_collections {
            let entry = self.sources.archive_org_collections.entry(cid.clone()).or_default();
            if entry.is_empty() {
                *entry = def_cols.clone();
                changed = true;
            }
        }
        let ejs_url = self.general.emulatorjs_data_url.trim();
        let valid_ejs = ejs_url.starts_with("https://")
            || ejs_url.starts_with("http://127.0.0.1")
            || ejs_url.starts_with("http://localhost");
        if !valid_ejs {
            self.general.emulatorjs_data_url = default_emulatorjs_data_url();
            changed = true;
        }
        if self.paths.roms_dir.trim().is_empty() {
            self.paths.roms_dir = "~/Games/ROMs".into();
            changed = true;
        }
        if self.paths.downloads_dir.trim().is_empty() {
            self.paths.downloads_dir = "~/.local/share/romvault/downloads".into();
            changed = true;
        }
        if self.paths.media_dir.trim().is_empty() {
            self.paths.media_dir = "~/.local/share/romvault/media".into();
            changed = true;
        }
        if self.paths.dats_dir.trim().is_empty() {
            self.paths.dats_dir = "~/.local/share/romvault/dats".into();
            changed = true;
        }
        if self.paths.db_path.trim().is_empty() {
            self.paths.db_path = "~/.local/share/romvault/romvault.db".into();
            changed = true;
        }
        // Migrar referencias obsoletas a Flatpaks desinstalados hacia los motores integrados de ROMVault
        let defaults = Self::default();
        for (cid, emu) in self.emulators.iter_mut() {
            if emu.command.trim().starts_with("flatpak run ") {
                if let Some(def) = defaults.emulators.get(cid) {
                    *emu = def.clone();
                    changed = true;
                }
            }
        }
        // Validar idioma de interfaz (es / en)
        let lang = self.general.language.trim().to_lowercase();
        let normalized_lang = if lang.starts_with("en") { "en" } else { "es" };
        if self.general.language != normalized_lang {
            self.general.language = normalized_lang.into();
            changed = true;
        }
        // Validar perfil de emulación, opciones de pantalla/filtro/volumen y sobrescrituras por consola
        let valid_presets = ["optimal_hd", "steam_deck", "original", "performance", "ultra"];
        if !valid_presets.contains(&self.emulation.preset.as_str()) {
            self.emulation.preset = default_emulation_preset();
            changed = true;
        }
        if !matches!(self.emulation.display_mode.as_str(), "fit" | "fill" | "integer") {
            self.emulation.display_mode = default_display_mode();
            changed = true;
        }
        if !matches!(self.emulation.video_filter.as_str(), "smooth" | "sharp" | "crt") {
            self.emulation.video_filter = default_video_filter();
            changed = true;
        }
        if self.emulation.volume > 100 {
            self.emulation.volume = 100;
            changed = true;
        }
        for ov in self.emulation.per_console.values_mut() {
            if let Some(sc) = ov.resolution_scale {
                let clamped = sc.clamp(1, 3);
                if clamped != sc {
                    ov.resolution_scale = Some(clamped);
                    changed = true;
                }
            }
            if let Some(ref ar) = ov.aspect_ratio {
                if !matches!(ar.as_str(), "4:3" | "16:9") {
                    ov.aspect_ratio = None;
                    changed = true;
                }
            }
            if let Some(ref dm) = ov.display_mode {
                if !matches!(dm.as_str(), "fit" | "fill" | "integer") {
                    ov.display_mode = None;
                    changed = true;
                }
            }
            if let Some(ref vf) = ov.video_filter {
                if !matches!(vf.as_str(), "smooth" | "sharp" | "crt") {
                    ov.video_filter = None;
                    changed = true;
                }
            }
            if let Some(ref sl) = ov.screen_layout {
                if !matches!(sl.as_str(), "large_screen" | "side_by_side" | "default") {
                    ov.screen_layout = None;
                    changed = true;
                }
            }
            if let Some(ref aq) = ov.audio_quality {
                if !matches!(aq.as_str(), "high" | "fast") {
                    ov.audio_quality = None;
                    changed = true;
                }
            }
            if let Some(ref lg) = ov.language {
                if !matches!(lg.as_str(), "Spanish" | "English" | "Auto") {
                    ov.language = None;
                    changed = true;
                }
            }
            let before = ov.custom_options.len();
            ov.custom_options.retain(|k, _| !k.trim().is_empty());
            if ov.custom_options.len() != before {
                changed = true;
            }
        }
        self.emulation.per_console.retain(|_, ov| {
            ov.resolution_scale.is_some()
                || ov.aspect_ratio.is_some()
                || ov.display_mode.is_some()
                || ov.video_filter.is_some()
                || ov.screen_layout.is_some()
                || ov.color_correction.is_some()
                || ov.audio_quality.is_some()
                || ov.language.is_some()
                || !ov.custom_options.is_empty()
        });
        changed
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let body = toml::to_string_pretty(self)?;
        std::fs::write(&path, body)?;
        Ok(())
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        std::fs::create_dir_all(Self::expand_path(&self.paths.roms_dir))?;
        std::fs::create_dir_all(Self::expand_path(&self.paths.downloads_dir))?;
        std::fs::create_dir_all(Self::expand_path(&self.paths.media_dir))?;
        std::fs::create_dir_all(Self::expand_path(&self.paths.dats_dir))?;
        if let Some(parent) = Self::expand_path(&self.paths.db_path).parent() {
            std::fs::create_dir_all(parent)?;
        }
        let torrents_dir = Self::expand_path(&self.paths.dats_dir)
            .parent()
            .map(|p| p.join("torrents"));
        if let Some(td) = torrents_dir {
            std::fs::create_dir_all(td)?;
        }
        if let Some(home) = dirs::home_dir() {
            let _ = std::fs::create_dir_all(home.join("Games/BIOS"));
            let _ = std::fs::create_dir_all(home.join("Games/Saves/romvault"));
            let _ = std::fs::create_dir_all(home.join("Games/States/romvault"));
            let _ = std::fs::create_dir_all(home.join(".local/share/romvault/cores"));
            let _ = std::fs::create_dir_all(home.join(".local/share/romvault/ejs-cache"));
            let _ = std::fs::create_dir_all(home.join(".local/share/romvault/bin"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializa_y_deserializa_config_toml() {
        let cfg = AppConfig::default();
        let text = toml::to_string_pretty(&cfg).unwrap();
        let parsed: AppConfig = toml::from_str(&text).unwrap();
        assert_eq!(parsed.paths.roms_dir, "~/Games/ROMs");
        assert!(parsed.sources.archive_org_collections.contains_key("snes"));
        assert!(parsed.sources.archive_org_collections.contains_key("n64"));
        assert!(parsed.sources.archive_org_collections.contains_key("ps2"));
        assert!(parsed.sources.archive_org_collections.contains_key("dreamcast"));
        assert!(parsed.emulators.contains_key("3ds"));
    }

    #[test]
    fn sanitize_ajusta_limites_y_urls_invalidas() {
        let mut cfg = AppConfig::default();
        cfg.downloads.max_concurrent = 99;
        cfg.downloads.max_retries = 0;
        cfg.general.emulatorjs_data_url = "ftp://bad.example/data/".into();
        cfg.paths.roms_dir = "   ".into();

        assert!(cfg.sanitize());
        assert_eq!(cfg.downloads.max_concurrent, 6);
        assert_eq!(cfg.downloads.max_retries, 1);
        assert_eq!(
            cfg.general.emulatorjs_data_url,
            "https://cdn.emulatorjs.org/stable/data/"
        );
        assert_eq!(cfg.paths.roms_dir, "~/Games/ROMs");
        assert!(!cfg.sanitize());

        // Verifica migración de Flatpaks obsoletos a motor integrado
        cfg.emulators.get_mut("ps2").unwrap().command = "flatpak run net.pcsx2.PCSX2".into();
        assert!(cfg.sanitize());
        assert_eq!(cfg.emulators["ps2"].command, "romvault-integrated");

        // Verifica sanitización de perfil de emulación y sobrescrituras por consola
        cfg.emulation.preset = "desconocido".into();
        cfg.emulation.per_console.insert(
            "3ds".into(),
            ConsoleEmulationOverride {
                resolution_scale: Some(9),
                aspect_ratio: Some("invalid".into()),
                screen_layout: Some("side_by_side".into()),
                ..Default::default()
            },
        );
        assert!(cfg.sanitize());
        assert_eq!(cfg.emulation.preset, "optimal_hd");
        assert_eq!(cfg.emulation.per_console["3ds"].resolution_scale, Some(3));
        assert_eq!(cfg.emulation.per_console["3ds"].aspect_ratio, None);
        assert_eq!(
            cfg.emulation.per_console["3ds"].screen_layout.as_deref(),
            Some("side_by_side")
        );

        // Verifica que steam_deck y el idioma inglés se preservan tras sanitize()
        cfg.emulation.preset = "steam_deck".into();
        cfg.general.language = "en".into();
        assert!(!cfg.sanitize());
        assert_eq!(cfg.emulation.preset, "steam_deck");
        assert_eq!(cfg.general.language, "en");
    }
}
