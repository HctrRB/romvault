<script lang="ts">
	import { onDestroy, onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { listen, type UnlistenFn } from '@tauri-apps/api/event';
	import SearchBar from '$lib/components/SearchBar.svelte';
	import Card from '$lib/components/Card.svelte';
	import SkeletonCard from '$lib/components/SkeletonCard.svelte';
	import Icon from '$lib/components/Icon.svelte';
	import { api, type PreloadStatus, type RomEntry, type SearchQuery } from '$lib/stores/api';
	import { t } from '$lib/stores/i18n.svelte';
	import { addToast, libraryState, loadConsolesAndStats } from '$lib/stores/library.svelte';

	const PAGE_SIZE = 60;

	let query = $state<SearchQuery>({
		text: '',
		console: 'all',
		region: 'all',
		language: 'all',
		year: null,
		source: 'all',
		only_local: false,
		only_favorites: false,
		page: 1,
		page_size: PAGE_SIZE,
		sort_by: 'title_asc'
	});

	let results = $state<RomEntry[]>([]);
	let totalResults = $state(0);
	let currentPage = $state(1);
	let totalPages = $state(1);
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
					.filter((title) => title.toLowerCase().includes(query.text.trim().toLowerCase()))
			)
		).slice(0, 8)
	);

	let rangeFrom = $derived(totalResults === 0 ? 0 : (currentPage - 1) * PAGE_SIZE + 1);
	let rangeTo = $derived(Math.min(totalResults, currentPage * PAGE_SIZE));

	let pageNumbers = $derived.by(() => {
		const out: (number | 'dots')[] = [];
		if (totalPages <= 9) {
			for (let i = 1; i <= totalPages; i++) out.push(i);
			return out;
		}
		out.push(1);
		if (currentPage > 4) out.push('dots');
		const start = Math.max(2, currentPage - 2);
		const end = Math.min(totalPages - 1, currentPage + 2);
		for (let i = start; i <= end; i++) out.push(i);
		if (currentPage < totalPages - 3) out.push('dots');
		out.push(totalPages);
		return out;
	});

	function handleInstantInput(q: SearchQuery) {
		if (debounceTimer) clearTimeout(debounceTimer);
		debounceTimer = setTimeout(() => {
			query.page = 1;
			void runInstantLocal({ ...q, page: 1, page_size: PAGE_SIZE });
		}, 140);
	}

	async function runInstantLocal(q: SearchQuery) {
		const token = ++activeSearchToken;
		hasSearched = true;
		const cleanQuery: SearchQuery = {
			...q,
			year: q.year ? Number(q.year) : null,
			page: q.page ?? 1,
			page_size: PAGE_SIZE
		};
		try {
			const res = await api.searchLocalRomsPaged(cleanQuery);
			if (token === activeSearchToken) {
				results = res.items;
				totalResults = res.total;
				currentPage = res.page;
				totalPages = res.total_pages;
			}
		} catch (e) {
			console.warn('Error en búsqueda instantánea:', e);
		}
	}

	async function runSearch(q: SearchQuery, forceRemote = false, resetPage = true) {
		if (debounceTimer) {
			clearTimeout(debounceTimer);
			debounceTimer = null;
		}
		const targetPage = resetPage ? 1 : (q.page ?? currentPage);
		query.page = targetPage;

		const token = ++activeSearchToken;
		hasSearched = true;
		const cleanQuery: SearchQuery = {
			...q,
			year: q.year ? Number(q.year) : null,
			page: targetPage,
			page_size: PAGE_SIZE
		};

		// 1. Resultados locales + RAM precargada al instante (<10 ms)
		let localTotal = 0;
		try {
			const localRes = await api.searchLocalRomsPaged(cleanQuery);
			if (token === activeSearchToken) {
				results = localRes.items;
				totalResults = localRes.total;
				currentPage = localRes.page;
				totalPages = localRes.total_pages;
				localTotal = localRes.total;
			}
		} catch (e) {
			console.warn('Error en búsqueda local:', e);
		}

		// 2. Consultar fuentes remotas en paralelo solo cuando corresponde (no al cambiar de página en catálogo local)
		const shouldQueryRemote =
			!cleanQuery.only_local &&
			!cleanQuery.only_favorites &&
			(forceRemote ||
				(resetPage &&
					(cleanQuery.text.trim().length > 0 ||
						localTotal < 12 ||
						(cleanQuery.source && cleanQuery.source !== 'all'))));

		if (!shouldQueryRemote) {
			loading = false;
			loadingRemote = false;
			return;
		}

		if (localTotal === 0) loading = true;
		loadingRemote = true;
		try {
			const remoteRes = await api.searchRomsPaged(cleanQuery);
			if (token === activeSearchToken) {
				results = remoteRes.items;
				totalResults = remoteRes.total;
				currentPage = remoteRes.page;
				totalPages = remoteRes.total_pages;
			}
		} catch (e) {
			addToast(`Error en búsqueda online: ${e}`, 'error');
		} finally {
			if (token === activeSearchToken) {
				loading = false;
				loadingRemote = false;
			}
		}
	}

	async function goToPage(p: number) {
		const target = Math.max(1, Math.min(totalPages, p));
		if (target === currentPage) return;
		query.page = target;
		await runSearch({ ...query, page: target }, false, false);
		window.scrollTo({ top: 0, behavior: 'smooth' });
	}

	function openRom(rom: RomEntry) {
		libraryState.selectedRom = rom;
		goto(`/detail/${encodeURIComponent(rom.id)}`);
	}

	onMount(async () => {
		await loadConsolesAndStats();
		api.getPreloadStatus()
			.then((s) => (preload = s))
			.catch(() => {});
		listen<PreloadStatus>('catalog-preload-progress', (ev) => {
			preload = ev.payload;
			if (ev.payload.done && !loadingRemote) {
				void runInstantLocal({ ...query, page: currentPage, page_size: PAGE_SIZE });
			}
		})
			.then((fn) => (unlistenPreload = fn))
			.catch(() => {});

		const urlConsole = page.url.searchParams.get('console');
		const urlText = page.url.searchParams.get('q');
		if (urlConsole) query.console = urlConsole;
		if (urlText) query.text = urlText;
		await runSearch(query, false, true);
	});

	onDestroy(() => {
		if (debounceTimer) clearTimeout(debounceTimer);
		if (unlistenPreload) unlistenPreload();
	});
</script>

<div class="mx-auto flex max-w-[1800px] flex-col gap-7 px-6 pb-16 pt-24 lg:px-10">
	<div class="flex flex-wrap items-end justify-between gap-4">
		<div class="flex flex-col gap-1">
			<div class="flex flex-wrap items-center gap-3">
				<h1 class="text-3xl font-black tracking-tight text-white lg:text-4xl">{t('search.title')}</h1>
				{#if preload?.running}
					<span class="rounded-full border border-[#00d4ff]/35 bg-[#00d4ff]/15 px-3 py-1 text-[11px] font-bold text-[#00d4ff]">
						{t('search.preloading', { done: preload.completed_steps, total: preload.total_steps })}
					</span>
				{:else if preload?.done}
					<span class="rounded-full border border-emerald-400/30 bg-emerald-500/15 px-3 py-1 text-[11px] font-bold text-emerald-300">
						{t('search.preloaded')}
					</span>
				{/if}
			</div>
			<p class="text-sm text-slate-400">
				{t('search.subtitle')}
			</p>
		</div>
		<button
			type="button"
			disabled={loadingRemote}
			onclick={() => runSearch(query, true, true)}
			class="rounded-xl border border-[#00d4ff]/30 bg-[#00d4ff]/15 px-4 py-2 text-xs font-extrabold text-[#00d4ff] hover:bg-[#00d4ff] hover:text-slate-950 disabled:opacity-50"
		>
			{loadingRemote ? t('search.updatingOnline') : t('search.refreshOnline')}
		</button>
	</div>

	<SearchBar
		consoles={libraryState.consoles}
		bind:query
		{loading}
		{suggestions}
		onSearch={(q) => runSearch(q, q.text.trim().length > 0 || (q.source !== undefined && q.source !== 'all'), true)}
		onInput={handleInstantInput}
	/>

	<!-- Barra superior de contador + paginación rápida -->
	<div class="flex flex-wrap items-center justify-between gap-3 text-sm text-slate-400">
		<span>
			{#if loading}
				{t('search.querying')}
			{:else if hasSearched}
				<strong class="text-white">{t('search.showingRange', { from: rangeFrom, to: rangeTo, total: totalResults })}</strong>
				{#if totalPages > 1}
					<span class="ml-2 text-xs text-slate-400">· {t('search.pageOf', { page: currentPage, pages: totalPages })}</span>
				{/if}
				{#if loadingRemote}
					<span class="ml-2 text-xs font-semibold text-[#00d4ff]">{t('search.updatingSuffix')}</span>
				{/if}
			{/if}
		</span>

		{#if totalPages > 1 && !loading}
			<div class="flex items-center gap-1.5">
				<button
					type="button"
					disabled={currentPage <= 1}
					onclick={() => goToPage(currentPage - 1)}
					class="flex items-center gap-1 rounded-xl border border-white/10 bg-[#151728] px-3 py-1.5 text-xs font-bold text-slate-200 hover:border-[#00d4ff]/50 hover:text-white disabled:opacity-40"
				>
					<Icon name="chevron-left" size={14} />
					<span>{t('search.prevPage')}</span>
				</button>
				<span class="px-2 text-xs font-bold text-slate-300">{currentPage} / {totalPages}</span>
				<button
					type="button"
					disabled={currentPage >= totalPages}
					onclick={() => goToPage(currentPage + 1)}
					class="flex items-center gap-1 rounded-xl border border-white/10 bg-[#151728] px-3 py-1.5 text-xs font-bold text-slate-200 hover:border-[#00d4ff]/50 hover:text-white disabled:opacity-40"
				>
					<span>{t('search.nextPage')}</span>
					<Icon name="chevron-right" size={14} />
				</button>
			</div>
		{/if}
	</div>

	{#if loading}
		<div class="grid grid-cols-1 justify-items-center gap-6 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 2xl:grid-cols-5">
			{#each Array(10) as _}
				<SkeletonCard />
			{/each}
		</div>
	{:else if results.length === 0}
		<div class="flex flex-col items-center justify-center gap-2 rounded-3xl border border-dashed border-white/10 bg-white/[0.02] py-20 text-center">
			<p class="text-lg font-bold text-slate-200">{t('search.noResults')}</p>
			<p class="text-sm text-slate-400">{t('search.noResultsHint')}</p>
		</div>
	{:else}
		<div class="grid grid-cols-1 justify-items-center gap-6 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 2xl:grid-cols-5">
			{#each results as rom (rom.id)}
				<Card {rom} onclick={openRom} />
			{/each}
		</div>

		<!-- Paginación completa inferior -->
		{#if totalPages > 1}
			<nav class="mt-4 flex flex-wrap items-center justify-center gap-2">
				<button
					type="button"
					data-bp-focus="true"
					disabled={currentPage <= 1}
					onclick={() => goToPage(currentPage - 1)}
					class="bp-focusable flex items-center gap-1.5 rounded-xl border border-white/10 bg-[#151728] px-4 py-2 text-xs font-bold text-slate-200 hover:border-[#00d4ff]/50 hover:text-white disabled:opacity-40"
				>
					<Icon name="chevron-left" size={15} />
					<span>{t('search.prevPage')}</span>
				</button>

				{#each pageNumbers as item}
					{#if item === 'dots'}
						<span class="px-2 text-xs font-bold text-slate-500">…</span>
					{:else}
						<button
							type="button"
							data-bp-focus="true"
							onclick={() => goToPage(item)}
							class="bp-focusable min-w-9 rounded-xl border px-3 py-2 text-xs font-extrabold transition {item === currentPage
								? 'border-[#00d4ff] bg-[#00d4ff] text-slate-950 shadow-lg shadow-[#00d4ff]/25'
								: 'border-white/10 bg-[#151728] text-slate-200 hover:border-[#00d4ff]/50 hover:text-white'}"
						>
							{item}
						</button>
					{/if}
				{/each}

				<button
					type="button"
					data-bp-focus="true"
					disabled={currentPage >= totalPages}
					onclick={() => goToPage(currentPage + 1)}
					class="bp-focusable flex items-center gap-1.5 rounded-xl border border-white/10 bg-[#151728] px-4 py-2 text-xs font-bold text-slate-200 hover:border-[#00d4ff]/50 hover:text-white disabled:opacity-40"
				>
					<span>{t('search.nextPage')}</span>
					<Icon name="chevron-right" size={15} />
				</button>
			</nav>
		{/if}
	{/if}
</div>
