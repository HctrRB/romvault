<script lang="ts">
	import { onDestroy, onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { listen, type UnlistenFn } from '@tauri-apps/api/event';
	import SearchBar from '$lib/components/SearchBar.svelte';
	import Card from '$lib/components/Card.svelte';
	import SkeletonCard from '$lib/components/SkeletonCard.svelte';
	import { api, type PreloadStatus, type RomEntry, type SearchQuery } from '$lib/stores/api';
	import { addToast, libraryState, loadConsolesAndStats } from '$lib/stores/library.svelte';

	let query = $state<SearchQuery>({
		text: '',
		console: 'all',
		region: 'all',
		language: 'all',
		year: null,
		source: 'all',
		only_local: false,
		only_favorites: false,
		limit: 60
	});

	let results = $state<RomEntry[]>([]);
	let loading = $state(false);
	let loadingRemote = $state(false);
	let hasSearched = $state(false);
	let preload = $state<PreloadStatus | null>(null);
	let debounceTimer: ReturnType<typeof setTimeout> | null = null;
	let unlistenPreload: UnlistenFn | null = null;
	let activeSearchToken = 0;

	let suggestions = $derived(
		Array.from(
			new Set(
				results
					.map((r) => r.clean_title)
					.filter((t) => t.toLowerCase().includes(query.text.trim().toLowerCase()))
			)
		).slice(0, 8)
	);

	function handleInstantInput(q: SearchQuery) {
		if (debounceTimer) clearTimeout(debounceTimer);
		debounceTimer = setTimeout(() => {
			void runInstantLocal(q);
		}, 140);
	}

	async function runInstantLocal(q: SearchQuery) {
		const token = ++activeSearchToken;
		hasSearched = true;
		const cleanQuery: SearchQuery = {
			...q,
			year: q.year ? Number(q.year) : null
		};
		try {
			const hits = await api.searchLocalRoms(cleanQuery);
			if (token === activeSearchToken) {
				results = hits;
			}
		} catch (e) {
			console.warn('Error en búsqueda instantánea:', e);
		}
	}

	async function runSearch(q: SearchQuery, forceRemote = false) {
		if (debounceTimer) {
			clearTimeout(debounceTimer);
			debounceTimer = null;
		}
		const token = ++activeSearchToken;
		hasSearched = true;
		const cleanQuery: SearchQuery = {
			...q,
			year: q.year ? Number(q.year) : null
		};

		// 1. Resultados locales + RAM precargada al instante (<10 ms)
		let localHits: RomEntry[] = [];
		try {
			localHits = await api.searchLocalRoms(cleanQuery);
			if (token === activeSearchToken) results = localHits;
		} catch (e) {
			console.warn('Error en búsqueda local:', e);
		}

		// 2. Consultar fuentes remotas en paralelo (timeout 3.5s por fuente)
		const shouldQueryRemote =
			!cleanQuery.only_local &&
			!cleanQuery.only_favorites &&
			(forceRemote || cleanQuery.text.trim().length > 0 || localHits.length < 12 || (cleanQuery.source && cleanQuery.source !== 'all'));

		if (!shouldQueryRemote) {
			loading = false;
			loadingRemote = false;
			return;
		}

		if (localHits.length === 0) loading = true;
		loadingRemote = true;
		try {
			const remoteHits = await api.searchRoms(cleanQuery);
			if (token === activeSearchToken) results = remoteHits;
		} catch (e) {
			addToast(`Error en búsqueda online: ${e}`, 'error');
		} finally {
			if (token === activeSearchToken) {
				loading = false;
				loadingRemote = false;
			}
		}
	}

	function openRom(rom: RomEntry) {
		libraryState.selectedRom = rom;
		goto(`/detail/${encodeURIComponent(rom.id)}`);
	}

	onMount(async () => {
		await loadConsolesAndStats();
		api.getPreloadStatus().then((s) => (preload = s)).catch(() => {});
		listen<PreloadStatus>('catalog-preload-progress', (ev) => {
			preload = ev.payload;
		})
			.then((fn) => (unlistenPreload = fn))
			.catch(() => {});

		const urlConsole = page.url.searchParams.get('console');
		const urlText = page.url.searchParams.get('q');
		if (urlConsole) query.console = urlConsole;
		if (urlText) query.text = urlText;
		await runSearch(query, false);
	});

	onDestroy(() => {
		if (debounceTimer) clearTimeout(debounceTimer);
		if (unlistenPreload) unlistenPreload();
	});
</script>

<div class="mx-auto flex max-w-[1800px] flex-col gap-8 px-6 pb-12 pt-24 lg:px-10">
	<div class="flex flex-wrap items-end justify-between gap-4">
		<div class="flex flex-col gap-1">
			<div class="flex flex-wrap items-center gap-3">
				<h1 class="text-3xl font-black tracking-tight text-white lg:text-4xl">Explorar y buscar ROMs</h1>
				{#if preload?.running}
					<span class="rounded-full border border-[#00d4ff]/35 bg-[#00d4ff]/15 px-3 py-1 text-[11px] font-bold text-[#00d4ff]">
						Precargando catálogo… ({preload.completed_steps}/{preload.total_steps})
					</span>
				{:else if preload?.done}
					<span class="rounded-full border border-emerald-400/30 bg-emerald-500/15 px-3 py-1 text-[11px] font-bold text-emerald-300">
						Catálogo precargado
					</span>
				{/if}
			</div>
			<p class="text-sm text-slate-400">
				Búsqueda instantánea (SQLite + RAM precargada) + 8 fuentes online en paralelo: FC2 JSON, Retrostic CDN, Archive.org, Minerva/Myrient API, Vimm's Lair, RomsFun, WowROMs y LoLROMs.
			</p>
		</div>
		<button
			type="button"
			disabled={loadingRemote}
			onclick={() => runSearch(query, true)}
			class="rounded-xl border border-[#00d4ff]/30 bg-[#00d4ff]/15 px-4 py-2 text-xs font-extrabold text-[#00d4ff] hover:bg-[#00d4ff] hover:text-slate-950 disabled:opacity-50"
		>
			{loadingRemote ? 'Actualizando online…' : 'Buscar en fuentes online'}
		</button>
	</div>

	<SearchBar consoles={libraryState.consoles} bind:query loading={loading} {suggestions} onSearch={(q) => runSearch(q, true)} onInput={handleInstantInput} />

	<div class="flex items-center justify-between text-sm text-slate-400">
		<span>
			{#if loading}
				Consultando fuentes…
			{:else if hasSearched}
				<strong class="text-white">{results.length}</strong> resultados encontrados
				{#if loadingRemote}
					<span class="ml-2 text-xs font-semibold text-[#00d4ff]">· Actualizando desde fuentes online…</span>
				{/if}
			{/if}
		</span>
	</div>

	{#if loading}
		<div class="grid grid-cols-1 justify-items-center gap-6 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 2xl:grid-cols-5">
			{#each Array(10) as _}
				<SkeletonCard />
			{/each}
		</div>
	{:else if results.length === 0}
		<div class="flex flex-col items-center justify-center gap-2 rounded-3xl border border-dashed border-white/10 bg-white/[0.02] py-20 text-center">
			<p class="text-lg font-bold text-slate-200">No se encontraron ROMs con esos filtros</p>
			<p class="text-sm text-slate-400">Prueba quitando el filtro de región o escribiendo parte del título.</p>
		</div>
	{:else}
		<div class="grid grid-cols-1 justify-items-center gap-6 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 2xl:grid-cols-5">
			{#each results as rom (rom.id)}
				<Card {rom} onclick={openRom} />
			{/each}
		</div>
	{/if}
</div>
