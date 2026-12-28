import { invoke, convertFileSrc } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

export interface ConsoleMeta {
	id: string;
	short_name: string;
	name: string;
	manufacturer: string;
	years: string;
	accent_color: string;
	extensions: string[];
	dat_type: 'NoIntro' | 'Redump';
	dat_file_name: string;
	screenscraper_id: number;
	thegamesdb_id: number;
	libretro_repo: string;
	default_core: string;
	recommended_emulator: string;
	default_archive_collections: string[];
}

export interface RomEntry {
	id: string;
	title: string;
	clean_title: string;
	console: string;
	region: string | null;
	language: string | null;
	year: number | null;
	genre: string | null;
	developer: string | null;
	description: string | null;
	source: string;
	source_id: string | null;
	file_name: string;
	file_size: number;
	download_url: string | null;
	torrent_path: string | null;
	torrent_file_index: number | null;
	local_path: string | null;
	crc32: string | null;
	md5: string | null;
	sha1: string | null;
	dat_verified: boolean;
	dat_name: string | null;
	dat_official_name: string | null;
	boxart_url: string | null;
	boxart_local: string | null;
	screenshot_url: string | null;
	screenshot_local: string | null;
	is_favorite: boolean;
	play_count: number;
	last_played_at: string | null;
	status: string;
	created_at: string;
	updated_at: string;
	game_key?: string;
	available_regions?: string[];
	sources_count?: number;
	disc_number?: number | null;
	disc_total?: number | null;
	disc_count?: number;
}

export interface DiscOption {
	disc_number: number;
	disc_total: number | null;
	rom_id: string;
	file_name: string;
	file_size: number;
	is_downloaded: boolean;
	local_path: string | null;
	is_bonus: boolean;
	fastest_source: string;
}

export interface LanguageOption {
	code: string;
	label: string;
	rom_id: string;
	file_name: string;
	file_size: number;
	is_downloaded: boolean;
	fastest_source: string;
}

export interface RegionVariant {
	region: string;
	primary_rom_id: string;
	file_name: string;
	file_size: number;
	language: string | null;
	languages: string[];
	language_options: LanguageOption[];
	discs?: DiscOption[];
	disc_count?: number;
	m3u_path?: string | null;
	is_downloaded: boolean;
	dat_verified: boolean;
	sources_count: number;
	fastest_source: string;
}

export interface PagedRomResults {
	items: RomEntry[];
	total: number;
	page: number;
	page_size: number;
	total_pages: number;
}

export interface DownloadTask {
	id: string;
	rom_id: string;
	title: string;
	console: string;
	source: string;
	url: string;
	file_name: string;
	total_bytes: number;
	downloaded_bytes: number;
	progress_pct: number;
	speed_bps: number;
	eta_seconds: number | null;
	status: string;
	retries: number;
	error_message: string | null;
	boxart_url: string | null;
	boxart_local: string | null;
	created_at: string;
	updated_at: string;
}

export interface HomeShelf {
	id: string;
	title: string;
	subtitle: string | null;
	console: string | null;
	accent_color: string;
	items: RomEntry[];
}

export interface SearchQuery {
	text: string;
	console?: string | null;
	region?: string | null;
	language?: string | null;
	year?: number | null;
	genre?: string | null;
	source?: string | null;
	only_local?: boolean;
	only_favorites?: boolean;
	limit?: number;
	page?: number;
	page_size?: number;
	sort_by?: string;
}

export interface LibraryStats {
	total_indexed: number;
	local_count: number;
	verified_count: number;
	favorites_count: number;
	dat_entries_count: number;
	active_downloads: number;
}

export interface VerificationResult {
	rom_id: string;
	crc32: string;
	md5: string;
	sha1: string;
	inner_crc32: string | null;
	inner_md5: string | null;
	inner_sha1: string | null;
	verified: boolean;
	dat_name: string | null;
	official_name: string | null;
	duplicate_of: string | null;
	final_path: string | null;
	message: string;
}

export interface DatSyncResult {
	console: string;
	source_url: string;
	entries_loaded: number;
	success: boolean;
	message: string;
}

export interface ScanResult {
	files_found: number;
	imported: number;
	verified: number;
	duplicates: number;
	errors: string[];
}

export interface ImportLocalResult {
	total_candidates: number;
	imported: number;
	skipped_existing: number;
	verified: number;
	duplicates: number;
	failed: number;
	imported_rom_ids: string[];
	errors: string[];
	message: string;
}

export interface SaveStateInfo {
	path: string;
	name: string;
	modified_at: string;
	size_bytes: number;
}

export type DisplayMode = 'fit' | 'fill' | 'integer';
export type VideoFilter = 'smooth' | 'sharp' | 'crt';

export interface PlayerInfo {
	rom_id: string;
	console: string;
	supported_in_app: boolean;
	engine_type: 'wasm' | 'native' | 'external';
	player_url: string;
	core_name: string;
	engine_label: string;
	core_installed: boolean;
	is_downloaded: boolean;
	needs_bios_warning?: string | null;
	display_mode?: DisplayMode;
	video_filter?: VideoFilter;
	volume?: number;
}

export interface NativeSessionStatus {
	running: boolean;
	rom_id: string | null;
	console: string | null;
	core_id: string | null;
	message: string;
}

export interface NativePlayerEvent {
	rom_id?: string;
	event: string;
	message: string;
	index?: number;
	total?: number;
}

export interface MyListData {
	continue_playing: RomEntry[];
	favorites: RomEntry[];
	downloaded: RomEntry[];
}

export interface DetectedEmulator {
	id: string;
	name: string;
	command: string;
	installed: boolean;
	install_type: string;
	consoles: string[];
}

export interface EmuDeckApplyResult {
	files_written: string[];
	directories_created: string[];
	flatpak_overrides_applied: string[];
	emulators_configured: number;
	message: string;
}

export interface CoreDownloadResult {
	downloaded: string[];
	failed: string[];
	target_dirs: string[];
	message: string;
}

export interface SourceHealth {
	id: string;
	name: string;
	available: boolean;
	latency_ms: number | null;
	message: string;
}

export interface JsonFeedEntry {
	name: string;
	url: string;
	enabled: boolean;
	default_console: string | null;
}

export interface JsonFeedTestResult {
	url: string;
	format: string;
	valid_entries: number;
	blocked_entries: number;
	sample_titles: string[];
	message: string;
}

export interface EmulatorConfig {
	name: string;
	command: string;
	args: string[];
	supports_save_states: boolean;
}

export interface EmulationPresetMeta {
	id: string;
	name: string;
	badge: string;
	description: string;
	highlights: string[];
}

export interface ConsoleEmulationOverride {
	resolution_scale?: number | null;
	aspect_ratio?: string | null;
	display_mode?: DisplayMode | null;
	video_filter?: VideoFilter | null;
	screen_layout?: string | null;
	color_correction?: boolean | null;
	audio_quality?: string | null;
	language?: string | null;
	custom_options?: Record<string, string>;
}

export interface EmulationConfig {
	preset: string;
	display_mode: DisplayMode;
	video_filter: VideoFilter;
	volume: number;
	per_console: Record<string, ConsoleEmulationOverride>;
}

export const WASM_CONSOLES = ['snes', 'n64', 'gba', 'gb', 'gbc', 'ds', 'ps1'];
export const NATIVE_GL_CONSOLES = ['dreamcast', 'ps2', '3ds'];
export const INTEGRATED_CONSOLES = [
	'snes',
	'n64',
	'gba',
	'gb',
	'gbc',
	'ds',
	'ps1',
	'dreamcast',
	'ps2',
	'3ds'
];

let cachedPlayerPort = 0;

export async function initMediaBaseUrl(): Promise<void> {
	try {
		const p = await invoke<number>('get_player_port');
		if (p > 0) cachedPlayerPort = p;
	} catch {
		// fuera de Tauri
	}
}

export interface BoxartRepairResult {
	checked: number;
	updated: number;
	still_missing: number;
	message: string;
}

export interface PlaylistSyncResult {
	files_written: string[];
	total_items: number;
	message: string;
}

export interface BiosStatusEntry {
	console: string;
	console_name: string;
	required: boolean;
	status: 'ready_bios' | 'ready_hle' | 'missing_proprietary';
	installed_files: string[];
	expected_files: string[];
	source_label: string;
	notes: string;
}

export interface PreloadStatus {
	running: boolean;
	done: boolean;
	completed_steps: number;
	total_steps: number;
	indexed_roms: number;
	message: string;
}

export interface StorageSummary {
	roms_bytes: number;
	downloads_temp_bytes: number;
	media_bytes: number;
	ejs_cache_bytes: number;
	bios_bytes: number;
	db_bytes: number;
	orphan_parts_count: number;
	missing_local_roms: number;
}

export interface StorageCleanupResult {
	freed_bytes: number;
	orphan_parts_removed: number;
	stale_paths_cleaned: number;
	expired_caches_removed: number;
	message: string;
}

export interface BiosInstallResult {
	installed: string[];
	already_present: string[];
	failed: string[];
	message: string;
}

export interface AppConfig {
	general: {
		fullscreen: boolean;
		language: string;
		emulatorjs_data_url: string;
	};
	paths: {
		roms_dir: string;
		downloads_dir: string;
		media_dir: string;
		dats_dir: string;
		db_path: string;
	};
	sources: {
		enable_archive_org: boolean;
		enable_retrostic: boolean;
		enable_romsfun: boolean;
		enable_vimm: boolean;
		enable_wowroms: boolean;
		enable_minerva: boolean;
		enable_lolroms: boolean;
		wayback_fallback: boolean;
		minerva_base_url: string;
		lolroms_base_url: string;
		archive_org_collections: Record<string, string[]>;
		json_feeds: JsonFeedEntry[];
	};
	metadata: {
		screenscraper_dev_id: string;
		screenscraper_dev_password: string;
		screenscraper_user_id: string;
		screenscraper_user_password: string;
		thegamesdb_api_key: string;
		retroapi_url: string;
		use_libretro_thumbnails: boolean;
		igdb_client_id: string;
		igdb_client_secret: string;
		use_openvgdb: boolean;
	};
	downloads: {
		max_concurrent: number;
		max_retries: number;
		aria2_path: string;
		verify_after_download: boolean;
		auto_rename: boolean;
		auto_organize: boolean;
	};
	emulators: Record<string, EmulatorConfig>;
	emulation: EmulationConfig;
}

/** Convierte una ruta local en URL HTTP del PlayerServer embebido (evita bloqueos de `.local` en Tauri assetProtocol). */
export function resolveMediaSrc(localPath: string | null | undefined, remoteUrl: string | null | undefined): string | null {
	if (localPath && localPath.length > 0) {
		const marker = '/romvault/media/';
		const idx = localPath.indexOf(marker);
		if (idx >= 0 && cachedPlayerPort > 0) {
			const rel = localPath.slice(idx + marker.length);
			const encoded = rel
				.split('/')
				.map((seg) => encodeURIComponent(seg))
				.join('/');
			return `http://127.0.0.1:${cachedPlayerPort}/media/${encoded}`;
		}
		try {
			return convertFileSrc(localPath);
		} catch {
			// Fallback al remoto si no estamos en Tauri webview
		}
	}
	return remoteUrl || null;
}

export function formatBytes(bytes: number): string {
	if (!bytes || bytes <= 0) return '—';
	const units = ['B', 'KB', 'MB', 'GB', 'TB'];
	const i = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
	const val = bytes / Math.pow(1024, i);
	return `${val >= 100 || i === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[i]}`;
}

export function formatSpeed(bps: number): string {
	if (!bps || bps <= 0) return '0 B/s';
	return `${formatBytes(bps)}/s`;
}

export function formatEta(seconds: number | null | undefined): string {
	if (seconds == null || seconds <= 0) return '—';
	if (seconds < 60) return `${seconds}s`;
	const m = Math.floor(seconds / 60);
	const s = seconds % 60;
	if (m < 60) return `${m}m ${s}s`;
	const h = Math.floor(m / 60);
	return `${h}h ${m % 60}m`;
}

export const api = {
	getConsoles: () => invoke<ConsoleMeta[]>('get_consoles'),
	getStats: () => invoke<LibraryStats>('get_stats'),
	getConfig: () => invoke<AppConfig>('get_config'),
	getEmulationPresets: () => invoke<EmulationPresetMeta[]>('get_emulation_presets'),
	getEffectiveCoreOptions: (consoleId: string, previewConfig?: EmulationConfig) =>
		invoke<Record<string, string>>('get_effective_core_options', {
			console: consoleId,
			previewConfig: previewConfig ?? null
		}),
	saveConfig: (newConfig: AppConfig) => invoke<string>('save_config', { newConfig }),
	getHomeShelves: () => invoke<HomeShelf[]>('get_home_shelves'),
	browseConsoleRoms: (consoleId: string, limit?: number) =>
		invoke<RomEntry[]>('browse_console_roms', { console: consoleId, limit }),
	searchLocalRoms: (query: SearchQuery) => invoke<RomEntry[]>('search_local_roms', { query }),
	searchLocalRomsPaged: (query: SearchQuery) =>
		invoke<PagedRomResults>('search_local_roms_paged', { query }),
	searchRoms: (query: SearchQuery) => invoke<RomEntry[]>('search_roms', { query }),
	searchRomsPaged: (query: SearchQuery) => invoke<PagedRomResults>('search_roms_paged', { query }),
	getPreloadStatus: () => invoke<PreloadStatus>('get_preload_status'),
	getRomDetail: (romId: string) => invoke<RomEntry>('get_rom_detail', { romId }),
	getGameVariants: (romId: string) => invoke<RegionVariant[]>('get_game_variants', { romId }),
	getRomDiscs: (romId: string) => invoke<DiscOption[]>('get_rom_discs', { romId }),
	enqueueAllDiscs: (romId: string) => invoke<DownloadTask[]>('enqueue_all_discs', { romId }),
	toggleFavorite: (romId: string) => invoke<boolean>('toggle_favorite', { romId }),
	deleteLocalRom: (romId: string) => invoke<string>('delete_local_rom', { romId }),
	enqueueDownload: (romId: string) => invoke<DownloadTask>('enqueue_download', { romId }),
	getDownloads: () => invoke<DownloadTask[]>('get_downloads'),
	pauseDownload: (downloadId: string) => invoke<void>('pause_download', { downloadId }),
	resumeDownload: (downloadId: string) => invoke<DownloadTask>('resume_download', { downloadId }),
	cancelDownload: (downloadId: string) => invoke<void>('cancel_download', { downloadId }),
	retryDownload: (downloadId: string) => invoke<DownloadTask>('retry_download', { downloadId }),
	clearDownloads: () => invoke<number>('clear_downloads'),
	verifyRom: (romId: string) => invoke<VerificationResult>('verify_rom', { romId }),
	syncDats: (consoleId?: string | null) => invoke<DatSyncResult[]>('sync_dats', { console: consoleId ?? null }),
	importDatFile: (consoleId: string, filePath: string) =>
		invoke<number>('import_dat_file', { console: consoleId, filePath }),
	scanLibrary: () => invoke<ScanResult>('scan_library'),
	importLocalRoms: (paths: string[], consoleOverride?: string | null, copyToLibrary = true) =>
		invoke<ImportLocalResult>('import_local_roms', {
			paths,
			consoleOverride: consoleOverride ?? null,
			copyToLibrary
		}),
	fetchRomMetadata: (romId: string) => invoke<RomEntry>('fetch_rom_metadata', { romId }),
	resolveRomCover: (romId: string) => invoke<RomEntry>('resolve_rom_cover', { romId }),
	repairBoxarts: () => invoke<BoxartRepairResult>('repair_boxarts'),
	syncOpenVgdb: () => invoke<string>('sync_openvgdb'),
	exportRetroArchPlaylists: () => invoke<PlaylistSyncResult>('export_retroarch_playlists'),
	importRetroArchPlaylist: (filePath: string) =>
		invoke<number>('import_retroarch_playlist', { filePath }),
	launchRom: (romId: string, saveState?: string | null) =>
		invoke<string>('launch_rom', { romId, saveState: saveState ?? null }),
	listSaveStates: (romId: string) => invoke<SaveStateInfo[]>('list_save_states', { romId }),
	detectEmulators: () => invoke<DetectedEmulator[]>('detect_emulators'),
	applyEmuDeckProfile: () => invoke<EmuDeckApplyResult>('apply_emudeck_profile'),
	downloadRetroArchCores: () => invoke<CoreDownloadResult>('download_retroarch_cores'),
	installEmulatorFlatpak: (appId: string) => invoke<string>('install_emulator_flatpak', { appId }),
	getPlayerPort: () => invoke<number>('get_player_port'),
	precacheWasmCores: () => invoke<string>('precache_wasm_cores'),
	startNativePlayer: (romId: string, saveState?: string | null, fullscreen?: boolean) =>
		invoke<NativeSessionStatus>('start_native_player', {
			romId,
			saveState: saveState ?? null,
			fullscreen: fullscreen ?? null
		}),
	stopNativePlayer: () => invoke<string>('stop_native_player'),
	nativePlayerCommand: (command: string) =>
		invoke<string>('native_player_command', { command }),
	getNativePlayerStatus: () => invoke<NativeSessionStatus>('get_native_player_status'),
	onNativePlayerEvent: (cb: (ev: NativePlayerEvent) => void): Promise<UnlistenFn> =>
		listen<NativePlayerEvent>('native-player-event', (e) => cb(e.payload)),
	getBiosStatus: () => invoke<BiosStatusEntry[]>('get_bios_status'),
	installOpenSourceBios: () => invoke<BiosInstallResult>('install_open_source_bios'),
	getStorageSummary: () => invoke<StorageSummary>('get_storage_summary'),
	cleanupStorage: () => invoke<StorageCleanupResult>('cleanup_storage'),
	getPlayerInfo: (romId: string) => invoke<PlayerInfo>('get_player_info', { romId }),
	getMyList: () => invoke<MyListData>('get_my_list'),
	checkSourcesHealth: () => invoke<SourceHealth[]>('check_sources_health'),
	testJsonFeed: (url: string) => invoke<JsonFeedTestResult>('test_json_feed', { url }),
	importMinervaTorrent: (filePath: string) => invoke<string>('import_minerva_torrent', { filePath }),
	onDownloadEvent: (event: string, cb: (task: DownloadTask) => void): Promise<UnlistenFn> =>
		listen<DownloadTask>(event, (e) => cb(e.payload))
};
