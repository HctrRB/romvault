use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::db::Database;

const SETTINGS_KEY: &str = "source_speed_stats";
const FAILURE_PENALTY_SECS: i64 = 300; // 5 minutos de penalización tras un fallo

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SourcePerf {
    /// Velocidad media exponencial observada en bytes/segundo.
    pub avg_speed_bps: u64,
    /// Latencia media de conexión en milisegundos.
    pub avg_latency_ms: u64,
    /// Total de descargas completadas con éxito.
    pub successes: u32,
    /// Total de fallos registrados.
    pub failures: u32,
    /// Marca temporal UNIX del último fallo (para penalización temporal).
    pub last_failure_ts: i64,
}

fn tracker_store() -> &'static RwLock<HashMap<String, SourcePerf>> {
    static STORE: OnceLock<RwLock<HashMap<String, SourcePerf>>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Prioridad base y velocidad estimada inicial por fuente cuando aún no hay métricas reales.
fn base_score_and_speed(source: &str) -> (i64, u64) {
    match source {
        "json_feeds" => (100, 6_000_000),
        "retrostic" => (94, 5_000_000),
        "vimm" => (88, 4_500_000),
        "archive_org" => (75, 3_000_000),
        "minerva" => (65, 2_500_000),
        "romsfun" => (42, 1_200_000),
        "wowroms" => (35, 1_000_000),
        "lolroms" => (25, 800_000),
        "local" => (120, 100_000_000),
        _ => (30, 1_000_000),
    }
}

/// Nombre amigable en español para mostrar en la interfaz de usuario.
pub fn friendly_source_name(source: &str) -> &'static str {
    match source {
        "json_feeds" => "CDN Rápido",
        "retrostic" => "Retrostic CDN",
        "vimm" => "Vimm's Lair",
        "archive_org" => "Archive.org",
        "minerva" => "Minerva / Myrient",
        "romsfun" => "RomsFun",
        "wowroms" => "WowROMs",
        "lolroms" => "LoLROMs",
        "local" => "Local",
        "retroarch_lpl" => "Playlist RetroArch",
        _ => "Automática",
    }
}

/// Rastreador global de velocidad y fiabilidad de fuentes con persistencia en `settings_kv`.
pub struct SourceSpeedTracker;

impl SourceSpeedTracker {
    /// Carga estadísticas persistidas desde SQLite a la memoria RAM.
    pub fn load_from_db(db: &Database) {
        let raw: Option<String> = db
            .with_conn(|conn| {
                conn.query_row(
                    "SELECT value FROM settings_kv WHERE key = ?1",
                    params![SETTINGS_KEY],
                    |r| r.get(0),
                )
                .optional()
                .map_err(Into::into)
            })
            .ok()
            .flatten();

        if let Some(json) = raw {
            if let Ok(parsed) = serde_json::from_str::<HashMap<String, SourcePerf>>(&json) {
                if let Ok(mut guard) = tracker_store().write() {
                    *guard = parsed;
                }
            }
        }
    }

    /// Persiste las estadísticas actuales en `settings_kv`.
    pub fn save_to_db(db: &Database) {
        let snapshot = tracker_store().read().ok().map(|g| g.clone());
        if let Some(map) = snapshot {
            if let Ok(json) = serde_json::to_string(&map) {
                let _ = db.with_conn(|conn| {
                    conn.execute(
                        "INSERT INTO settings_kv (key, value) VALUES (?1, ?2)
                         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                        params![SETTINGS_KEY, json],
                    )?;
                    Ok(())
                });
            }
        }
    }

    /// Registra una descarga exitosa actualizando medias exponenciales (EMA 70% histórico / 30% nuevo).
    pub fn record_success(db: &Database, source: &str, speed_bps: u64, latency_ms: u64) {
        if let Ok(mut guard) = tracker_store().write() {
            let entry = guard.entry(source.to_string()).or_default();
            if speed_bps > 0 {
                entry.avg_speed_bps = if entry.avg_speed_bps == 0 {
                    speed_bps
                } else {
                    ((entry.avg_speed_bps as f64) * 0.7 + (speed_bps as f64) * 0.3) as u64
                };
            }
            if latency_ms > 0 {
                entry.avg_latency_ms = if entry.avg_latency_ms == 0 {
                    latency_ms
                } else {
                    ((entry.avg_latency_ms as f64) * 0.7 + (latency_ms as f64) * 0.3) as u64
                };
            }
            entry.successes = entry.successes.saturating_add(1);
            // Un éxito limpia la penalización temporal por fallos previos
            entry.last_failure_ts = 0;
        }
        Self::save_to_db(db);
    }

    /// Registra un fallo en una fuente, aplicando una penalización temporal de 5 minutos.
    pub fn record_failure(db: &Database, source: &str) {
        let now_ts = Utc::now().timestamp();
        if let Ok(mut guard) = tracker_store().write() {
            let entry = guard.entry(source.to_string()).or_default();
            entry.failures = entry.failures.saturating_add(1);
            entry.last_failure_ts = now_ts;
        }
        Self::save_to_db(db);
    }

    /// Obtiene una copia del perfil de rendimiento registrado para una fuente.
    pub fn get_perf(source: &str) -> Option<SourcePerf> {
        tracker_store().read().ok()?.get(source).cloned()
    }

    /// Calcula la puntuación de un espejo candidato (mayor = se prueba antes).
    /// Tiene en cuenta:
    /// - Prioridad base y velocidad real medida (EMA)
    /// - Penalización temporal de 5 min si la fuente falló recientemente
    /// - Tipo de URL (directa HTTPS > `vimm://` > wrappers `wowroms://` / `webretro://`)
    /// - Compatibilidad WASM para PS1 sin BIOS (prioriza `.zip`/`.bin`/`.pbp` sobre `.chd`)
    pub fn score_candidate(
        source: &str,
        url: Option<&str>,
        console: &str,
        file_name: &str,
        has_ps1_bios: bool,
    ) -> i64 {
        let (base_score, base_speed) = base_score_and_speed(source);
        let perf = Self::get_perf(source);
        let mut score = base_score * 10;

        if let Some(p) = perf {
            let eff_speed = if p.avg_speed_bps > 0 {
                p.avg_speed_bps
            } else {
                base_speed
            };
            // Bonus por velocidad medida: hasta +400 pts (10 MB/s+)
            let speed_bonus = ((eff_speed / 250_000) as i64).min(400);
            score += speed_bonus;

            // Bonus ligero por latencia baja
            if p.avg_latency_ms > 0 && p.avg_latency_ms < 500 {
                score += ((500 - p.avg_latency_ms) / 25) as i64;
            }

            // Penalización temporal si falló en los últimos 5 minutos
            let now_ts = Utc::now().timestamp();
            if p.last_failure_ts > 0 && now_ts - p.last_failure_ts < FAILURE_PENALTY_SECS {
                score -= 600;
            }

            // Penalización proporcional a tasa de error histórica
            let total = p.successes + p.failures;
            if total >= 3 {
                let fail_ratio = p.failures as f64 / total as f64;
                score -= (fail_ratio * 200.0) as i64;
            }
        } else {
            score += ((base_speed / 250_000) as i64).min(240);
        }

        // Valorar tipo de enlace: directo HTTPS mejor que wrapper indirecto
        match url.unwrap_or("") {
            u if u.starts_with("https://") || u.starts_with("http://") => score += 120,
            u if u.starts_with("retrostic://") => score += 80,
            u if u.starts_with("vimm://") => score += 60,
            u if u.starts_with("wowroms://") || u.starts_with("webretro://") || u.starts_with("romsfun://") => score -= 350,
            "" => score -= 500,
            _ => {}
        }

        // En PS1 sin BIOS, el core `pcsx_rearmed` (HLE) funciona mejor con .zip/.bin/.cue/.pbp que con .chd
        if console == "ps1" && !has_ps1_bios {
            let low = file_name.to_lowercase();
            if low.ends_with(".zip")
                || low.ends_with(".bin")
                || low.ends_with(".cue")
                || low.ends_with(".pbp")
            {
                score += 180;
            } else if low.ends_with(".chd") {
                score -= 120;
            }
        }

        score
    }

    #[cfg(test)]
    pub fn reset_for_tests() {
        if let Ok(mut guard) = tracker_store().write() {
            guard.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puntua_directo_y_penaliza_fallos() {
        let db = Database::in_memory().unwrap();
        SourceSpeedTracker::reset_for_tests();

        let fast_https = SourceSpeedTracker::score_candidate(
            "json_feeds",
            Some("https://fightcade.download/snes/smw.zip"),
            "snes",
            "smw.zip",
            false,
        );
        let wrapper = SourceSpeedTracker::score_candidate(
            "wowroms",
            Some("wowroms://https://wowroms.com/en/roms/super-nintendo/smw/1.html"),
            "snes",
            "smw.zip",
            false,
        );
        assert!(fast_https > wrapper);

        // Penalizar json_feeds y confirmar que vimm lo supera temporalmente
        SourceSpeedTracker::record_failure(&db, "json_feeds");
        let penalized = SourceSpeedTracker::score_candidate(
            "json_feeds",
            Some("https://fightcade.download/snes/smw.zip"),
            "snes",
            "smw.zip",
            false,
        );
        let vimm_score = SourceSpeedTracker::score_candidate(
            "vimm",
            Some("vimm://vault/123"),
            "snes",
            "smw.zip",
            false,
        );
        assert!(vimm_score > penalized);

        // PS1 sin BIOS prioriza .zip sobre .chd
        let ps1_zip = SourceSpeedTracker::score_candidate(
            "archive_org",
            Some("https://archive.org/download/ps1/game.zip"),
            "ps1",
            "game.zip",
            false,
        );
        let ps1_chd = SourceSpeedTracker::score_candidate(
            "archive_org",
            Some("https://archive.org/download/ps1/game.chd"),
            "ps1",
            "game.chd",
            false,
        );
        assert!(ps1_zip > ps1_chd);
    }
}
