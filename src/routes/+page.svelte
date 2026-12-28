<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import ShelfRow from '$lib/components/ShelfRow.svelte';
	import Icon from '$lib/components/Icon.svelte';
	import BrandLogo from '$lib/components/BrandLogo.svelte';
	import { api, resolveMediaSrc, type RomEntry } from '$lib/stores/api';
	import { t } from '$lib/stores/i18n.svelte';
	import {
		addToast,
		consoleMetaById,
		libraryState,
		loadConsolesAndStats,
		loadHomeShelves,
		updateRomInShelves
	} from '$lib/stores/library.svelte';

	let hero = $derived(libraryState.featured);
	let heroMeta = $derived(hero ? consoleMetaById(hero.console) : undefined);
	let heroBg = $derived(
		hero ? resolveMediaSrc(hero.screenshot_local ?? hero.boxart_local, hero.screenshot_url ?? hero.boxart_url) : null
	);

	onMount(() => {
		void Promise.all([loadConsolesAndStats(), loadHomeShelves()]);
	});

	function openRom(rom: RomEntry) {
		libraryState.selectedRom = rom;
		goto(`/detail/${encodeURIComponent(rom.id)}`);
	}

	function playNow(rom: RomEntry) {
		libraryState.selectedRom = rom;
		goto(`/play/${encodeURIComponent(rom.id)}`);
	}

	async function toggleHeroFav(rom: RomEntry) {
		try {
			const fav = await api.toggleFavorite(rom.id);
			updateRomInShelves({ ...rom, is_favorite: fav });
			addToast(fav ? t('card.addedFav') : t('card.removedFav'), 'info');
		} catch (e) {
			addToast(String(e), 'error');
		}
	}

	function shelfTitle(id: string, fallback: string): string {
		if (id === 'downloading') return t('home.shelf.downloading');
		if (id === 'recents') return t('home.shelf.recents');
		return fallback;
	}

	function shelfSubtitle(id: string, fallback: string | null): string | null {
		if (id === 'downloading') return t('home.shelf.downloadingSub');
		if (id === 'recents') return t('home.shelf.recentsSub');
		return fallback;
	}
</script>

<div class="flex flex-col gap-8 pb-16">
	<!-- Billboard cinematográfico full-bleed estilo Max / HBO -->
	<section class="relative flex min-h-[54vh] items-end overflow-hidden bg-[#060608] pt-20 lg:min-h-[60vh]">
		{#if heroBg}
			<img
				src={heroBg}
				alt=""
				decoding="async"
				class="pointer-events-none absolute inset-0 h-full w-full object-cover object-center opacity-32"
			/>
		{/if}
		<div
			class="pointer-events-none absolute inset-0"
			style="background: linear-gradient(90deg, #060608 0%, rgba(6,6,8,0.88) 44%, rgba(6,6,8,0.28) 100%), linear-gradient(0deg, #060608 0%, rgba(6,6,8,0.2) 48%, rgba(6,6,8,0.72) 100%);"
		></div>

		<div class="relative z-10 mx-auto w-full max-w-[1800px] px-6 pb-10 pt-10 lg:px-10">
			{#if hero}
				<div class="flex max-w-2xl flex-col gap-4">
					<div class="flex flex-wrap items-center gap-2.5 text-xs font-medium tracking-wide text-zinc-400">
						<span class="font-semibold uppercase tracking-[0.16em] text-white">
							{heroMeta?.name ?? hero.console.toUpperCase()}
						</span>
						{#if hero.year}
							<span>·</span>
							<span>{hero.year}</span>
						{/if}
						{#if hero.region}
							<span>·</span>
							<span>{hero.region}</span>
						{/if}
						{#if (hero.disc_count ?? 1) > 1}
							<span>·</span>
							<span>{hero.disc_count}D</span>
						{/if}
						{#if hero.local_path}
							<span>·</span>
							<span class="text-zinc-200">{t('card.ready')}</span>
						{/if}
					</div>

					<h1 class="text-4xl font-bold leading-[1.06] tracking-tight text-white md:text-5xl xl:text-6xl">
						{hero.clean_title}
					</h1>

					{#if hero.description}
						<p class="max-w-xl line-clamp-3 text-sm leading-relaxed text-zinc-300 lg:text-base">
							{hero.description}
						</p>
					{/if}

					<div class="flex flex-wrap items-center gap-3 pt-2">
						<button
							type="button"
							data-bp-focus="true"
							onclick={() => playNow(hero)}
							class="bp-focusable flex items-center gap-2.5 rounded-md bg-white px-7 py-3.5 text-sm font-bold text-black transition hover:bg-zinc-200 lg:text-base"
						>
							<Icon name="play" size={19} />
							<span>{hero.local_path ? t('home.playNow') : t('home.playOneClick')}</span>
						</button>

						<button
							type="button"
							data-bp-focus="true"
							onclick={() => openRom(hero)}
							class="bp-focusable flex items-center gap-2 rounded-md bg-white/[0.12] px-6 py-3.5 text-sm font-semibold text-white transition hover:bg-white/[0.2] lg:text-base"
						>
							{t('home.moreInfo')}
						</button>

						<button
							type="button"
							data-bp-focus="true"
							onclick={() => toggleHeroFav(hero)}
							class="bp-focusable flex h-12 w-12 items-center justify-center rounded-md border border-white/[0.14] bg-black/40 transition hover:bg-white/[0.1] {hero.is_favorite ? 'text-white' : 'text-zinc-300'}"
							title={t('home.favTitle')}
						>
							<Icon name={hero.is_favorite ? 'heart-filled' : 'heart'} size={19} />
						</button>

						<button
							type="button"
							data-bp-focus="true"
							onclick={() => loadHomeShelves(true)}
							class="bp-focusable flex h-12 w-12 items-center justify-center rounded-md border border-white/[0.1] bg-black/35 text-zinc-400 transition hover:bg-white/[0.1] hover:text-white"
							title={t('downloads.refresh')}
						>
							<Icon name="refresh" size={16} />
						</button>
					</div>
				</div>
			{:else}
				<div class="max-w-2xl py-12">
					<div class="mb-4 flex items-center gap-3.5">
						<BrandLogo size={42} showWordmark={false} />
						<h1 class="text-4xl font-bold tracking-tight text-white md:text-5xl">
							{t('home.heroLoadingTitle')}<span class="font-normal text-zinc-400">{t('home.heroLoadingAccent')}</span>
						</h1>
					</div>
					<p class="mt-3 text-base text-zinc-400">
						{t('home.heroLoadingDesc')}
					</p>
				</div>
			{/if}
		</div>
	</section>

	<!-- Barra editorial de consolas + métricas discretas -->
	<section class="mx-auto w-full max-w-[1800px] border-b border-white/[0.08] px-6 lg:px-10">
		<div class="flex items-center justify-between gap-6">
			<div class="shelf-scroll flex items-center gap-6 overflow-x-auto py-1">
				<button
					type="button"
					data-bp-focus="true"
					onclick={() => goto('/search')}
					class="bp-focusable relative shrink-0 rounded-sm py-3 text-xs font-semibold tracking-wide text-white transition"
				>
					<span>{t('search.allConsoles')}</span>
					<span class="absolute inset-x-0 bottom-0 h-[2px] bg-white"></span>
				</button>
				{#each libraryState.consoles as c}
					<button
						type="button"
						data-bp-focus="true"
						onclick={() => goto(`/search?console=${c.id}`)}
						class="bp-focusable shrink-0 rounded-sm py-3 text-xs font-medium tracking-wide text-zinc-400 transition hover:text-white"
					>
						{c.name}
					</button>
				{/each}
			</div>

			{#if libraryState.stats}
				<div class="hidden shrink-0 items-center gap-4 text-xs text-zinc-500 xl:flex">
					<span><strong class="font-semibold text-zinc-200 tabular-nums">{libraryState.stats.total_indexed}</strong> {t('home.indexed')}</span>
					<span>·</span>
					<span><strong class="font-semibold text-zinc-200 tabular-nums">{libraryState.stats.local_count}</strong> {t('home.offlineReady')}</span>
					<span>·</span>
					<span><strong class="font-semibold text-zinc-200 tabular-nums">{libraryState.stats.favorites_count}</strong> {t('home.inMyList')}</span>
				</div>
			{/if}
		</div>
	</section>

	<!-- Estantes horizontales -->
	<div class="flex flex-col gap-10">
		{#if libraryState.loadingHome && libraryState.shelves.length === 0}
			<ShelfRow title="Super Nintendo" subtitle={t('home.connecting')} items={[]} loading={true} />
			<ShelfRow title="Game Boy Advance" subtitle={t('home.connecting')} items={[]} loading={true} />
			<ShelfRow title="PlayStation" subtitle={t('home.connecting')} items={[]} loading={true} />
		{:else}
			{#each libraryState.shelves as shelf (shelf.id)}
				<ShelfRow
					title={shelfTitle(shelf.id, shelf.title)}
					subtitle={shelfSubtitle(shelf.id, shelf.subtitle)}
					accentColor={shelf.accent_color}
					items={shelf.items}
					onSelectRom={openRom}
					onViewAll={shelf.console ? () => goto(`/search?console=${shelf.console}`) : undefined}
				/>
			{/each}
		{/if}
	</div>
</div>
