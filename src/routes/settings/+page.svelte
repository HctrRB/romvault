<script lang="ts">
	import { onMount } from 'svelte';
	import Icon from '$lib/components/Icon.svelte';
	import {
		api,
		formatBytes,
		type AppConfig,
		type BiosStatusEntry,
		type DatSyncResult,
		type DetectedEmulator,
		type JsonFeedTestResult,
		type SourceHealth,
		type StorageSummary
	} from '$lib/stores/api';
	import { addToast, loadConsolesAndStats } from '$lib/stores/library.svelte';

	let cfg = $state<AppConfig | null>(null);
	let saving = $state(false);
	let syncing = $state(false);
	let scanning = $state(false);
	let emulators = $state<DetectedEmulator[]>([]);
	let health = $state<SourceHealth[]>([]);
	let datResults = $state<DatSyncResult[]>([]);
	let newFeedName = $state('');
	let newFeedUrl = $state('');
	let testingFeed = $state(false);
	let feedTestResult = $state<JsonFeedTestResult | null>(null);
	let applyingEmuDeck = $state(false);
	let downloadingCores = $state(false);
	let installingFlatpakId = $state<string | null>(null);
	let syncingOpenVgdb = $state(false);
	let precachingCores = $state(false);
	let repairingCovers = $state(false);
	let biosStatus = $state<BiosStatusEntry[]>([]);
	let installingBios = $state(false);
	let storage = $state<StorageSummary | null>(null);
	let cleaningStorage = $state(false);

	async function loadStorage() {
		try {
			storage = await api.getStorageSummary();
		} catch {
			storage = null;
		}
	}

	async function runCleanup() {
		cleaningStorage = true;
		try {
			const res = await api.cleanupStorage();
			await Promise.all([loadStorage(), loadConsolesAndStats()]);
			addToast(res.message, 'success');
		} catch (e) {
			addToast(`Error limpiando almacenamiento: ${e}`, 'error');
		} finally {
			cleaningStorage = false;
		}
	}

	async function loadBiosStatus() {
		try {
			biosStatus = await api.getBiosStatus();
		} catch {
			biosStatus = [];
		}
	}

	async function installOpenBios() {
		installingBios = true;
		try {
			const res = await api.installOpenSourceBios();
			await loadBiosStatus();
			addToast(res.message, res.failed.length === 0 ? 'success' : 'info');
		} catch (e) {
			addToast(`Error instalando BIOS open-source: ${e}`, 'error');
		} finally {
			installingBios = false;
		}
	}

	async function precacheWasm() {
		precachingCores = true;
		try {
			const msg = await api.precacheWasmCores();
			addToast(msg, 'success');
		} catch (e) {
			addToast(`Error pre-descargando cores WASM: ${e}`, 'error');
		} finally {
			precachingCores = false;
		}
	}
	let exportingLpl = $state(false);

	async function repairAllCovers() {
		repairingCovers = true;
		try {
			const res = await api.repairBoxarts();
			addToast(res.message, res.updated > 0 ? 'success' : 'info');
		} catch (e) {
			addToast(`Error reparando portadas: ${e}`, 'error');
		} finally {
			repairingCovers = false;
		}
	}
	let importingLpl = $state(false);
	let lplImportPath = $state('');

	async function syncOpenVgdbDb() {
		syncingOpenVgdb = true;
		try {
			const msg = await api.syncOpenVgdb();
			addToast(msg, 'success');
		} catch (e) {
			addToast(`Error sincronizando OpenVGDB: ${e}`, 'error');
		} finally {
			syncingOpenVgdb = false;
		}
	}

	async function exportLpl() {
		exportingLpl = true;
		try {
			const res = await api.exportRetroArchPlaylists();
			addToast(res.message, res.total_items > 0 ? 'success' : 'info');
		} catch (e) {
			addToast(`Error exportando playlists .lpl: ${e}`, 'error');
		} finally {
			exportingLpl = false;
		}
	}

	async function importLpl() {
		if (!lplImportPath.trim()) return;
		importingLpl = true;
		try {
			const count = await api.importRetroArchPlaylist(lplImportPath.trim());
			await loadConsolesAndStats();
			addToast(`Playlist importada: ${count} ROMs locales añadidas`, 'success');
			lplImportPath = '';
		} catch (e) {
			addToast(`Error importando playlist .lpl: ${e}`, 'error');
		} finally {
			importingLpl = false;
		}
	}

	const FLATPAK_MAP: Record<string, string> = {
		retroarch: 'org.libretro.RetroArch',
		duckstation: 'org.duckstation.DuckStation',
		pcsx2: 'net.pcsx2.PCSX2',
		azahar: 'org.azahar_emu.Azahar',
		ppsspp: 'org.ppsspp.PPSSPP',
		dolphin: 'org.DolphinEmu.dolphin-emu',
		rpcs3: 'net.rpcs3.RPCS3'
	};

	async function applyEmuDeck() {
		applyingEmuDeck = true;
		try {
			const res = await api.applyEmuDeckProfile();
			cfg = await api.getConfig();
			addToast(res.message, 'success');
		} catch (e) {
			addToast(`Error aplicando perfil EmuDeck: ${e}`, 'error');
		} finally {
			applyingEmuDeck = false;
		}
	}

	async function downloadCores() {
		downloadingCores = true;
		try {
			const res = await api.downloadRetroArchCores();
			addToast(res.message, res.failed.length === 0 ? 'success' : 'info');
		} catch (e) {
			addToast(`Error descargando cores: ${e}`, 'error');
		} finally {
			downloadingCores = false;
		}
	}

	async function installFlatpak(emuId: string) {
		const appId = FLATPAK_MAP[emuId];
		if (!appId) return;
		installingFlatpakId = emuId;
		try {
			const msg = await api.installEmulatorFlatpak(appId);
			emulators = await api.detectEmulators();
			addToast(msg, 'success');
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			installingFlatpakId = null;
		}
	}

	async function testFeed(url: string) {
		if (!url.trim()) return;
		testingFeed = true;
		feedTestResult = null;
		try {
			feedTestResult = await api.testJsonFeed(url.trim());
			addToast(feedTestResult.message, feedTestResult.valid_entries > 0 ? 'success' : 'info');
		} catch (e) {
			addToast(`Error validando JSON: ${e}`, 'error');
		} finally {
			testingFeed = false;
		}
	}

	function addJsonFeed() {
		if (!cfg || !newFeedUrl.trim()) return;
		cfg.sources.json_feeds.push({
			name: newFeedName.trim() || 'Feed JSON personalizado',
			url: newFeedUrl.trim(),
			enabled: true,
			default_console: null
		});
		newFeedName = '';
		newFeedUrl = '';
		addToast('Feed añadido. Pulsa "Guardar configuración" para persistirlo.', 'info');
	}

	function removeJsonFeed(idx: number) {
		if (!cfg) return;
		cfg.sources.json_feeds.splice(idx, 1);
	}

	let loadingHealth = $state(false);
	let loadingEmus = $state(false);

	async function refreshSourcesHealth() {
		loadingHealth = true;
		try {
			health = await api.checkSourcesHealth();
		} catch (e) {
			addToast(`Error comprobando fuentes: ${e}`, 'error');
		} finally {
			loadingHealth = false;
		}
	}

	onMount(async () => {
		try {
			cfg = await api.getConfig();
		} catch (e) {
			addToast(`Error cargando configuración: ${e}`, 'error');
		}
		// Cargar estado de emuladores y fuentes en segundo plano sin bloquear el render inicial
		loadingEmus = true;
		api.detectEmulators()
			.then((emu) => (emulators = emu))
			.catch(() => {})
			.finally(() => (loadingEmus = false));
		loadBiosStatus();
		loadStorage();
		refreshSourcesHealth();
	});

	async function save() {
		if (!cfg) return;
		saving = true;
		try {
			const msg = await api.saveConfig(cfg);
			addToast(msg, 'success');
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			saving = false;
		}
	}

	async function syncAllDats() {
		syncing = true;
		try {
			datResults = await api.syncDats(null);
			await loadConsolesAndStats();
			const okCount = datResults.filter((r) => r.success).length;
			addToast(`DATs sincronizados: ${okCount}/${datResults.length} consolas`, okCount > 0 ? 'success' : 'error');
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			syncing = false;
		}
	}

	async function scanLocal() {
		scanning = true;
		try {
			const res = await api.scanLibrary();
			await loadConsolesAndStats();
			addToast(`Escaneo listo: ${res.imported} importadas, ${res.verified} verificadas, ${res.duplicates} duplicados`, 'success');
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			scanning = false;
		}
	}
</script>

<div class="mx-auto flex max-w-5xl flex-col gap-8 px-6 pb-12 pt-24 lg:px-10">
	<div class="flex flex-wrap items-center justify-between gap-4">
		<div>
			<h1 class="text-3xl font-black tracking-tight text-white lg:text-4xl">Ajustes de ROMVault</h1>
			<p class="text-sm text-slate-400">Guardado en <code class="text-[#00d4ff]">~/.config/romvault/config.toml</code></p>
		</div>
		<button
			type="button"
			data-bp-focus="true"
			disabled={saving || !cfg}
			onclick={save}
			class="bp-focusable flex items-center gap-2 rounded-2xl bg-[#00d4ff] px-6 py-3 text-sm font-extrabold text-slate-950 shadow-lg shadow-[#00d4ff]/25 hover:bg-[#38bdf8] disabled:opacity-50"
		>
			<Icon name="check" size={18} />
			<span>{saving ? 'Guardando…' : 'Guardar configuración'}</span>
		</button>
	</div>

	{#if !cfg}
		<div class="py-12 text-center text-slate-400">Cargando configuración…</div>
	{:else}
		<!-- Estado de fuentes -->
		<section class="rounded-3xl border border-white/10 bg-[#16162b] p-6">
			<div class="mb-4 flex flex-wrap items-center justify-between gap-3">
				<h2 class="text-xl font-extrabold text-white">Estado de fuentes de ROMs</h2>
				<button
					type="button"
					disabled={loadingHealth}
					onclick={refreshSourcesHealth}
					class="flex items-center gap-1.5 rounded-xl border border-white/10 bg-white/10 px-3.5 py-1.5 text-xs font-bold text-white hover:bg-white/20 disabled:opacity-50"
				>
					<Icon name="refresh" size={14} />
					{loadingHealth ? 'Comprobando…' : 'Recomprobar fuentes'}
				</button>
			</div>
			<div class="grid gap-3 md:grid-cols-2 lg:grid-cols-4">
				{#if health.length === 0 && loadingHealth}
					<div class="col-span-full rounded-2xl border border-white/10 bg-[#101024] p-4 text-xs text-slate-400">
						Comprobando conectividad de las fuentes en segundo plano…
					</div>
				{:else}
					{#each health as s}
						<div class="rounded-2xl border border-white/10 bg-[#101024] p-4">
							<div class="flex items-center justify-between gap-2">
								<span class="text-sm font-bold text-white">{s.name}</span>
								<span class="h-2.5 w-2.5 rounded-full {s.available ? 'bg-emerald-400' : 'bg-rose-400'}"></span>
							</div>
							<p class="mt-2 text-xs text-slate-400">{s.message}</p>
							{#if s.latency_ms != null}
								<p class="mt-1 text-[11px] font-mono text-slate-500">{s.latency_ms} ms</p>
							{/if}
						</div>
					{/each}
				{/if}
			</div>

			<div class="mt-5 grid gap-3 sm:grid-cols-2 md:grid-cols-4">
				<label class="flex items-center gap-2 text-sm text-slate-200"><input type="checkbox" bind:checked={cfg.sources.enable_archive_org} class="accent-[#00d4ff]" /> Archive.org</label>
				<label class="flex items-center gap-2 text-sm text-slate-200"><input type="checkbox" bind:checked={cfg.sources.enable_retrostic} class="accent-[#00d4ff]" /> Retrostic CDN</label>
				<label class="flex items-center gap-2 text-sm text-slate-200"><input type="checkbox" bind:checked={cfg.sources.enable_vimm} class="accent-[#00d4ff]" /> Vimm's Lair</label>
				<label class="flex items-center gap-2 text-sm text-slate-200"><input type="checkbox" bind:checked={cfg.sources.enable_minerva} class="accent-[#00d4ff]" /> Minerva / Myrient API</label>
				<label class="flex items-center gap-2 text-sm text-slate-200"><input type="checkbox" bind:checked={cfg.sources.enable_romsfun} class="accent-[#00d4ff]" /> RomsFun</label>
				<label class="flex items-center gap-2 text-sm text-slate-200"><input type="checkbox" bind:checked={cfg.sources.enable_wowroms} class="accent-[#00d4ff]" /> WowROMs</label>
				<label class="flex items-center gap-2 text-sm text-slate-200"><input type="checkbox" bind:checked={cfg.sources.enable_lolroms} class="accent-[#00d4ff]" /> LoLROMs</label>
				<label class="flex items-center gap-2 text-sm text-slate-200"><input type="checkbox" bind:checked={cfg.sources.wayback_fallback} class="accent-[#00d4ff]" /> Wayback</label>
			</div>
		</section>

		<!-- Fuentes JSON personalizadas -->
		<section class="rounded-3xl border border-white/10 bg-[#16162b] p-6">
			<h2 class="mb-1 text-xl font-extrabold text-white">Fuentes JSON personalizadas (compatible con Hydra y ROMVault)</h2>
			<p class="mb-4 text-xs text-slate-400">
				Solo admite URLs HTTPS y bloquea automáticamente ejecutables inseguros (.exe, .apk, .bat, .sh, etc.).
			</p>

			<div class="space-y-2.5">
				{#each cfg.sources.json_feeds as feed, i}
					<div class="flex flex-col gap-2 rounded-2xl border border-white/10 bg-[#101024] p-3.5 sm:flex-row sm:items-center">
						<input type="checkbox" bind:checked={feed.enabled} class="accent-[#00d4ff]" />
						<div class="min-w-0 flex-1">
							<div class="truncate text-sm font-bold text-white">{feed.name}</div>
							<div class="truncate font-mono text-xs text-slate-400">{feed.url}</div>
						</div>
						<div class="flex shrink-0 gap-2">
							<button
								type="button"
								disabled={testingFeed}
								onclick={() => testFeed(feed.url)}
								class="rounded-xl bg-white/10 px-3 py-1.5 text-xs font-bold text-white hover:bg-white/20"
							>
								Probar
							</button>
							<button
								type="button"
								onclick={() => removeJsonFeed(i)}
								class="rounded-xl bg-rose-500/20 px-3 py-1.5 text-xs font-bold text-rose-300 hover:bg-rose-500/30"
							>
								Quitar
							</button>
						</div>
					</div>
				{/each}
			</div>

			<div class="mt-4 grid gap-3 md:grid-cols-[220px_1fr_auto_auto]">
				<input
					bind:value={newFeedName}
					placeholder="Nombre del feed"
					class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm text-white placeholder-slate-500 outline-none focus:border-[#00d4ff]"
				/>
				<input
					bind:value={newFeedUrl}
					placeholder="https://raw.githubusercontent.com/.../roms.json"
					class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm font-mono text-white placeholder-slate-500 outline-none focus:border-[#00d4ff]"
				/>
				<button
					type="button"
					disabled={testingFeed || !newFeedUrl.trim()}
					onclick={() => testFeed(newFeedUrl)}
					class="rounded-xl border border-white/10 bg-white/10 px-4 py-2.5 text-xs font-bold text-white hover:bg-white/20 disabled:opacity-50"
				>
					{testingFeed ? 'Probando…' : 'Probar'}
				</button>
				<button
					type="button"
					disabled={!newFeedUrl.trim()}
					onclick={addJsonFeed}
					class="rounded-xl bg-[#00d4ff] px-4 py-2.5 text-xs font-extrabold text-slate-950 hover:bg-[#38bdf8] disabled:opacity-50"
				>
					Añadir JSON
				</button>
			</div>

			{#if feedTestResult}
				<div class="mt-3 rounded-xl border border-[#00d4ff]/30 bg-[#00d4ff]/10 p-3 text-xs text-slate-100">
					<strong>{feedTestResult.message}</strong>
					{#if feedTestResult.sample_titles.length > 0}
						<div class="mt-1 text-slate-300">Ejemplos: {feedTestResult.sample_titles.join(' · ')}</div>
					{/if}
				</div>
			{/if}
		</section>

		<!-- Rutas y biblioteca -->
		<section class="rounded-3xl border border-white/10 bg-[#16162b] p-6">
			<div class="mb-4 flex flex-wrap items-center justify-between gap-3">
				<h2 class="text-xl font-extrabold text-white">Rutas y verificación No-Intro / Redump</h2>
				<div class="flex flex-wrap gap-2">
					<button
						type="button"
						data-bp-focus="true"
						disabled={scanning}
						onclick={scanLocal}
						class="bp-focusable flex items-center gap-2 rounded-xl border border-white/10 bg-white/10 px-4 py-2 text-xs font-bold text-white hover:bg-white/20"
					>
						<Icon name="folder" size={15} /> {scanning ? 'Escaneando…' : 'Escanear biblioteca local'}
					</button>
					<button
						type="button"
						data-bp-focus="true"
						disabled={syncing}
						onclick={syncAllDats}
						class="bp-focusable flex items-center gap-2 rounded-xl bg-emerald-500 px-4 py-2 text-xs font-extrabold text-slate-950 hover:bg-emerald-400"
					>
						<Icon name="shield-check" size={15} /> {syncing ? 'Descargando DATs…' : 'Sincronizar DATs'}
					</button>
				</div>
			</div>

			<div class="grid gap-4 md:grid-cols-2">
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					Carpeta de ROMs
					<input bind:value={cfg.paths.roms_dir} class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm text-white outline-none focus:border-[#00d4ff]" />
				</label>
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					Caché de portadas
					<input bind:value={cfg.paths.media_dir} class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm text-white outline-none focus:border-[#00d4ff]" />
				</label>
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					Ruta de aria2c
					<input bind:value={cfg.downloads.aria2_path} class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm text-white outline-none focus:border-[#00d4ff]" />
				</label>
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					Descargas simultáneas (1–6)
					<input type="number" min="1" max="6" bind:value={cfg.downloads.max_concurrent} class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm text-white outline-none focus:border-[#00d4ff]" />
				</label>
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					Reintentos por descarga (1–5)
					<input type="number" min="1" max="5" bind:value={cfg.downloads.max_retries} class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm text-white outline-none focus:border-[#00d4ff]" />
				</label>
			</div>

			<div class="mt-4 flex flex-wrap gap-5 text-sm text-slate-200">
				<label class="flex items-center gap-2"><input type="checkbox" bind:checked={cfg.downloads.verify_after_download} class="accent-[#00d4ff]" /> Verificar al descargar</label>
				<label class="flex items-center gap-2"><input type="checkbox" bind:checked={cfg.downloads.auto_rename} class="accent-[#00d4ff]" /> Renombrar según DAT</label>
				<label class="flex items-center gap-2"><input type="checkbox" bind:checked={cfg.downloads.auto_organize} class="accent-[#00d4ff]" /> Organizar por consola/región</label>
				<label class="flex items-center gap-2"><input type="checkbox" bind:checked={cfg.general.fullscreen} class="accent-[#00d4ff]" /> Iniciar en pantalla completa</label>
			</div>

			{#if datResults.length > 0}
				<div class="mt-4 grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
					{#each datResults as r}
						<div class="rounded-xl border px-3 py-2 text-xs {r.success ? 'border-emerald-500/30 bg-emerald-500/10 text-emerald-200' : 'border-rose-500/30 bg-rose-500/10 text-rose-200'}">
							<strong class="uppercase">{r.console}:</strong> {r.message}
						</div>
					{/each}
				</div>
			{/if}
		</section>

		<!-- Metadatos (OpenVGDB / ScreenScraper / IGDB / TheGamesDB / RetroAPI) -->
		<section class="rounded-3xl border border-white/10 bg-[#16162b] p-6">
			<div class="mb-4 flex flex-wrap items-center justify-between gap-3">
				<h2 class="text-xl font-extrabold text-white">Metadatos y portadas</h2>
				<div class="flex flex-wrap gap-2">
					<button
						type="button"
						disabled={repairingCovers}
						onclick={repairAllCovers}
						class="flex items-center gap-2 rounded-xl bg-[#00d4ff] px-4 py-2 text-xs font-extrabold text-slate-950 hover:bg-[#38bdf8] disabled:opacity-50"
					>
						<Icon name="sparkles" size={15} />
						{repairingCovers ? 'Reparando portadas…' : 'Reparar portadas faltantes'}
					</button>
					<button
						type="button"
						disabled={syncingOpenVgdb}
						onclick={syncOpenVgdbDb}
						class="flex items-center gap-2 rounded-xl bg-emerald-500 px-4 py-2 text-xs font-extrabold text-slate-950 hover:bg-emerald-400 disabled:opacity-50"
					>
						<Icon name="download" size={15} />
						{syncingOpenVgdb ? 'Descargando OpenVGDB…' : 'Descargar / Sincronizar OpenVGDB (9 MB)'}
					</button>
				</div>
			</div>
			<div class="grid gap-4 md:grid-cols-2">
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					ScreenScraper Dev ID
					<input bind:value={cfg.metadata.screenscraper_dev_id} class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm text-white outline-none focus:border-[#00d4ff]" />
				</label>
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					ScreenScraper Dev Password
					<input type="password" bind:value={cfg.metadata.screenscraper_dev_password} class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm text-white outline-none focus:border-[#00d4ff]" />
				</label>
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					ScreenScraper Usuario
					<input bind:value={cfg.metadata.screenscraper_user_id} class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm text-white outline-none focus:border-[#00d4ff]" />
				</label>
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					ScreenScraper Contraseña
					<input type="password" bind:value={cfg.metadata.screenscraper_user_password} class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm text-white outline-none focus:border-[#00d4ff]" />
				</label>
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					IGDB Client ID (Twitch)
					<input bind:value={cfg.metadata.igdb_client_id} class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm text-white outline-none focus:border-[#00d4ff]" />
				</label>
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					IGDB Client Secret (Twitch)
					<input type="password" bind:value={cfg.metadata.igdb_client_secret} class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm text-white outline-none focus:border-[#00d4ff]" />
				</label>
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					TheGamesDB API Key (fallback)
					<input bind:value={cfg.metadata.thegamesdb_api_key} class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm text-white outline-none focus:border-[#00d4ff]" />
				</label>
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					RetroAPI URL
					<input bind:value={cfg.metadata.retroapi_url} class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm text-white outline-none focus:border-[#00d4ff]" />
				</label>
			</div>
			<div class="mt-4 flex flex-wrap gap-6 text-sm text-slate-200">
				<label class="flex items-center gap-2">
					<input type="checkbox" bind:checked={cfg.metadata.use_openvgdb} class="accent-[#00d4ff]" />
					Usar OpenVGDB SQLite offline (sin cuenta)
				</label>
				<label class="flex items-center gap-2">
					<input type="checkbox" bind:checked={cfg.metadata.use_libretro_thumbnails} class="accent-[#00d4ff]" />
					Usar Libretro Thumbnails automáticamente (sin cuenta)
				</label>
			</div>
		</section>

		<!-- Motores integrados de las 10 consolas (WASM + Libretro GL) y Playlists .lpl -->
		<section class="rounded-3xl border border-white/10 bg-[#16162b] p-6">
			<h2 class="mb-1 text-xl font-extrabold text-white">Motores integrados (10 consolas sin apps externas) y Playlists .lpl</h2>
			<p class="mb-4 text-xs text-slate-400">
				SNES, N64, GBA, GB, GBC, DS y PS1 funcionan con Libretro WASM; Dreamcast (Flycast), PS2 (Play! HLE / LRPS2) y 3DS (Azahar / Citra) funcionan con el motor Libretro GL nativo integrado en ROMVault.
			</p>
			<div class="grid gap-4">
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					URL de datos de EmulatorJS (data/)
					<input bind:value={cfg.general.emulatorjs_data_url} placeholder="https://cdn.emulatorjs.org/stable/data/" class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 font-mono text-sm text-white outline-none focus:border-[#00d4ff]" />
				</label>

				<div class="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-white/10 bg-[#101024] p-4">
					<div>
						<div class="text-sm font-bold text-white">Motores integrados para las 10 consolas (WASM + Libretro GL)</div>
						<div class="text-xs text-slate-400">Guarda todos los núcleos oficiales en local para arrancar al instante y sin conexión (SNES, N64, GBA, GB, GBC, DS, PS1, Dreamcast, PS2 y 3DS).</div>
					</div>
					<button
						type="button"
						disabled={precachingCores}
						onclick={precacheWasm}
						class="rounded-xl bg-emerald-500 px-4 py-2 text-xs font-extrabold text-slate-950 hover:bg-emerald-400 disabled:opacity-50"
					>
						{precachingCores ? 'Descargando motores…' : 'Pre-descargar los 10 motores offline'}
					</button>
				</div>

				<div class="flex flex-col gap-3 rounded-2xl border border-white/10 bg-[#101024] p-4">
					<div class="flex flex-wrap items-center justify-between gap-3">
						<div>
							<div class="text-sm font-bold text-white">RetroArch Playlists (.lpl JSON)</div>
							<div class="text-xs text-slate-400">Sincroniza tus ROMs locales con RetroArch nativo y Flatpak.</div>
						</div>
						<button
							type="button"
							disabled={exportingLpl}
							onclick={exportLpl}
							class="rounded-xl bg-[#00d4ff] px-4 py-2 text-xs font-extrabold text-slate-950 hover:bg-[#38bdf8] disabled:opacity-50"
						>
							{exportingLpl ? 'Exportando…' : 'Exportar playlists .lpl a RetroArch'}
						</button>
					</div>
					<div class="flex flex-col gap-2 sm:flex-row">
						<input
							bind:value={lplImportPath}
							placeholder="/ruta/a/Nintendo - Super Nintendo Entertainment System.lpl"
							class="flex-1 rounded-xl border border-white/10 bg-[#16162b] px-3 py-2 font-mono text-xs text-white placeholder-slate-500 outline-none focus:border-[#00d4ff]"
						/>
						<button
							type="button"
							disabled={importingLpl || !lplImportPath.trim()}
							onclick={importLpl}
							class="rounded-xl border border-white/10 bg-white/10 px-4 py-2 text-xs font-bold text-white hover:bg-white/20 disabled:opacity-50"
						>
							{importingLpl ? 'Importando…' : 'Importar playlist .lpl'}
						</button>
					</div>
				</div>
			</div>
		</section>

		<!-- Gestión de almacenamiento y mantenimiento -->
		<section class="rounded-3xl border border-white/10 bg-[#16162b] p-6">
			<div class="mb-4 flex flex-wrap items-center justify-between gap-3">
				<div>
					<h2 class="text-xl font-extrabold text-white">Gestión de almacenamiento y mantenimiento</h2>
					<p class="text-xs text-slate-400">
						Controla el espacio ocupado, elimina archivos temporales (<code>.part</code>, <code>.aria2</code>, <code>.tmp_rv</code>), limpia rutas huérfanas y optimiza SQLite.
					</p>
				</div>
				<button
					type="button"
					data-bp-focus="true"
					disabled={cleaningStorage}
					onclick={runCleanup}
					class="bp-focusable flex items-center gap-2 rounded-xl bg-[#00d4ff] px-4 py-2 text-xs font-extrabold text-slate-950 hover:bg-[#38bdf8] disabled:opacity-50"
				>
					<Icon name="trash" size={15} />
					{cleaningStorage ? 'Limpiando…' : 'Limpiar temporales y optimizar BD'}
				</button>
			</div>

			{#if storage}
				<div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
					<div class="rounded-2xl border border-white/10 bg-[#101024] p-4">
						<div class="text-xs font-semibold text-slate-400">Biblioteca de ROMs</div>
						<div class="mt-1 text-xl font-black text-white">{formatBytes(storage.roms_bytes)}</div>
						{#if storage.missing_local_roms > 0}
							<div class="mt-1 text-[11px] font-semibold text-amber-300">{storage.missing_local_roms} rutas huérfanas detectadas</div>
						{/if}
					</div>
					<div class="rounded-2xl border border-white/10 bg-[#101024] p-4">
						<div class="text-xs font-semibold text-slate-400">Temporales de descarga</div>
						<div class="mt-1 text-xl font-black text-[#00d4ff]">{formatBytes(storage.downloads_temp_bytes)}</div>
						<div class="mt-1 text-[11px] text-slate-400">{storage.orphan_parts_count} archivos temporales</div>
					</div>
					<div class="rounded-2xl border border-white/10 bg-[#101024] p-4">
						<div class="text-xs font-semibold text-slate-400">Motores integrados offline</div>
						<div class="mt-1 text-xl font-black text-emerald-300">{formatBytes(storage.ejs_cache_bytes)}</div>
					</div>
					<div class="rounded-2xl border border-white/10 bg-[#101024] p-4">
						<div class="text-xs font-semibold text-slate-400">Caché de portadas</div>
						<div class="mt-1 text-xl font-black text-white">{formatBytes(storage.media_bytes)}</div>
					</div>
					<div class="rounded-2xl border border-white/10 bg-[#101024] p-4">
						<div class="text-xs font-semibold text-slate-400">BIOS del sistema</div>
						<div class="mt-1 text-xl font-black text-white">{formatBytes(storage.bios_bytes)}</div>
					</div>
					<div class="rounded-2xl border border-white/10 bg-[#101024] p-4">
						<div class="text-xs font-semibold text-slate-400">Base de datos SQLite</div>
						<div class="mt-1 text-xl font-black text-white">{formatBytes(storage.db_bytes)}</div>
					</div>
				</div>
			{:else}
				<div class="text-xs text-slate-400">Calculando uso de disco…</div>
			{/if}
		</section>

		<!-- BIOS del sistema (Open-Source + HLE) -->
		<section class="rounded-3xl border border-white/10 bg-[#16162b] p-6">
			<div class="mb-4 flex flex-wrap items-center justify-between gap-3">
				<div>
					<h2 class="text-xl font-extrabold text-white">BIOS del sistema (Open-Source + HLE)</h2>
					<p class="text-xs text-slate-400">
						Carpeta local: <code class="text-[#00d4ff]">~/Games/BIOS/</code> · Solo se descargan BIOS open-source legales (MIT/BSD). Nunca se sobrescriben tus dumps retail.
					</p>
				</div>
				<button
					type="button"
					data-bp-focus="true"
					disabled={installingBios}
					onclick={installOpenBios}
					class="bp-focusable flex items-center gap-2 rounded-xl bg-emerald-500 px-4 py-2 text-xs font-extrabold text-slate-950 hover:bg-emerald-400 disabled:opacity-50"
				>
					<Icon name="download" size={15} />
					{installingBios ? 'Descargando BIOS…' : 'Descargar / Verificar BIOS Open-Source'}
				</button>
			</div>

			<div class="grid gap-3 md:grid-cols-2">
				{#each biosStatus as b}
					<div class="rounded-2xl border border-white/10 bg-[#101024] p-4">
						<div class="flex items-center justify-between gap-2">
							<span class="text-sm font-bold text-white">{b.console_name}</span>
							{#if b.status === 'ready_bios'}
								<span class="rounded-md bg-emerald-500/20 px-2 py-0.5 text-[10px] font-bold text-emerald-300">Lista (BIOS)</span>
							{:else if b.status === 'ready_hle'}
								<span class="rounded-md bg-[#00d4ff]/15 px-2 py-0.5 text-[10px] font-bold text-[#00d4ff]">Lista (HLE / sin BIOS)</span>
							{:else}
								<span class="rounded-md bg-amber-500/20 px-2 py-0.5 text-[10px] font-bold text-amber-300">Requiere dump propio</span>
							{/if}
						</div>
						<p class="mt-1 text-[11px] font-semibold text-slate-400">{b.source_label}</p>
						<p class="mt-1.5 text-xs text-slate-300">{b.notes}</p>
						{#if b.installed_files.length > 0}
							<div class="mt-2 flex flex-wrap gap-1">
								{#each b.installed_files as fn}
									<span class="rounded bg-white/10 px-1.5 py-0.5 font-mono text-[10px] text-emerald-200">{fn}</span>
								{/each}
							</div>
						{:else if b.expected_files.length > 0}
							<div class="mt-2 flex flex-wrap gap-1">
								{#each b.expected_files as fn}
									<span class="rounded bg-white/5 px-1.5 py-0.5 font-mono text-[10px] text-slate-400">{fn}</span>
								{/each}
							</div>
						{/if}
					</div>
				{/each}
			</div>
		</section>

		<!-- Emuladores -->
		<section class="rounded-3xl border border-white/10 bg-[#16162b] p-6">
			<div class="mb-4 flex flex-wrap items-center justify-between gap-3">
				<div>
					<h2 class="text-xl font-extrabold text-white">Perfil óptimo estilo EmuDeck y emuladores</h2>
					<p class="text-xs text-slate-400">
						Configura Vulkan, upscaling 3x, PGXP (PS1), widescreen patches (PS2), auto-save/auto-load, rewind y hotkeys Select+Start/R1/L1/R2/L2.
					</p>
				</div>
				<div class="flex flex-wrap gap-2">
					<button
						type="button"
						data-bp-focus="true"
						disabled={downloadingCores}
						onclick={downloadCores}
						class="bp-focusable flex items-center gap-2 rounded-xl border border-white/10 bg-white/10 px-4 py-2 text-xs font-bold text-white hover:bg-white/20 disabled:opacity-50"
					>
						<Icon name="download" size={15} /> {downloadingCores ? 'Descargando cores…' : 'Descargar cores RetroArch'}
					</button>
					<button
						type="button"
						data-bp-focus="true"
						disabled={applyingEmuDeck}
						onclick={applyEmuDeck}
						class="bp-focusable flex items-center gap-2 rounded-xl bg-[#00d4ff] px-4 py-2 text-xs font-extrabold text-slate-950 hover:bg-[#38bdf8] disabled:opacity-50"
					>
						<Icon name="sparkles" size={15} /> {applyingEmuDeck ? 'Aplicando…' : 'Aplicar perfil EmuDeck'}
					</button>
				</div>
			</div>

			<div class="mb-5 flex flex-wrap gap-2">
				{#if emulators.length === 0 && loadingEmus}
					<div class="text-xs text-slate-400">Detectando emuladores instalados…</div>
				{/if}
				{#each emulators as e}
					<div class="flex items-center gap-2 rounded-xl border px-3 py-1.5 text-xs font-semibold {e.installed ? 'border-emerald-400/30 bg-emerald-500/15 text-emerald-200' : 'border-white/10 bg-white/[0.03] text-slate-400'}">
						<span>{e.name} · {e.installed ? e.install_type : 'no instalado'}</span>
						{#if !e.installed && FLATPAK_MAP[e.id]}
							<button
								type="button"
								disabled={installingFlatpakId === e.id}
								onclick={() => installFlatpak(e.id)}
								class="rounded-lg bg-[#00d4ff] px-2 py-0.5 text-[11px] font-bold text-slate-950 hover:bg-[#38bdf8] disabled:opacity-50"
							>
								{installingFlatpakId === e.id ? 'Instalando…' : 'Instalar'}
							</button>
						{/if}
					</div>
				{/each}
			</div>

			<div class="space-y-3">
				{#each Object.entries(cfg.emulators) as [cid, emu]}
					<div class="grid gap-3 rounded-2xl border border-white/10 bg-[#101024] p-4 md:grid-cols-[110px_1fr_1fr]">
						<div class="flex items-center font-black uppercase text-[#00d4ff]">{cid}</div>
						<input bind:value={cfg.emulators[cid].name} class="rounded-xl border border-white/10 bg-[#16162b] px-3 py-2 text-sm text-white outline-none focus:border-[#00d4ff]" />
						<input bind:value={cfg.emulators[cid].command} class="rounded-xl border border-white/10 bg-[#16162b] px-3 py-2 font-mono text-sm text-white outline-none focus:border-[#00d4ff]" />
					</div>
				{/each}
			</div>
		</section>
	{/if}
</div>
