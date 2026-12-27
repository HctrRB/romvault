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
            name: "FC2 JSON — Super Nintendo (fabricioanciaes/fc2json)".into(),
            url: "https://raw.githubusercontent.com/fabricioanciaes/fc2json/main/snes9x_roms.json"
                .into(),
            enabled: true,
            default_console: Some("snes".into()),
        },
        JsonFeedEntry {
            name: "FC2 JSON — Dreamcast / Flycast (fabricioanciaes/fc2json)".into(),
            url: "https://raw.githubusercontent.com/fabricioanciaes/fc2json/main/flycast_roms.json"
                .into(),
            enabled: true,
            default_console: Some("dreamcast".into()),
        },
        JsonFeedEntry {
            name: "FC2 JSON — Dreamcast / NullDC (fabricioanciaes/fc2json)".into(),
            url: "https://raw.githubusercontent.com/fabricioanciaes/fc2json/main/nulldc_roms.json"
                .into(),
            enabled: true,
            default_console: Some("dreamcast".into()),
        },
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub general: GeneralConfig,
    pub paths: PathsConfig,
    pub sources: SourcesConfig,
    pub metadata: MetadataConfig,
    pub downloads: DownloadsConfig,
    pub emulators: BTreeMap<String, EmulatorConfig>,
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
        let clamped_retries = self.downloads.max_retries.clamp(1, 5);
        if self.downloads.max_retries != clamped_retries {
            self.downloads.max_retries = clamped_retries;
            changed = true;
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
    }
}
