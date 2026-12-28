use serde::{Deserialize, Serialize};

/// Representa un juego / ROM en el catálogo local o remoto.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RomEntry {
    pub id: String,
    pub title: String,
    pub clean_title: String,
    pub console: String,
    pub region: Option<String>,
    pub language: Option<String>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub developer: Option<String>,
    pub description: Option<String>,
    pub source: String,
    pub source_id: Option<String>,
    pub file_name: String,
    pub file_size: i64,
    pub download_url: Option<String>,
    pub torrent_path: Option<String>,
    pub torrent_file_index: Option<i32>,
    pub local_path: Option<String>,
    pub crc32: Option<String>,
    pub md5: Option<String>,
    pub sha1: Option<String>,
    pub dat_verified: bool,
    pub dat_name: Option<String>,
    pub dat_official_name: Option<String>,
    pub boxart_url: Option<String>,
    pub boxart_local: Option<String>,
    pub screenshot_url: Option<String>,
    pub screenshot_local: Option<String>,
    pub is_favorite: bool,
    pub play_count: i32,
    pub last_played_at: Option<String>,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub game_key: String,
    #[serde(default)]
    pub available_regions: Vec<String>,
    #[serde(default)]
    pub sources_count: usize,
    #[serde(default)]
    pub disc_number: Option<u8>,
    #[serde(default)]
    pub disc_total: Option<u8>,
    #[serde(default)]
    pub disc_count: usize,
}

/// Opción específica de disco dentro de un juego multidisco (PS1, Dreamcast, PS2).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscOption {
    pub disc_number: u8,
    pub disc_total: Option<u8>,
    pub rom_id: String,
    pub file_name: String,
    pub file_size: i64,
    pub is_downloaded: bool,
    pub local_path: Option<String>,
    pub is_bonus: bool,
    pub fastest_source: String,
}

/// Opción específica de idioma disponible dentro de una variante regional.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanguageOption {
    pub code: String,
    pub label: String,
    pub rom_id: String,
    pub file_name: String,
    pub file_size: i64,
    pub is_downloaded: bool,
    pub fastest_source: String,
}

/// Variante regional agrupada dentro de una misma ficha de juego.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegionVariant {
    pub region: String,
    pub primary_rom_id: String,
    pub file_name: String,
    pub file_size: i64,
    pub language: Option<String>,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub language_options: Vec<LanguageOption>,
    #[serde(default)]
    pub discs: Vec<DiscOption>,
    #[serde(default)]
    pub disc_count: usize,
    #[serde(default)]
    pub m3u_path: Option<String>,
    pub is_downloaded: bool,
    pub dat_verified: bool,
    pub sources_count: usize,
    pub fastest_source: String,
}

/// Resultado paginado del buscador (sin tope artificial de 60 resultados).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PagedRomResults {
    pub items: Vec<RomEntry>,
    pub total: usize,
    pub page: usize,
    pub page_size: usize,
    pub total_pages: usize,
}

/// Estado de una descarga en la cola persistente.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadTask {
    pub id: String,
    pub rom_id: String,
    pub title: String,
    pub console: String,
    pub source: String,
    pub url: String,
    pub file_name: String,
    pub total_bytes: i64,
    pub downloaded_bytes: i64,
    pub progress_pct: f64,
    pub speed_bps: u64,
    pub eta_seconds: Option<u64>,
    pub status: String,
    pub retries: i32,
    pub error_message: Option<String>,
    pub boxart_url: Option<String>,
    pub boxart_local: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Filtros para buscar ROMs en fuentes remotas y en la biblioteca local.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchQuery {
    pub text: String,
    pub console: Option<String>,
    pub region: Option<String>,
    pub language: Option<String>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub source: Option<String>,
    pub only_local: bool,
    pub only_favorites: bool,
    pub limit: Option<usize>,
    pub page: Option<usize>,
    pub page_size: Option<usize>,
    pub sort_by: Option<String>,
}

/// ROM remota devuelta por una implementación de `RomSource`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteRom {
    pub source: String,
    pub source_id: String,
    pub console: String,
    pub title: String,
    pub clean_title: String,
    pub file_name: String,
    pub file_size: i64,
    pub region: Option<String>,
    pub language: Option<String>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub download_url: Option<String>,
    pub torrent_path: Option<String>,
    pub torrent_file_index: Option<i32>,
    pub crc32: Option<String>,
    pub md5: Option<String>,
    pub sha1: Option<String>,
    pub boxart_url: Option<String>,
    pub screenshot_url: Option<String>,
}

/// Estado de salud de una fuente de descargas.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceHealth {
    pub id: String,
    pub name: String,
    pub available: bool,
    pub latency_ms: Option<u64>,
    pub message: String,
}

/// Fila/estante mostrado en la pantalla de inicio estilo Big Picture.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HomeShelf {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub console: Option<String>,
    pub accent_color: String,
    pub items: Vec<RomEntry>,
}

/// Resultado de verificación criptográfica y comparación con DAT.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationResult {
    pub rom_id: String,
    pub crc32: String,
    pub md5: String,
    pub sha1: String,
    pub inner_crc32: Option<String>,
    pub inner_md5: Option<String>,
    pub inner_sha1: Option<String>,
    pub verified: bool,
    pub dat_name: Option<String>,
    pub official_name: Option<String>,
    pub duplicate_of: Option<String>,
    pub final_path: Option<String>,
    pub message: String,
}

/// Resultado de sincronización de archivos DAT.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatSyncResult {
    pub console: String,
    pub source_url: String,
    pub entries_loaded: usize,
    pub success: bool,
    pub message: String,
}

/// Resultado del escáner de biblioteca local.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanResult {
    pub files_found: usize,
    pub imported: usize,
    pub verified: usize,
    pub duplicates: usize,
    pub errors: Vec<String>,
}

/// Resultado de importación manual de archivos/carpetas de ROMs locales.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportLocalResult {
    pub total_candidates: usize,
    pub imported: usize,
    pub skipped_existing: usize,
    pub verified: usize,
    pub duplicates: usize,
    pub failed: usize,
    pub imported_rom_ids: Vec<String>,
    pub errors: Vec<String>,
    pub message: String,
}

/// Save state detectado para una ROM.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveStateInfo {
    pub path: String,
    pub name: String,
    pub modified_at: String,
    pub size_bytes: u64,
}

/// Emulador detectado en el sistema.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedEmulator {
    pub id: String,
    pub name: String,
    pub command: String,
    pub installed: bool,
    pub install_type: String,
    pub consoles: Vec<String>,
}

/// Estadísticas rápidas de la biblioteca local.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryStats {
    pub total_indexed: i64,
    pub local_count: i64,
    pub verified_count: i64,
    pub favorites_count: i64,
    pub dat_entries_count: i64,
    pub active_downloads: i64,
}
