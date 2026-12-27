use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// Tipo de base DAT de preservación utilizada por cada consola.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DatType {
    NoIntro,
    Redump,
}

/// Metadatos estáticos de cada consola soportada por ROMVault.
#[derive(Debug, Clone, Serialize)]
pub struct ConsoleMeta {
    pub id: &'static str,
    pub short_name: &'static str,
    pub name: &'static str,
    pub manufacturer: &'static str,
    pub years: &'static str,
    pub accent_color: &'static str,
    pub extensions: &'static [&'static str],
    pub dat_type: DatType,
    pub dat_file_name: &'static str,
    pub screenscraper_id: u32,
    pub thegamesdb_id: u32,
    pub libretro_repo: &'static str,
    pub default_core: &'static str,
    pub recommended_emulator: &'static str,
    pub default_archive_collections: &'static [&'static str],
}

/// Las 9 consolas principales solicitadas con colecciones Archive.org verificadas (HTTP 200).
pub const CONSOLES: &[ConsoleMeta] = &[
    ConsoleMeta {
        id: "snes",
        short_name: "SNES",
        name: "Super Nintendo",
        manufacturer: "Nintendo",
        years: "1990–1998",
        accent_color: "#a78bfa",
        extensions: &[".sfc", ".smc", ".zip", ".7z"],
        dat_type: DatType::NoIntro,
        dat_file_name: "Nintendo - Super Nintendo Entertainment System",
        screenscraper_id: 4,
        thegamesdb_id: 6,
        libretro_repo: "Nintendo_-_Super_Nintendo_Entertainment_System",
        default_core: "snes9x_libretro.so",
        recommended_emulator: "retroarch",
        default_archive_collections: &["snesromsetcompleate", "MySnesRoms"],
    },
    ConsoleMeta {
        id: "n64",
        short_name: "N64",
        name: "Nintendo 64",
        manufacturer: "Nintendo",
        years: "1996–2002",
        accent_color: "#f59e0b",
        extensions: &[".z64", ".n64", ".v64", ".zip", ".7z"],
        dat_type: DatType::NoIntro,
        dat_file_name: "Nintendo - Nintendo 64",
        screenscraper_id: 14,
        thegamesdb_id: 3,
        libretro_repo: "Nintendo_-_Nintendo_64",
        default_core: "mupen64plus_next_libretro.so",
        recommended_emulator: "retroarch",
        default_archive_collections: &["N64ROMsPACK", "Nintendo64Roms"],
    },
    ConsoleMeta {
        id: "gba",
        short_name: "GBA",
        name: "Game Boy Advance",
        manufacturer: "Nintendo",
        years: "2001–2008",
        accent_color: "#818cf8",
        extensions: &[".gba", ".zip", ".7z"],
        dat_type: DatType::NoIntro,
        dat_file_name: "Nintendo - Game Boy Advance",
        screenscraper_id: 12,
        thegamesdb_id: 5,
        libretro_repo: "Nintendo_-_Game_Boy_Advance",
        default_core: "mgba_libretro.so",
        recommended_emulator: "retroarch",
        default_archive_collections: &["gba-vs-recommended-games", "roms_gba"],
    },
    ConsoleMeta {
        id: "ps1",
        short_name: "PS1",
        name: "PlayStation",
        manufacturer: "Sony",
        years: "1994–2006",
        accent_color: "#60a5fa",
        extensions: &[".chd", ".cue", ".bin", ".pbp", ".iso", ".zip", ".7z"],
        dat_type: DatType::Redump,
        dat_file_name: "Sony - PlayStation",
        screenscraper_id: 57,
        thegamesdb_id: 10,
        libretro_repo: "Sony_-_PlayStation",
        default_core: "swanstation_libretro.so",
        recommended_emulator: "duckstation",
        default_archive_collections: &["Redump.orgSonyPlayStation-NTSC-U-S", "ps1lollo"],
    },
    ConsoleMeta {
        id: "ps2",
        short_name: "PS2",
        name: "PlayStation 2",
        manufacturer: "Sony",
        years: "2000–2013",
        accent_color: "#38bdf8",
        extensions: &[".iso", ".chd", ".bin", ".gz", ".zip", ".7z"],
        dat_type: DatType::Redump,
        dat_file_name: "Sony - PlayStation 2",
        screenscraper_id: 58,
        thegamesdb_id: 11,
        libretro_repo: "Sony_-_PlayStation_2",
        default_core: "pcsx2_libretro.so",
        recommended_emulator: "pcsx2",
        default_archive_collections: &["playstation2_essentials", "playstation2_essentials_part2"],
    },
    ConsoleMeta {
        id: "dreamcast",
        short_name: "DC",
        name: "Dreamcast",
        manufacturer: "Sega",
        years: "1998–2001",
        accent_color: "#fb923c",
        extensions: &[".chd", ".cdi", ".gdi", ".zip", ".7z"],
        dat_type: DatType::Redump,
        dat_file_name: "Sega - Dreamcast",
        screenscraper_id: 23,
        thegamesdb_id: 16,
        libretro_repo: "Sega_-_Dreamcast",
        default_core: "flycast_libretro.so",
        recommended_emulator: "retroarch",
        default_archive_collections: &["ef_SEGA_GDI_USA", "DreamcastSelfBoot", "RedumpSegaDreamcast20160613"],
    },
    ConsoleMeta {
        id: "ds",
        short_name: "NDS",
        name: "Nintendo DS",
        manufacturer: "Nintendo",
        years: "2004–2013",
        accent_color: "#22d3ee",
        extensions: &[".nds", ".zip", ".7z"],
        dat_type: DatType::NoIntro,
        dat_file_name: "Nintendo - Nintendo DS",
        screenscraper_id: 15,
        thegamesdb_id: 8,
        libretro_repo: "Nintendo_-_Nintendo_DS",
        default_core: "melonds_libretro.so",
        recommended_emulator: "retroarch",
        default_archive_collections: &["pack-roms-nintendo-ds-eu-usa-jap-rabbits-games", "nds_apfix", "6108-pokemon-version-blanche-2-f-frie-nds"],
    },
    ConsoleMeta {
        id: "3ds",
        short_name: "3DS",
        name: "Nintendo 3DS",
        manufacturer: "Nintendo",
        years: "2011–2020",
        accent_color: "#f43f5e",
        extensions: &[".3ds", ".cci", ".cia", ".zip", ".7z"],
        dat_type: DatType::NoIntro,
        dat_file_name: "Nintendo - Nintendo 3DS (Decrypted)",
        screenscraper_id: 17,
        thegamesdb_id: 4912,
        libretro_repo: "Nintendo_-_Nintendo_3DS",
        default_core: "citra_libretro.so",
        recommended_emulator: "azahar",
        default_archive_collections: &["N3DSEU-Arquivista", "3DS-Redump-2024-Individual-Games-Part1", "3ds-cia-undatted-encrypted"],
    },
    ConsoleMeta {
        id: "gbc",
        short_name: "GBC",
        name: "Game Boy Color",
        manufacturer: "Nintendo",
        years: "1998–2003",
        accent_color: "#c084fc",
        extensions: &[".gbc", ".zip", ".7z"],
        dat_type: DatType::NoIntro,
        dat_file_name: "Nintendo - Game Boy Color",
        screenscraper_id: 10,
        thegamesdb_id: 41,
        libretro_repo: "Nintendo_-_Game_Boy_Color",
        default_core: "gambatte_libretro.so",
        recommended_emulator: "retroarch",
        default_archive_collections: &["No-Intro_GBC", "gbc-roms"],
    },
    ConsoleMeta {
        id: "gb",
        short_name: "GB",
        name: "Game Boy",
        manufacturer: "Nintendo",
        years: "1989–2003",
        accent_color: "#4ade80",
        extensions: &[".gb", ".zip", ".7z"],
        dat_type: DatType::NoIntro,
        dat_file_name: "Nintendo - Game Boy",
        screenscraper_id: 9,
        thegamesdb_id: 4,
        libretro_repo: "Nintendo_-_Game_Boy",
        default_core: "gambatte_libretro.so",
        recommended_emulator: "retroarch",
        default_archive_collections: &["gb-vs-recommended-games", "dragon-battle-world-demo-aftermarket-unl"],
    },
];

pub fn all_consoles() -> &'static [ConsoleMeta] {
    CONSOLES
}

pub fn get_console(id: &str) -> Option<&'static ConsoleMeta> {
    let low = id.trim().to_lowercase();
    CONSOLES.iter().find(|c| c.id == low)
}

pub fn detect_console_from_extension(ext: &str) -> Option<&'static str> {
    let low = ext.trim_start_matches('.').to_lowercase();
    match low.as_str() {
        "sfc" | "smc" => Some("snes"),
        "z64" | "n64" | "v64" => Some("n64"),
        "gba" => Some("gba"),
        "gb" => Some("gb"),
        "gbc" => Some("gbc"),
        "nds" => Some("ds"),
        "3ds" | "cci" | "cia" => Some("3ds"),
        "cdi" | "gdi" => Some("dreamcast"),
        "pbp" => Some("ps1"),
        _ => None,
    }
}

/// Información estructurada extraída del nombre de archivo estilo No-Intro / Redump.
#[derive(Debug, Clone)]
pub struct ParsedRomName {
    pub clean_title: String,
    pub region: Option<String>,
    pub language: Option<String>,
    pub year: Option<i32>,
}

/// Parsea nombres tipo `Super Mario World (USA, Europe) (En,Fr,Es) (Rev 1).sfc`.
pub fn parse_rom_filename(file_name: &str) -> ParsedRomName {
    static RE_PARENS: OnceLock<Regex> = OnceLock::new();
    static RE_BRACKETS: OnceLock<Regex> = OnceLock::new();
    static RE_YEAR: OnceLock<Regex> = OnceLock::new();

    let re_parens = RE_PARENS.get_or_init(|| Regex::new(r"\(([^)]+)\)").unwrap());
    let re_brackets = RE_BRACKETS.get_or_init(|| Regex::new(r"\[[^\]]+\]").unwrap());
    let re_year = RE_YEAR.get_or_init(|| Regex::new(r"\b(19[89]\d|20[0-2]\d)\b").unwrap());

    // Quitar ruta y extensión
    let base = file_name.rsplit('/').next().unwrap_or(file_name);
    let stem = match base.rsplit_once('.') {
        Some((s, ext)) if ext.len() <= 5 && !ext.contains(' ') => s,
        _ => base,
    };

    let mut region = None;
    let mut language = None;
    let mut year = None;

    for cap in re_parens.captures_iter(stem) {
        let token = cap[1].trim();
        let low = token.to_lowercase();

        if region.is_none() {
            let mapped = match low.as_str() {
                "u" | "usa" => Some("USA"),
                "e" | "eur" | "europe" => Some("Europe"),
                "j" | "jp" | "jpn" | "japan" => Some("Japan"),
                "w" | "world" => Some("World"),
                "s" | "es" | "spain" => Some("Spain"),
                "f" | "fr" | "france" => Some("France"),
                "g" | "de" | "germany" => Some("Germany"),
                "i" | "it" | "italy" => Some("Italy"),
                _ if low.contains("usa") && low.contains("europe") => Some("USA, Europe"),
                _ if low.contains("usa") => Some("USA"),
                _ if low.contains("europe") => Some("Europe"),
                _ if low.contains("japan") => Some("Japan"),
                _ if low.contains("world") => Some("World"),
                _ if low.contains("spain") => Some("Spain"),
                _ => None,
            };
            if let Some(m) = mapped {
                region = Some(m.to_string());
                continue;
            }
        }

        if language.is_none()
            && (low.starts_with("en")
                || low.starts_with("es")
                || low.starts_with("fr")
                || low.starts_with("de")
                || low.starts_with("it")
                || low.starts_with("ja")
                || low.starts_with("multi"))
        {
            language = Some(token.to_string());
            continue;
        }

        if year.is_none() {
            if let Some(yc) = re_year.captures(token) {
                year = yc[1].parse::<i32>().ok();
            }
        }
    }

    let without_parens = re_parens.replace_all(stem, " ");
    let without_brackets = re_brackets.replace_all(&without_parens, " ");
    let clean_title = without_brackets
        .replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches('-')
        .trim()
        .to_string();

    ParsedRomName {
        clean_title: if clean_title.is_empty() {
            stem.to_string()
        } else {
            clean_title
        },
        region,
        language,
        year,
    }
}

/// Sanitiza nombres según la convención de `libretro-thumbnails`.
pub fn sanitize_libretro_name(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '&' | '*' | '/' | ':' | '`' | '<' | '>' | '?' | '\\' | '|' | '"' => '_',
            _ => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_nombre_nointro_completo() {
        let p = parse_rom_filename("Chrono Trigger (USA) (En,Es) (Rev 1).sfc");
        assert_eq!(p.clean_title, "Chrono Trigger");
        assert_eq!(p.region.as_deref(), Some("USA"));
        assert_eq!(p.language.as_deref(), Some("En,Es"));
    }

    #[test]
    fn parsea_nombre_archive_abreviado() {
        let p = parse_rom_filename("3 Ninjas Kick Back (U).zip");
        assert_eq!(p.clean_title, "3 Ninjas Kick Back");
        assert_eq!(p.region.as_deref(), Some("USA"));
    }

    #[test]
    fn sanitiza_libretro_correctamente() {
        assert_eq!(
            sanitize_libretro_name("Contra III: The Alien Wars (USA)"),
            "Contra III_ The Alien Wars (USA)"
        );
    }

    #[test]
    fn incluye_las_10_consolas_obligatorias() {
        for cid in ["snes", "n64", "gba", "ps1", "ps2", "dreamcast", "ds", "3ds", "gbc", "gb"] {
            assert!(get_console(cid).is_some(), "Falta consola {cid}");
        }
    }
}
