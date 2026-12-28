<script lang="ts">
	import { onMount } from 'svelte';
	import Icon from '$lib/components/Icon.svelte';
	import ImportModal from '$lib/components/ImportModal.svelte';
	import {
		api,
		formatBytes,
		type AppConfig,
		type BiosStatusEntry,
		type ConsoleEmulationOverride,
		type DatSyncResult,
		type DisplayMode,
		type EmulationPresetMeta,
		type JsonFeedTestResult,
		type SourceHealth,
		type StorageSummary,
		type VideoFilter
	} from '$lib/stores/api';
	import {
		AVAILABLE_LOCALES,
		i18nState,
		localizedPreset,
		setLocale,
		t,
		type Locale,
		type TranslationKey
	} from '$lib/stores/i18n.svelte';
	import { addToast, loadConsolesAndStats } from '$lib/stores/library.svelte';

	let cfg = $state<AppConfig | null>(null);
	let saving = $state(false);
	let syncing = $state(false);
	let scanning = $state(false);
	let importOpen = $state(false);
	let health = $state<SourceHealth[]>([]);
	let loadingHealth = $state(false);
	let datResults = $state<DatSyncResult[]>([]);
	let newFeedName = $state('');
	let newFeedUrl = $state('');
	let testingFeed = $state(false);
	let feedTestResult = $state<JsonFeedTestResult | null>(null);
	let syncingOpenVgdb = $state(false);
	let precachingCores = $state(false);
	let repairingCovers = $state(false);
	let exportingLpl = $state(false);
	let importingLpl = $state(false);
	let lplImportPath = $state('');
	let biosStatus = $state<BiosStatusEntry[]>([]);
	let installingBios = $state(false);
	let storage = $state<StorageSummary | null>(null);
	let cleaningStorage = $state(false);
	let emulationPresets = $state<EmulationPresetMeta[]>([]);
	let selectedConsole = $state<string>('dreamcast');
	let effectiveOptions = $state<Record<string, string>>({});
	let customOptKey = $state('');
	let customOptVal = $state('');

	const SECTION_LINKS: { id: string; labelKey: TranslationKey }[] = [
		{ id: 'sec-general', labelKey: 'settings.nav.general' },
		{ id: 'sec-emulation', labelKey: 'settings.nav.emulation' },
		{ id: 'sec-bios', labelKey: 'settings.nav.bios' },
		{ id: 'sec-library', labelKey: 'settings.nav.library' },
		{ id: 'sec-sources', labelKey: 'settings.nav.sources' },
		{ id: 'sec-storage', labelKey: 'settings.nav.storage' }
	];

	const CONSOLE_TABS: { id: string; label: string; coreHint: string }[] = [
		{ id: 'snes', label: 'SNES', coreHint: 'Snes9x (Libretro Nativo)' },
		{ id: 'n64', label: 'N64', coreHint: 'Mupen64Plus-Next (Libretro GL · JIT)' },
		{ id: 'gba', label: 'GBA', coreHint: 'mGBA (Libretro Nativo)' },
		{ id: 'gb', label: 'GB', coreHint: 'Gambatte (Libretro Nativo)' },
		{ id: 'gbc', label: 'GBC', coreHint: 'Gambatte (Libretro Nativo)' },
		{ id: 'ds', label: 'DS', coreHint: 'DeSmuME / melonDS (Libretro GL · JIT)' },
		{ id: 'ps1', label: 'PS1', coreHint: 'PCSX-ReARMed / SwanStation (Libretro GL · JIT)' },
		{ id: 'dreamcast', label: 'Dreamcast', coreHint: 'Flycast (Libretro GL · JIT)' },
		{ id: 'ps2', label: 'PS2', coreHint: 'Play! HLE / LRPS2 (Libretro GL)' },
		{ id: '3ds', label: '3DS', coreHint: 'Azahar / Citra (Libretro GL · JIT)' }
	];

	const HAS_RESOLUTION = new Set(['n64', 'ds', 'ps1', 'dreamcast', 'ps2', '3ds']);
	const HAS_ASPECT = new Set(['snes', 'n64', 'dreamcast', 'ps2']);
	const HAS_LAYOUT = new Set(['ds', '3ds']);
	const HAS_COLOR_CORR = new Set(['gba', 'gb', 'gbc']);
	const HAS_AUDIO = new Set(['snes', 'gb', 'gbc', 'ps1', 'dreamcast']);
	const HAS_LANG = new Set(['ds', 'dreamcast', '3ds']);

	let selectedOverride = $derived<ConsoleEmulationOverride>(
		cfg?.emulation?.per_console?.[selectedConsole] ?? {}
	);
	let activeConsoleTab = $derived(CONSOLE_TABS.find((tab) => tab.id === selectedConsole));
	let localizedPresets = $derived(emulationPresets.map((p) => localizedPreset(p)));

	function scrollToSection(id: string) {
		document.getElementById(id)?.scrollIntoView({ behavior: 'smooth', block: 'start' });
	}

	async function chooseLanguage(lang: Locale) {
		setLocale(lang);
		if (!cfg) return;
		cfg.general.language = lang;
		try {
			await api.saveConfig(cfg);
		} catch {
			// se guardará igualmente con Guardar configuración
		}
	}

	async function refreshEffectiveOptions() {
		if (!cfg) return;
		try {
			effectiveOptions = await api.getEffectiveCoreOptions(selectedConsole, cfg.emulation);
		} catch {
			effectiveOptions = {};
		}
	}

	function selectPreset(presetId: string) {
		if (!cfg) return;
		cfg.emulation.preset = presetId;
		refreshEffectiveOptions();
	}

	function selectConsoleTab(cid: string) {
		selectedConsole = cid;
		customOptKey = '';
		customOptVal = '';
		refreshEffectiveOptions();
	}

	function hasConsoleOverride(cid: string): boolean {
		const ov = cfg?.emulation?.per_console?.[cid];
		if (!ov) return false;
		return (
			ov.resolution_scale != null ||
			ov.aspect_ratio != null ||
			ov.display_mode != null ||
			ov.video_filter != null ||
			ov.screen_layout != null ||
			ov.color_correction != null ||
			ov.audio_quality != null ||
			ov.language != null ||
			Object.keys(ov.custom_options ?? {}).length > 0
		);
	}

	function patchConsoleOverride(cid: string, patch: Partial<ConsoleEmulationOverride>) {
		if (!cfg) return;
		const next: ConsoleEmulationOverride = {
			...(cfg.emulation.per_console[cid] ?? {}),
			...patch
		};
		if (next.resolution_scale == null) delete next.resolution_scale;
		if (!next.aspect_ratio) delete next.aspect_ratio;
		if (!next.display_mode) delete next.display_mode;
		if (!next.video_filter) delete next.video_filter;
		if (!next.screen_layout) delete next.screen_layout;
		if (next.color_correction == null) delete next.color_correction;
		if (!next.audio_quality) delete next.audio_quality;
		if (!next.language) delete next.language;
		if (!next.custom_options || Object.keys(next.custom_options).length === 0) {
			delete next.custom_options;
		}
		if (Object.keys(next).length === 0) {
			delete cfg.emulation.per_console[cid];
		} else {
			cfg.emulation.per_console[cid] = next;
		}
		refreshEffectiveOptions();
	}

	function resetConsoleOverride(cid: string) {
		if (!cfg) return;
		delete cfg.emulation.per_console[cid];
		refreshEffectiveOptions();
		addToast(t('settings.resetConsoleToast', { console: cid.toUpperCase() }), 'info');
	}

	function addCustomCoreOption() {
		if (!cfg) return;
		const k = customOptKey.trim();
		const v = customOptVal.trim();
		if (!k) return;
		const existing = cfg.emulation.per_console[selectedConsole]?.custom_options ?? {};
		patchConsoleOverride(selectedConsole, {
			custom_options: { ...existing, [k]: v }
		});
		customOptKey = '';
		customOptVal = '';
	}

	function removeCustomCoreOption(key: string) {
		if (!cfg) return;
		const existing = { ...(cfg.emulation.per_console[selectedConsole]?.custom_options ?? {}) };
		delete existing[key];
		patchConsoleOverride(selectedConsole, { custom_options: existing });
	}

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
			addToast(String(e), 'error');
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
			addToast(String(e), 'error');
		} finally {
			installingBios = false;
		}
	}

	async function precacheWasm() {
		precachingCores = true;
		try {
			const msg = await api.precacheWasmCores();
			await loadStorage();
			addToast(msg, 'success');
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			precachingCores = false;
		}
	}

	async function repairAllCovers() {
		repairingCovers = true;
		try {
			const res = await api.repairBoxarts();
			addToast(res.message, res.updated > 0 ? 'success' : 'info');
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			repairingCovers = false;
		}
	}

	async function syncOpenVgdbDb() {
		syncingOpenVgdb = true;
		try {
			const msg = await api.syncOpenVgdb();
			addToast(msg, 'success');
		} catch (e) {
			addToast(String(e), 'error');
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
			addToast(String(e), 'error');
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
			addToast(t('settings.lplImportedToast', { count }), 'success');
			lplImportPath = '';
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			importingLpl = false;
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
			addToast(String(e), 'error');
		} finally {
			testingFeed = false;
		}
	}

	function addJsonFeed() {
		if (!cfg || !newFeedUrl.trim()) return;
		cfg.sources.json_feeds.push({
			name: newFeedName.trim() || 'JSON Feed',
			url: newFeedUrl.trim(),
			enabled: true,
			default_console: null
		});
		newFeedName = '';
		newFeedUrl = '';
		addToast(t('settings.feedAddedToast'), 'info');
	}

	function removeJsonFeed(idx: number) {
		if (!cfg) return;
		cfg.sources.json_feeds.splice(idx, 1);
	}

	async function refreshSourcesHealth() {
		loadingHealth = true;
		try {
			health = await api.checkSourcesHealth();
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			loadingHealth = false;
		}
	}

	async function save() {
		if (!cfg) return;
		saving = true;
		try {
			const msg = await api.saveConfig(cfg);
			await refreshEffectiveOptions();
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
			addToast(
				t('settings.datsSyncedToast', { ok: okCount, total: datResults.length }),
				okCount > 0 ? 'success' : 'error'
			);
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
			addToast(
				t('settings.scanDoneToast', {
					imported: res.imported,
					verified: res.verified,
					duplicates: res.duplicates
				}),
				'success'
			);
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			scanning = false;
		}
	}

	onMount(async () => {
		try {
			const [loadedCfg, presets] = await Promise.all([
				api.getConfig(),
				api.getEmulationPresets().catch(() => [])
			]);
			if (!loadedCfg.emulation) {
				loadedCfg.emulation = {
					preset: 'optimal_hd',
					display_mode: 'fit',
					video_filter: 'smooth',
					volume: 85,
					per_console: {}
				};
			}
			if (!loadedCfg.emulation.display_mode) loadedCfg.emulation.display_mode = 'fit';
			if (!loadedCfg.emulation.video_filter) loadedCfg.emulation.video_filter = 'smooth';
			if (loadedCfg.emulation.volume == null) loadedCfg.emulation.volume = 85;
			if (!loadedCfg.emulation.per_console) {
				loadedCfg.emulation.per_console = {};
			}
			cfg = loadedCfg;
			setLocale(loadedCfg.general?.language?.toLowerCase().startsWith('en') ? 'en' : 'es');
			emulationPresets = presets;
			refreshEffectiveOptions();
		} catch (e) {
			addToast(String(e), 'error');
		}
		loadBiosStatus();
		loadStorage();
		refreshSourcesHealth();
	});
</script>

<div class="mx-auto flex max-w-5xl flex-col gap-6 px-6 pb-16 pt-24 lg:px-10">
	<!-- Cabecera principal + único botón de guardar -->
	<div class="flex flex-wrap items-center justify-between gap-4 border-b border-white/[0.08] pb-5">
		<div>
			<h1 class="text-3xl font-bold tracking-tight text-white">{t('settings.title')}</h1>
			<p class="mt-1 text-xs text-zinc-500">
				{t('settings.savedIn')} <code class="text-zinc-300">~/.config/romvault/config.toml</code>
			</p>
		</div>
		<button
			type="button"
			data-bp-focus="true"
			disabled={saving || !cfg}
			onclick={save}
			class="bp-focusable flex items-center gap-2 rounded-md bg-white px-5 py-2.5 text-xs font-bold text-black transition hover:bg-zinc-200 disabled:opacity-50"
		>
			<Icon name="check" size={16} />
			<span>{saving ? t('settings.saving') : t('settings.saveBtn')}</span>
		</button>
	</div>

	<!-- Índice rápido por secciones lógicas -->
	<nav class="flex flex-wrap gap-2">
		{#each SECTION_LINKS as sec, idx}
			<button
				type="button"
				onclick={() => scrollToSection(sec.id)}
				class="rounded-md border border-white/[0.09] bg-[#111114] px-3 py-1.5 text-xs font-medium text-zinc-400 transition hover:border-white/25 hover:text-white"
			>
				<span class="mr-1.5 text-zinc-500">{idx + 1}.</span>{t(sec.labelKey)}
			</button>
		{/each}
	</nav>

	{#if !cfg}
		<div class="py-12 text-center text-slate-400">{t('settings.loading')}</div>
	{:else}
		<!-- 1. GENERAL (Idioma y apariencia) -->
		<section id="sec-general" class="scroll-mt-24 rounded-xl border border-white/[0.08] bg-[#111114] p-6">
			<div class="flex flex-wrap items-center justify-between gap-4">
				<div>
					<h2 class="text-xl font-extrabold text-white">1. {t('settings.langSectionTitle')}</h2>
					<p class="mt-1 text-xs text-slate-400">{t('settings.langSectionDesc')}</p>
				</div>
				<div class="flex flex-wrap items-center gap-2">
					{#each AVAILABLE_LOCALES as loc}
						<button
							type="button"
							data-bp-focus="true"
							onclick={() => chooseLanguage(loc.id)}
							class="bp-focusable flex items-center gap-2 rounded-xl border px-4 py-2 text-xs font-extrabold transition {i18nState.locale === loc.id
								? 'border-white bg-white text-black'
								: 'border-white/10 bg-[#0b0b0e] text-slate-300 hover:border-white/25 hover:text-white'}"
						>
							<span class="rounded bg-white/10 px-1.5 py-0.5 font-mono text-[10px]">{loc.short}</span>
							<span>{loc.label}</span>
						</button>
					{/each}
				</div>
			</div>

			<div class="mt-4 border-t border-white/10 pt-4">
				<label class="inline-flex cursor-pointer items-center gap-2.5 text-sm font-semibold text-slate-200">
					<input type="checkbox" bind:checked={cfg.general.fullscreen} class="accent-white" />
					<span>{t('settings.fullscreenStart')}</span>
				</label>
			</div>
		</section>

		<!-- 2. EMULACIÓN (Perfiles generales + Steam Deck + Ajustes por consola + Motores offline) -->
		<section id="sec-emulation" class="scroll-mt-24 rounded-xl border border-white/[0.08] bg-[#111114] p-6">
			<div class="mb-5">
				<h2 class="text-xl font-extrabold text-white">2. {t('settings.emuTitle')}</h2>
				<p class="mt-1 text-xs text-slate-400">{t('settings.emuDesc')}</p>
			</div>

			<!-- 5 Perfiles generales (incluye Steam Deck dedicado) -->
			<div class="grid gap-3 md:grid-cols-2">
				{#each localizedPresets as preset}
					<button
						type="button"
						data-bp-focus="true"
						onclick={() => selectPreset(preset.id)}
						class="bp-focusable flex flex-col rounded-2xl border p-4 text-left transition {cfg.emulation.preset === preset.id
							? 'border-white bg-white/[0.08]'
							: 'border-white/10 bg-[#0b0b0e] hover:border-white/25 hover:bg-white/[0.04]'}"
					>
						<div class="flex items-center justify-between gap-2">
							<div class="flex items-center gap-2">
								<span
									class="flex h-4 w-4 items-center justify-center rounded-full border {cfg.emulation.preset === preset.id
										? 'border-white bg-white text-black'
										: 'border-slate-500'}"
								>
									{#if cfg.emulation.preset === preset.id}
										<Icon name="check" size={10} />
									{/if}
								</span>
								<span class="text-sm font-extrabold text-white">{preset.name}</span>
							</div>
							<span
								class="rounded-full px-2.5 py-0.5 text-[10px] font-bold {cfg.emulation.preset === preset.id
									? 'bg-white/15 text-white'
									: preset.id === 'steam_deck'
										? 'bg-white/[0.1] text-zinc-200'
										: 'bg-white/10 text-slate-300'}"
							>
								{preset.badge}
							</span>
						</div>
						<p class="mt-2 text-xs leading-relaxed text-slate-300">{preset.description}</p>
						<ul class="mt-2.5 space-y-1 text-[11px] text-slate-400">
							{#each preset.highlights as item}
								<li class="flex items-start gap-1.5">
									<span class="mt-1 h-1 w-1 shrink-0 rounded-full {cfg.emulation.preset === preset.id ? 'bg-[#00d4ff]' : 'bg-slate-500'}"></span>
									<span>{item}</span>
								</li>
							{/each}
						</ul>
					</button>
				{/each}
			</div>

			<!-- Ajustes estándar globales de pantalla, filtro y volumen (aplicados a las 10 consolas) -->
			<div class="mt-5 rounded-2xl border border-white/10 bg-[#0b0b0e] p-4">
				<div class="mb-3">
					<h3 class="text-sm font-extrabold text-white">{t('settings.globalVideoTitle')}</h3>
					<p class="text-[11px] text-slate-400">{t('settings.globalVideoDesc')}</p>
				</div>
				<div class="grid gap-3 sm:grid-cols-3">
					<label class="flex flex-col gap-1 text-xs font-semibold text-slate-300">
						{t('settings.optDisplayMode')}
						<select
							bind:value={cfg.emulation.display_mode}
							onchange={() => refreshEffectiveOptions()}
							class="rounded-xl border border-white/10 bg-[#111114] px-3 py-2 text-xs text-white outline-none focus:border-white/35"
						>
							<option value="fit">{t('settings.optDisplayFit')}</option>
							<option value="fill">{t('settings.optDisplayFill')}</option>
							<option value="integer">{t('settings.optDisplayInteger')}</option>
						</select>
					</label>

					<label class="flex flex-col gap-1 text-xs font-semibold text-slate-300">
						{t('settings.optFilter')}
						<select
							bind:value={cfg.emulation.video_filter}
							onchange={() => refreshEffectiveOptions()}
							class="rounded-xl border border-white/10 bg-[#111114] px-3 py-2 text-xs text-white outline-none focus:border-white/35"
						>
							<option value="smooth">{t('settings.optFilterSmooth')}</option>
							<option value="sharp">{t('settings.optFilterSharp')}</option>
							<option value="crt">{t('settings.optFilterCrt')}</option>
						</select>
					</label>

					<label class="flex flex-col gap-1.5 text-xs font-semibold text-slate-300">
						<span>{t('settings.optVolume', { vol: cfg.emulation.volume })}</span>
						<input
							type="range"
							min="0"
							max="100"
							step="5"
							bind:value={cfg.emulation.volume}
							class="mt-1.5 accent-white"
						/>
					</label>
				</div>
			</div>

			<!-- Ajustes individuales por consola -->
			<div class="mt-6 rounded-2xl border border-white/10 bg-[#0b0b0e] p-4">
				<div class="mb-3 flex flex-wrap items-center justify-between gap-2">
					<div>
						<h3 class="text-sm font-extrabold text-white">{t('settings.perConsoleTitle')}</h3>
						<p class="text-[11px] text-slate-400">{t('settings.perConsoleDesc')}</p>
					</div>
					{#if hasConsoleOverride(selectedConsole)}
						<button
							type="button"
							onclick={() => resetConsoleOverride(selectedConsole)}
							class="rounded-lg border border-amber-400/30 bg-amber-500/15 px-3 py-1 text-[11px] font-bold text-amber-200 hover:bg-amber-500/25"
						>
							{t('settings.resetConsole', { console: selectedConsole.toUpperCase() })}
						</button>
					{/if}
				</div>

				<div class="mb-4 flex flex-wrap gap-1.5">
					{#each CONSOLE_TABS as tab}
						<button
							type="button"
							onclick={() => selectConsoleTab(tab.id)}
							class="flex items-center gap-1.5 rounded-xl border px-3 py-1.5 text-xs font-bold transition {selectedConsole === tab.id
								? 'border-white bg-white text-black'
								: 'border-white/10 bg-[#111114] text-slate-300 hover:border-white/25 hover:text-white'}"
						>
							<span>{tab.label}</span>
							{#if hasConsoleOverride(tab.id)}
								<span class="h-1.5 w-1.5 rounded-full bg-emerald-400" title={t('settings.customBadge')}></span>
							{/if}
						</button>
					{/each}
				</div>

				<div class="mb-3 flex items-center justify-between text-xs text-slate-400">
					<span>
						{t('settings.integratedCore')} <strong class="text-slate-200">{activeConsoleTab?.coreHint ?? selectedConsole}</strong>
					</span>
					{#if hasConsoleOverride(selectedConsole)}
						<span class="rounded-md bg-emerald-500/15 px-2 py-0.5 text-[10px] font-bold text-emerald-300">
							{t('settings.customBadge')}
						</span>
					{:else}
						<span class="rounded-md bg-white/5 px-2 py-0.5 text-[10px] font-semibold text-slate-400">
							{t('settings.inheritedBadge')}
						</span>
					{/if}
				</div>

				<div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
					<label class="flex flex-col gap-1 text-xs font-semibold text-slate-300">
						{t('settings.optDisplayMode')}
						<select
							value={selectedOverride.display_mode ?? ''}
							onchange={(e) => {
								const v = (e.currentTarget as HTMLSelectElement).value as DisplayMode | '';
								patchConsoleOverride(selectedConsole, { display_mode: v || null });
							}}
							class="rounded-xl border border-white/10 bg-[#111114] px-3 py-2 text-xs text-white outline-none focus:border-white/35"
						>
							<option value="">{t('settings.inheritOption')}</option>
							<option value="fit">{t('settings.optDisplayFit')}</option>
							<option value="fill">{t('settings.optDisplayFill')}</option>
							<option value="integer">{t('settings.optDisplayInteger')}</option>
						</select>
					</label>

					<label class="flex flex-col gap-1 text-xs font-semibold text-slate-300">
						{t('settings.optFilter')}
						<select
							value={selectedOverride.video_filter ?? ''}
							onchange={(e) => {
								const v = (e.currentTarget as HTMLSelectElement).value as VideoFilter | '';
								patchConsoleOverride(selectedConsole, { video_filter: v || null });
							}}
							class="rounded-xl border border-white/10 bg-[#111114] px-3 py-2 text-xs text-white outline-none focus:border-white/35"
						>
							<option value="">{t('settings.inheritOption')}</option>
							<option value="smooth">{t('settings.optFilterSmooth')}</option>
							<option value="sharp">{t('settings.optFilterSharp')}</option>
							<option value="crt">{t('settings.optFilterCrt')}</option>
						</select>
					</label>

					{#if HAS_RESOLUTION.has(selectedConsole)}
						<label class="flex flex-col gap-1 text-xs font-semibold text-slate-300">
							{t('settings.optResolution')}
							<select
								value={selectedOverride.resolution_scale != null ? String(selectedOverride.resolution_scale) : ''}
								onchange={(e) => {
									const v = (e.currentTarget as HTMLSelectElement).value;
									patchConsoleOverride(selectedConsole, { resolution_scale: v ? Number(v) : null });
								}}
								class="rounded-xl border border-white/10 bg-[#111114] px-3 py-2 text-xs text-white outline-none focus:border-white/35"
							>
								<option value="">{t('settings.inheritOption')}</option>
								<option value="1">{t('settings.optRes1')}</option>
								<option value="2">{t('settings.optRes2')}</option>
								<option value="3">{t('settings.optRes3')}</option>
							</select>
						</label>
					{/if}

					{#if HAS_ASPECT.has(selectedConsole)}
						<label class="flex flex-col gap-1 text-xs font-semibold text-slate-300">
							{t('settings.optAspect')}
							<select
								value={selectedOverride.aspect_ratio ?? ''}
								onchange={(e) => {
									const v = (e.currentTarget as HTMLSelectElement).value;
									patchConsoleOverride(selectedConsole, { aspect_ratio: v || null });
								}}
								class="rounded-xl border border-white/10 bg-[#111114] px-3 py-2 text-xs text-white outline-none focus:border-white/35"
							>
								<option value="">{t('settings.inheritOption')}</option>
								<option value="4:3">{t('settings.optAspect43')}</option>
								<option value="16:9">{t('settings.optAspect169')}</option>
							</select>
						</label>
					{/if}

					{#if HAS_LAYOUT.has(selectedConsole)}
						<label class="flex flex-col gap-1 text-xs font-semibold text-slate-300">
							{t('settings.optLayout')}
							<select
								value={selectedOverride.screen_layout ?? ''}
								onchange={(e) => {
									const v = (e.currentTarget as HTMLSelectElement).value;
									patchConsoleOverride(selectedConsole, { screen_layout: v || null });
								}}
								class="rounded-xl border border-white/10 bg-[#111114] px-3 py-2 text-xs text-white outline-none focus:border-white/35"
							>
								<option value="">{t('settings.inheritOption')}</option>
								<option value="large_screen">{t('settings.optLayoutLarge')}</option>
								<option value="side_by_side">{t('settings.optLayoutSide')}</option>
								<option value="default">{t('settings.optLayoutDefault')}</option>
							</select>
						</label>
					{/if}

					{#if HAS_COLOR_CORR.has(selectedConsole)}
						<label class="flex flex-col gap-1 text-xs font-semibold text-slate-300">
							{t('settings.optColor')}
							<select
								value={selectedOverride.color_correction == null ? '' : selectedOverride.color_correction ? 'true' : 'false'}
								onchange={(e) => {
									const v = (e.currentTarget as HTMLSelectElement).value;
									patchConsoleOverride(selectedConsole, {
										color_correction: v === '' ? null : v === 'true'
									});
								}}
								class="rounded-xl border border-white/10 bg-[#111114] px-3 py-2 text-xs text-white outline-none focus:border-white/35"
							>
								<option value="">{t('settings.inheritOption')}</option>
								<option value="true">{t('settings.optColorOn')}</option>
								<option value="false">{t('settings.optColorOff')}</option>
							</select>
						</label>
					{/if}

					{#if HAS_AUDIO.has(selectedConsole)}
						<label class="flex flex-col gap-1 text-xs font-semibold text-slate-300">
							{t('settings.optAudio')}
							<select
								value={selectedOverride.audio_quality ?? ''}
								onchange={(e) => {
									const v = (e.currentTarget as HTMLSelectElement).value;
									patchConsoleOverride(selectedConsole, { audio_quality: v || null });
								}}
								class="rounded-xl border border-white/10 bg-[#111114] px-3 py-2 text-xs text-white outline-none focus:border-white/35"
							>
								<option value="">{t('settings.inheritOption')}</option>
								<option value="high">{t('settings.optAudioHigh')}</option>
								<option value="fast">{t('settings.optAudioFast')}</option>
							</select>
						</label>
					{/if}

					{#if HAS_LANG.has(selectedConsole)}
						<label class="flex flex-col gap-1 text-xs font-semibold text-slate-300">
							{t('settings.optLang')}
							<select
								value={selectedOverride.language ?? ''}
								onchange={(e) => {
									const v = (e.currentTarget as HTMLSelectElement).value;
									patchConsoleOverride(selectedConsole, { language: v || null });
								}}
								class="rounded-xl border border-white/10 bg-[#111114] px-3 py-2 text-xs text-white outline-none focus:border-white/35"
							>
								<option value="">{t('settings.inheritOption')}</option>
								<option value="Spanish">{t('settings.optLangEs')}</option>
								<option value="English">{t('settings.optLangEn')}</option>
								<option value="Auto">{t('settings.optLangAuto')}</option>
							</select>
						</label>
					{/if}
				</div>

				<!-- Opciones avanzadas clave=valor Libretro -->
				<details class="mt-4 rounded-xl border border-white/10 bg-[#111114]/70 p-3">
					<summary class="cursor-pointer select-none text-xs font-bold text-slate-200">
						{t('settings.advancedSummary', { count: Object.keys(selectedOverride.custom_options ?? {}).length })}
					</summary>
					<p class="mt-1.5 text-[11px] text-slate-400">
						{t('settings.advancedDesc', { console: selectedConsole.toUpperCase() })}
					</p>
					{#if selectedOverride.custom_options && Object.keys(selectedOverride.custom_options).length > 0}
						<div class="mt-2.5 space-y-1.5">
							{#each Object.entries(selectedOverride.custom_options) as [k, v]}
								<div class="flex items-center justify-between gap-2 rounded-lg bg-[#0b0b0e] px-2.5 py-1.5 font-mono text-[11px]">
									<span class="truncate text-slate-200">
										<span class="text-[#00d4ff]">{k}</span> = <span class="text-emerald-300">{v}</span>
									</span>
									<button
										type="button"
										onclick={() => removeCustomCoreOption(k)}
										class="shrink-0 rounded bg-rose-500/20 px-2 py-0.5 font-sans text-[10px] font-bold text-rose-300 hover:bg-rose-500/30"
									>
										{t('settings.remove')}
									</button>
								</div>
							{/each}
						</div>
					{/if}
					<div class="mt-3 grid gap-2 sm:grid-cols-[1fr_1fr_auto]">
						<input
							bind:value={customOptKey}
							placeholder="libretro_key"
							class="rounded-lg border border-white/10 bg-[#0b0b0e] px-2.5 py-1.5 font-mono text-xs text-white placeholder-slate-500 outline-none focus:border-white/35"
						/>
						<input
							bind:value={customOptVal}
							placeholder="value"
							class="rounded-lg border border-white/10 bg-[#0b0b0e] px-2.5 py-1.5 font-mono text-xs text-white placeholder-slate-500 outline-none focus:border-white/35"
						/>
						<button
							type="button"
							disabled={!customOptKey.trim()}
							onclick={addCustomCoreOption}
							class="rounded-lg bg-white/15 px-3 py-1.5 text-xs font-bold text-white hover:bg-white/25 disabled:opacity-40"
						>
							{t('settings.add')}
						</button>
					</div>
				</details>

				<!-- Vista previa en vivo de opciones efectivas reales -->
				<details class="mt-2.5 rounded-xl border border-white/10 bg-[#111114]/50 p-3">
					<summary class="cursor-pointer select-none text-xs font-bold text-slate-300">
						{t('settings.effectiveSummary', { count: Object.keys(effectiveOptions).length })}
					</summary>
					<div class="mt-2.5 grid gap-1.5 sm:grid-cols-2">
						{#each Object.entries(effectiveOptions) as [k, v]}
							<div class="flex items-center justify-between gap-2 rounded-lg bg-[#0b0b0e] px-2.5 py-1 font-mono text-[11px]">
								<span class="truncate text-slate-400">{k}</span>
								<span class="shrink-0 font-bold text-[#00d4ff]">{v}</span>
							</div>
						{/each}
					</div>
				</details>
			</div>

			<!-- Caché offline de los 10 motores integrados -->
			<div class="mt-4 flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-white/10 bg-[#0b0b0e] p-4">
				<div class="max-w-2xl">
					<div class="text-sm font-bold text-white">{t('settings.offlineEnginesTitle')}</div>
					<div class="text-xs text-slate-400">{t('settings.offlineEnginesDesc')}</div>
				</div>
				<button
					type="button"
					disabled={precachingCores}
					onclick={precacheWasm}
					class="rounded-xl bg-emerald-500 px-4 py-2 text-xs font-extrabold text-slate-950 hover:bg-emerald-400 disabled:opacity-50"
				>
					{precachingCores ? t('settings.precaching') : t('settings.precacheBtn')}
				</button>
			</div>

			<details class="mt-3 rounded-2xl border border-white/10 bg-[#0b0b0e]/70 p-3.5">
				<summary class="cursor-pointer select-none text-xs font-bold text-slate-300">
					{t('settings.advancedEjsSummary')}
				</summary>
				<label class="mt-3 flex flex-col gap-1 text-xs font-semibold text-slate-400">
					{t('settings.ejsUrl')}
					<input
						bind:value={cfg.general.emulatorjs_data_url}
						placeholder="https://cdn.emulatorjs.org/stable/data/"
						class="rounded-xl border border-white/10 bg-[#0b0b0e] px-3 py-2 font-mono text-xs text-white outline-none focus:border-white/35"
					/>
				</label>
			</details>
		</section>

		<!-- 3. BIOS DEL SISTEMA -->
		<section id="sec-bios" class="scroll-mt-24 rounded-xl border border-white/[0.08] bg-[#111114] p-6">
			<div class="mb-4 flex flex-wrap items-center justify-between gap-3">
				<div>
					<h2 class="text-xl font-extrabold text-white">3. {t('settings.biosTitle')}</h2>
					<p class="mt-1 text-xs text-slate-400">{t('settings.biosDesc')}</p>
				</div>
				<button
					type="button"
					data-bp-focus="true"
					disabled={installingBios}
					onclick={installOpenBios}
					class="bp-focusable flex items-center gap-2 rounded-xl bg-emerald-500 px-4 py-2 text-xs font-extrabold text-slate-950 hover:bg-emerald-400 disabled:opacity-50"
				>
					<Icon name="download" size={15} />
					{installingBios ? t('settings.biosDownloading') : t('settings.biosBtn')}
				</button>
			</div>

			<div class="grid gap-3 md:grid-cols-2">
				{#each biosStatus as b}
					<div class="rounded-2xl border border-white/10 bg-[#0b0b0e] p-4">
						<div class="flex items-center justify-between gap-2">
							<span class="text-sm font-bold text-white">{b.console_name}</span>
							{#if b.status === 'ready_bios'}
								<span class="rounded-md bg-emerald-500/20 px-2 py-0.5 text-[10px] font-bold text-emerald-300">{t('settings.biosReady')}</span>
							{:else if b.status === 'ready_hle'}
								<span class="rounded-md bg-[#00d4ff]/15 px-2 py-0.5 text-[10px] font-bold text-[#00d4ff]">{t('settings.biosReadyHle')}</span>
							{:else}
								<span class="rounded-md bg-amber-500/20 px-2 py-0.5 text-[10px] font-bold text-amber-300">{t('settings.biosMissing')}</span>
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

		<!-- 4. BIBLIOTECA, RUTAS, VERIFICACIÓN Y PORTADAS -->
		<section id="sec-library" class="scroll-mt-24 rounded-xl border border-white/[0.08] bg-[#111114] p-6">
			<div class="mb-4 flex flex-wrap items-start justify-between gap-3">
				<div>
					<h2 class="text-xl font-extrabold text-white">4. {t('settings.libraryTitle')}</h2>
					<p class="mt-1 text-xs text-slate-400">{t('settings.libraryDesc')}</p>
				</div>
				<div class="flex flex-wrap gap-2">
					<button
						type="button"
						data-bp-focus="true"
						onclick={() => (importOpen = true)}
						class="bp-focusable flex items-center gap-2 rounded-xl bg-white px-3.5 py-2 text-xs font-bold text-black hover:bg-zinc-200"
					>
						<Icon name="folder" size={14} /> {t('mylist.importBtn')}
					</button>
					<button
						type="button"
						data-bp-focus="true"
						disabled={scanning}
						onclick={scanLocal}
						class="bp-focusable flex items-center gap-2 rounded-xl border border-white/10 bg-white/10 px-3.5 py-2 text-xs font-bold text-white hover:bg-white/20 disabled:opacity-50"
					>
						<Icon name="folder" size={14} /> {scanning ? t('settings.scanning') : t('settings.scanLocal')}
					</button>
					<button
						type="button"
						data-bp-focus="true"
						disabled={syncing}
						onclick={syncAllDats}
						class="bp-focusable flex items-center gap-2 rounded-xl bg-emerald-500 px-3.5 py-2 text-xs font-extrabold text-slate-950 hover:bg-emerald-400 disabled:opacity-50"
					>
						<Icon name="shield-check" size={14} /> {syncing ? t('settings.syncingDats') : t('settings.syncDats')}
					</button>
					<button
						type="button"
						disabled={repairingCovers}
						onclick={repairAllCovers}
						class="flex items-center gap-2 rounded-xl bg-white px-3.5 py-2 text-xs font-bold text-black hover:bg-zinc-200 disabled:opacity-50"
					>
						<Icon name="sparkles" size={14} /> {repairingCovers ? t('settings.repairingCovers') : t('settings.repairCovers')}
					</button>
					<button
						type="button"
						disabled={syncingOpenVgdb}
						onclick={syncOpenVgdbDb}
						class="flex items-center gap-2 rounded-xl border border-white/10 bg-white/10 px-3.5 py-2 text-xs font-bold text-white hover:bg-white/20 disabled:opacity-50"
					>
						<Icon name="download" size={14} /> {syncingOpenVgdb ? t('settings.syncingOpenVgdb') : t('settings.syncOpenVgdb')}
					</button>
				</div>
			</div>

			<div class="grid gap-4 md:grid-cols-2">
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					{t('settings.romsDir')}
					<input bind:value={cfg.paths.roms_dir} class="rounded-xl border border-white/10 bg-[#0b0b0e] px-3 py-2.5 text-sm text-white outline-none focus:border-white/35" />
				</label>
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					{t('settings.mediaDir')}
					<input bind:value={cfg.paths.media_dir} class="rounded-xl border border-white/10 bg-[#0b0b0e] px-3 py-2.5 text-sm text-white outline-none focus:border-white/35" />
				</label>
				<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
					{t('settings.aria2Path')}
					<input bind:value={cfg.downloads.aria2_path} class="rounded-xl border border-white/10 bg-[#0b0b0e] px-3 py-2.5 text-sm text-white outline-none focus:border-white/35" />
				</label>
				<div class="grid grid-cols-2 gap-3">
					<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
						{t('settings.maxConcurrent')}
						<input type="number" min="1" max="6" bind:value={cfg.downloads.max_concurrent} class="rounded-xl border border-white/10 bg-[#0b0b0e] px-3 py-2.5 text-sm text-white outline-none focus:border-white/35" />
					</label>
					<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
						{t('settings.maxRetries')}
						<input type="number" min="1" max="5" bind:value={cfg.downloads.max_retries} class="rounded-xl border border-white/10 bg-[#0b0b0e] px-3 py-2.5 text-sm text-white outline-none focus:border-white/35" />
					</label>
				</div>
			</div>

			<div class="mt-4 flex flex-wrap gap-x-6 gap-y-2.5 text-sm text-slate-200">
				<label class="flex items-center gap-2"><input type="checkbox" bind:checked={cfg.downloads.verify_after_download} class="accent-white" /> {t('settings.verifyAfter')}</label>
				<label class="flex items-center gap-2"><input type="checkbox" bind:checked={cfg.downloads.auto_rename} class="accent-white" /> {t('settings.autoRename')}</label>
				<label class="flex items-center gap-2"><input type="checkbox" bind:checked={cfg.downloads.auto_organize} class="accent-white" /> {t('settings.autoOrganize')}</label>
				<label class="flex items-center gap-2"><input type="checkbox" bind:checked={cfg.metadata.use_openvgdb} class="accent-white" /> {t('settings.useOpenVgdb')}</label>
				<label class="flex items-center gap-2"><input type="checkbox" bind:checked={cfg.metadata.use_libretro_thumbnails} class="accent-white" /> {t('settings.useLibretroThumbs')}</label>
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

			<!-- Credenciales opcionales plegables -->
			<details class="mt-4 rounded-2xl border border-white/10 bg-[#0b0b0e] p-4">
				<summary class="cursor-pointer select-none text-xs font-bold text-slate-200">
					{t('settings.credentialsSummary')}
				</summary>
				<div class="mt-4 grid gap-4 md:grid-cols-2">
					<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
						ScreenScraper Dev ID
						<input bind:value={cfg.metadata.screenscraper_dev_id} class="rounded-xl border border-white/10 bg-[#0b0b0e] px-3 py-2 text-sm text-white outline-none focus:border-white/35" />
					</label>
					<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
						ScreenScraper Dev Password
						<input type="password" bind:value={cfg.metadata.screenscraper_dev_password} class="rounded-xl border border-white/10 bg-[#0b0b0e] px-3 py-2 text-sm text-white outline-none focus:border-white/35" />
					</label>
					<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
						ScreenScraper User
						<input bind:value={cfg.metadata.screenscraper_user_id} class="rounded-xl border border-white/10 bg-[#0b0b0e] px-3 py-2 text-sm text-white outline-none focus:border-white/35" />
					</label>
					<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
						ScreenScraper Password
						<input type="password" bind:value={cfg.metadata.screenscraper_user_password} class="rounded-xl border border-white/10 bg-[#0b0b0e] px-3 py-2 text-sm text-white outline-none focus:border-white/35" />
					</label>
					<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
						IGDB Client ID (Twitch)
						<input bind:value={cfg.metadata.igdb_client_id} class="rounded-xl border border-white/10 bg-[#0b0b0e] px-3 py-2 text-sm text-white outline-none focus:border-white/35" />
					</label>
					<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
						IGDB Client Secret (Twitch)
						<input type="password" bind:value={cfg.metadata.igdb_client_secret} class="rounded-xl border border-white/10 bg-[#0b0b0e] px-3 py-2 text-sm text-white outline-none focus:border-white/35" />
					</label>
					<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
						TheGamesDB API Key
						<input bind:value={cfg.metadata.thegamesdb_api_key} class="rounded-xl border border-white/10 bg-[#0b0b0e] px-3 py-2 text-sm text-white outline-none focus:border-white/35" />
					</label>
					<label class="flex flex-col gap-1 text-xs font-semibold text-slate-400">
						RetroAPI URL
						<input bind:value={cfg.metadata.retroapi_url} class="rounded-xl border border-white/10 bg-[#0b0b0e] px-3 py-2 text-sm text-white outline-none focus:border-white/35" />
					</label>
				</div>
			</details>

			<!-- Playlists .lpl opcionales plegables -->
			<details class="mt-3 rounded-2xl border border-white/10 bg-[#0b0b0e] p-4">
				<summary class="cursor-pointer select-none text-xs font-bold text-slate-200">
					{t('settings.lplSummary')}
				</summary>
				<div class="mt-3 flex flex-col gap-3">
					<div class="flex flex-wrap items-center justify-between gap-3">
						<p class="text-xs text-slate-400">{t('settings.lplDesc')}</p>
						<button
							type="button"
							disabled={exportingLpl}
							onclick={exportLpl}
							class="rounded-md bg-white px-4 py-2 text-xs font-bold text-black hover:bg-zinc-200 disabled:opacity-50"
						>
							{exportingLpl ? t('settings.exporting') : t('settings.exportLpl')}
						</button>
					</div>
					<div class="flex flex-col gap-2 sm:flex-row">
						<input
							bind:value={lplImportPath}
							placeholder="/path/to/Nintendo - Super Nintendo Entertainment System.lpl"
							class="flex-1 rounded-xl border border-white/10 bg-[#111114] px-3 py-2 font-mono text-xs text-white placeholder-slate-500 outline-none focus:border-white/35"
						/>
						<button
							type="button"
							disabled={importingLpl || !lplImportPath.trim()}
							onclick={importLpl}
							class="rounded-xl border border-white/10 bg-white/10 px-4 py-2 text-xs font-bold text-white hover:bg-white/20 disabled:opacity-50"
						>
							{importingLpl ? t('settings.importing') : t('settings.importLpl')}
						</button>
					</div>
				</div>
			</details>
		</section>

		<!-- 5. FUENTES DE ROMS + FEEDS JSON -->
		<section id="sec-sources" class="scroll-mt-24 rounded-xl border border-white/[0.08] bg-[#111114] p-6">
			<div class="mb-4 flex flex-wrap items-center justify-between gap-3">
				<div>
					<h2 class="text-xl font-extrabold text-white">5. {t('settings.sourcesTitle')}</h2>
					<p class="mt-1 text-xs text-slate-400">{t('settings.sourcesDesc')}</p>
				</div>
				<button
					type="button"
					disabled={loadingHealth}
					onclick={refreshSourcesHealth}
					class="flex items-center gap-1.5 rounded-xl border border-white/10 bg-white/10 px-3.5 py-1.5 text-xs font-bold text-white hover:bg-white/20 disabled:opacity-50"
				>
					<Icon name="refresh" size={14} />
					{loadingHealth ? t('settings.checking') : t('settings.recheckSources')}
				</button>
			</div>

			<div class="grid gap-3 md:grid-cols-2 lg:grid-cols-4">
				{#if health.length === 0 && loadingHealth}
					<div class="col-span-full rounded-2xl border border-white/10 bg-[#0b0b0e] p-4 text-xs text-slate-400">
						{t('settings.checkingBg')}
					</div>
				{:else}
					{#each health as s}
						<div class="rounded-2xl border border-white/10 bg-[#0b0b0e] p-4">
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
				<label class="flex items-center gap-2 text-sm text-slate-200"><input type="checkbox" bind:checked={cfg.sources.enable_archive_org} class="accent-white" /> Archive.org</label>
				<label class="flex items-center gap-2 text-sm text-slate-200"><input type="checkbox" bind:checked={cfg.sources.enable_retrostic} class="accent-white" /> Retrostic CDN</label>
				<label class="flex items-center gap-2 text-sm text-slate-200"><input type="checkbox" bind:checked={cfg.sources.enable_vimm} class="accent-white" /> Vimm's Lair</label>
				<label class="flex items-center gap-2 text-sm text-slate-200"><input type="checkbox" bind:checked={cfg.sources.enable_minerva} class="accent-white" /> Minerva / Myrient API</label>
				<label class="flex items-center gap-2 text-sm text-slate-200"><input type="checkbox" bind:checked={cfg.sources.enable_romsfun} class="accent-white" /> RomsFun</label>
				<label class="flex items-center gap-2 text-sm text-slate-200"><input type="checkbox" bind:checked={cfg.sources.enable_wowroms} class="accent-white" /> WowROMs</label>
				<label class="flex items-center gap-2 text-sm text-slate-200"><input type="checkbox" bind:checked={cfg.sources.enable_lolroms} class="accent-white" /> LoLROMs</label>
				<label class="flex items-center gap-2 text-sm text-slate-200"><input type="checkbox" bind:checked={cfg.sources.wayback_fallback} class="accent-white" /> Wayback</label>
			</div>

			<!-- Feeds JSON personalizados -->
			<div class="mt-6 border-t border-white/10 pt-5">
				<h3 class="text-sm font-extrabold text-white">{t('settings.jsonTitle')}</h3>
				<p class="mt-1 mb-3 text-xs text-slate-400">{t('settings.jsonDesc')}</p>

				<div class="space-y-2.5">
					{#each cfg.sources.json_feeds as feed, i}
						<div class="flex flex-col gap-2 rounded-2xl border border-white/10 bg-[#0b0b0e] p-3.5 sm:flex-row sm:items-center">
							<input type="checkbox" bind:checked={feed.enabled} class="accent-white" />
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
									{t('settings.test')}
								</button>
								<button
									type="button"
									onclick={() => removeJsonFeed(i)}
									class="rounded-xl bg-rose-500/20 px-3 py-1.5 text-xs font-bold text-rose-300 hover:bg-rose-500/30"
								>
									{t('settings.remove')}
								</button>
							</div>
						</div>
					{/each}
				</div>

				<div class="mt-4 grid gap-3 md:grid-cols-[220px_1fr_auto_auto]">
					<input
						bind:value={newFeedName}
						placeholder={t('settings.feedNamePlaceholder')}
						class="rounded-xl border border-white/10 bg-[#0b0b0e] px-3 py-2.5 text-sm text-white placeholder-slate-500 outline-none focus:border-white/35"
					/>
					<input
						bind:value={newFeedUrl}
						placeholder="https://raw.githubusercontent.com/.../roms.json"
						class="rounded-xl border border-white/10 bg-[#0b0b0e] px-3 py-2.5 text-sm font-mono text-white placeholder-slate-500 outline-none focus:border-white/35"
					/>
					<button
						type="button"
						disabled={testingFeed || !newFeedUrl.trim()}
						onclick={() => testFeed(newFeedUrl)}
						class="rounded-xl border border-white/10 bg-white/10 px-4 py-2.5 text-xs font-bold text-white hover:bg-white/20 disabled:opacity-50"
					>
						{testingFeed ? t('settings.testing') : t('settings.test')}
					</button>
					<button
						type="button"
						disabled={!newFeedUrl.trim()}
						onclick={addJsonFeed}
						class="rounded-md bg-white px-4 py-2.5 text-xs font-bold text-black hover:bg-zinc-200 disabled:opacity-50"
					>
						{t('settings.addJson')}
					</button>
				</div>

				{#if feedTestResult}
					<div class="mt-3 rounded-xl border border-[#00d4ff]/30 bg-[#00d4ff]/10 p-3 text-xs text-slate-100">
						<strong>{feedTestResult.message}</strong>
						{#if feedTestResult.sample_titles.length > 0}
							<div class="mt-1 text-slate-300">{t('settings.examples')} {feedTestResult.sample_titles.join(' · ')}</div>
						{/if}
					</div>
				{/if}
			</div>
		</section>

		<!-- 6. ALMACENAMIENTO Y MANTENIMIENTO -->
		<section id="sec-storage" class="scroll-mt-24 rounded-xl border border-white/[0.08] bg-[#111114] p-6">
			<div class="mb-4 flex flex-wrap items-center justify-between gap-3">
				<div>
					<h2 class="text-xl font-extrabold text-white">6. {t('settings.storageTitle')}</h2>
					<p class="mt-1 text-xs text-slate-400">{t('settings.storageDesc')}</p>
				</div>
				<button
					type="button"
					data-bp-focus="true"
					disabled={cleaningStorage}
					onclick={runCleanup}
					class="bp-focusable flex items-center gap-2 rounded-md bg-white px-4 py-2 text-xs font-bold text-black hover:bg-zinc-200 disabled:opacity-50"
				>
					<Icon name="trash" size={15} />
					{cleaningStorage ? t('settings.cleaning') : t('settings.cleanStorage')}
				</button>
			</div>

			{#if storage}
				<div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
					<div class="rounded-2xl border border-white/10 bg-[#0b0b0e] p-4">
						<div class="text-xs font-semibold text-slate-400">{t('settings.romsLibrary')}</div>
						<div class="mt-1 text-xl font-black text-white">{formatBytes(storage.roms_bytes)}</div>
						{#if storage.missing_local_roms > 0}
							<div class="mt-1 text-[11px] font-semibold text-amber-300">{t('settings.orphanPaths', { count: storage.missing_local_roms })}</div>
						{/if}
					</div>
					<div class="rounded-2xl border border-white/10 bg-[#0b0b0e] p-4">
						<div class="text-xs font-semibold text-slate-400">{t('settings.dlTemps')}</div>
						<div class="mt-1 text-xl font-black text-[#00d4ff]">{formatBytes(storage.downloads_temp_bytes)}</div>
						<div class="mt-1 text-[11px] text-slate-400">{t('settings.tempFiles', { count: storage.orphan_parts_count })}</div>
					</div>
					<div class="rounded-2xl border border-white/10 bg-[#0b0b0e] p-4">
						<div class="text-xs font-semibold text-slate-400">{t('settings.offlineMotors')}</div>
						<div class="mt-1 text-xl font-black text-emerald-300">{formatBytes(storage.ejs_cache_bytes)}</div>
					</div>
					<div class="rounded-2xl border border-white/10 bg-[#0b0b0e] p-4">
						<div class="text-xs font-semibold text-slate-400">{t('settings.coversCache')}</div>
						<div class="mt-1 text-xl font-black text-white">{formatBytes(storage.media_bytes)}</div>
					</div>
					<div class="rounded-2xl border border-white/10 bg-[#0b0b0e] p-4">
						<div class="text-xs font-semibold text-slate-400">{t('settings.systemBios')}</div>
						<div class="mt-1 text-xl font-black text-white">{formatBytes(storage.bios_bytes)}</div>
					</div>
					<div class="rounded-2xl border border-white/10 bg-[#0b0b0e] p-4">
						<div class="text-xs font-semibold text-slate-400">{t('settings.sqliteDb')}</div>
						<div class="mt-1 text-xl font-black text-white">{formatBytes(storage.db_bytes)}</div>
					</div>
				</div>
			{:else}
				<div class="text-xs text-slate-400">{t('settings.calculatingDisk')}</div>
			{/if}
		</section>
	{/if}
</div>

<ImportModal
	bind:openModal={importOpen}
	onClose={() => {}}
	onImported={() => void loadStorage()}
/>
