<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import ShelfRow from '$lib/components/ShelfRow.svelte';
	import Icon from '$lib/components/Icon.svelte';
	import { api, resolveMediaSrc, WASM_CONSOLES, type RomEntry } from '$lib/stores/api';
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
	let heroPoster = $derived(hero ? resolveMediaSrc(hero.boxart_local, hero.boxart_url) : null);
	let heroBg = $derived(
		hero ? resolveMediaSrc(hero.screenshot_local ?? hero.boxart_local, hero.screenshot_url ?? hero.boxart_url) : null
	);
	let isWasm = $derived(hero ? WASM_CONSOLES.includes(hero.console) : false);

	onMount(async () => {
		await loadConsolesAndStats();
		await loadHomeShelves();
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
			addToast(fav ? 'Añadida a Mi Lista' : 'Quitada de Mi Lista', 'info');
		} catch (e) {
			addToast(String(e), 'error');
		}
	}
</script>

<div class="flex flex-col gap-10 pb-16">
	<!-- Billboard Hero estilo Netflix -->
	<section class="relative min-h-[60vh] overflow-hidden bg-[#07080f] pt-20 lg:min-h-[68vh]">
		{#if heroBg}
			<img
				src={heroBg}
				alt=""
				decoding="async"
				class="pointer-events-none absolute inset-0 h-full w-full object-cover opacity-22"
			/>
		{/if}
		<div class="pointer-events-none absolute inset-0 bg-gradient-to-r from-[#07080f] via-[#0b0c15]/92 to-[#0b0c15]/50"></div>
		<div class="pointer-events-none absolute inset-0 bg-gradient-to-t from-[#0b0c15] via-transparent to-[#07080f]/75"></div>

		<div class="relative z-10 mx-auto grid max-w-[1800px] grid-cols-1 items-center gap-10 px-6 py-10 lg:grid-cols-[1fr_320px] lg:px-10 xl:grid-cols-[1fr_360px]">
			{#if hero}
				<div class="flex flex-col gap-5">
					<div class="flex flex-wrap items-center gap-2">
						<span class="rounded-md bg-[#e50914] px-2.5 py-0.5 text-[11px] font-black uppercase tracking-widest text-white">
							Destacado
						</span>
						<span
							class="rounded-md px-2.5 py-0.5 text-xs font-extrabold uppercase tracking-wider"
							style="background: {(heroMeta?.accent_color ?? '#00d4ff')}26; color: {heroMeta?.accent_color ?? '#00d4ff'};"
						>
							{heroMeta?.name ?? hero.console.toUpperCase()}
						</span>
						{#if isWasm}
							<span class="rounded-md border border-[#00d4ff]/40 bg-[#00d4ff]/15 px-2.5 py-0.5 text-xs font-bold text-[#00d4ff]">
								Motor WASM integrado
							</span>
						{:else}
							<span class="rounded-md border border-indigo-400/40 bg-indigo-500/15 px-2.5 py-0.5 text-xs font-bold text-indigo-300">
								Motor GL integrado
							</span>
						{/if}
						{#if hero.region}
							<span class="rounded-md bg-white/10 px-2 py-0.5 text-xs font-semibold text-slate-200">{hero.region}</span>
						{/if}
						{#if hero.year}
							<span class="rounded-md bg-white/10 px-2 py-0.5 text-xs font-semibold text-slate-200">{hero.year}</span>
						{/if}
					</div>

					<h1 class="max-w-3xl text-4xl font-black leading-[1.05] tracking-tight text-white md:text-6xl xl:text-7xl">
						{hero.clean_title}
					</h1>

					<p class="max-w-2xl line-clamp-3 text-base leading-relaxed text-slate-300 lg:text-lg">
						{hero.description ?? `Disponible en ${hero.available_regions && hero.available_regions.length > 1 ? `${hero.available_regions.length} regiones` : (hero.region ?? 'Global')} con selección automática de la fuente más rápida. Pulsa Jugar ahora para descargar y arrancar dentro de ROMVault.`}
					</p>

					<div class="flex flex-wrap items-center gap-3 pt-1">
						<button
							type="button"
							data-bp-focus="true"
							onclick={() => playNow(hero)}
							class="bp-focusable flex items-center gap-2.5 rounded-xl bg-white px-8 py-4 text-lg font-black text-slate-950 shadow-2xl transition hover:scale-[1.02] hover:bg-[#00d4ff]"
						>
							<Icon name="play" size={22} />
							<span>{hero.local_path ? 'Jugar ahora' : 'Jugar en un clic'}</span>
						</button>

						<button
							type="button"
							data-bp-focus="true"
							onclick={() => openRom(hero)}
							class="bp-focusable flex items-center gap-2 rounded-xl bg-[#1a1d32]/92 px-7 py-4 text-base font-bold text-white transition hover:bg-[#252946]"
						>
							Más información
						</button>

						<button
							type="button"
							data-bp-focus="true"
							onclick={() => toggleHeroFav(hero)}
							class="bp-focusable flex h-14 w-14 items-center justify-center rounded-xl border border-white/15 bg-[#151728]/92 transition hover:bg-white/15 {hero.is_favorite ? 'text-rose-400' : 'text-white'}"
							title="Añadir o quitar de Mi Lista"
						>
							<Icon name={hero.is_favorite ? 'heart-filled' : 'heart'} size={22} />
						</button>

						<button
							type="button"
							data-bp-focus="true"
							onclick={() => loadHomeShelves(true)}
							class="bp-focusable flex h-14 items-center gap-2 rounded-xl border border-white/10 bg-[#151728]/92 px-4 text-sm font-semibold text-slate-300 transition hover:bg-white/10 hover:text-white"
						>
							<Icon name="refresh" size={17} />
						</button>
					</div>

					{#if libraryState.stats}
						<div class="flex flex-wrap gap-6 pt-2 text-xs font-semibold text-slate-400">
							<span><strong class="text-white">{libraryState.stats.total_indexed}</strong> juegos indexados</span>
							<span><strong class="text-emerald-300">{libraryState.stats.local_count}</strong> listos offline</span>
							<span><strong class="text-[#00d4ff]">{libraryState.stats.verified_count}</strong> verificados DAT</span>
							<span><strong class="text-rose-300">{libraryState.stats.favorites_count}</strong> en Mi Lista</span>
						</div>
					{/if}
				</div>

				<!-- Póster flotante derecho -->
				<div class="hidden justify-end lg:flex">
					<button
						type="button"
						onclick={() => openRom(hero)}
						class="group relative w-72 overflow-hidden rounded-3xl border border-white/15 bg-[#101220] shadow-[0_30px_70px_-15px_rgba(0,0,0,0.9)] transition duration-300 hover:scale-[1.03] xl:w-80"
					>
						{#if heroPoster}
							<img src={heroPoster} alt={hero.clean_title} class="aspect-[3/4] w-full object-contain bg-[#090a12] p-2" />
						{:else}
							<div class="flex aspect-[3/4] w-full items-center justify-center p-8 text-center text-2xl font-black text-white">
								{hero.clean_title}
							</div>
						{/if}
					</button>
				</div>
			{:else}
				<div class="max-w-2xl py-16">
					<h1 class="text-5xl font-black tracking-tight text-white md:text-6xl">
						El Netflix de la <span class="text-[#00d4ff]">emulación libre</span>
					</h1>
					<p class="mt-4 text-lg text-slate-300">
						Precargando las 8 fuentes en paralelo (FC2 JSON, Retrostic CDN, Archive.org, Minerva/Myrient API, Vimm's Lair, RomsFun, WowROMs y LoLROMs)…
					</p>
				</div>
			{/if}
		</div>
	</section>

	<!-- Selector rápido de consolas -->
	<section class="-mt-6 relative z-20 px-6 lg:px-10">
		<div class="shelf-scroll flex gap-2.5 overflow-x-auto pb-1">
			{#each libraryState.consoles as c}
				<button
					type="button"
					data-bp-focus="true"
					onclick={() => goto(`/search?console=${c.id}`)}
					class="bp-focusable flex shrink-0 items-center gap-2 rounded-full border border-white/10 bg-[#151728]/92 px-4 py-2 text-xs font-extrabold text-slate-100 transition hover:border-[#00d4ff]/50 hover:bg-[#1e223a]"
				>
					<span class="h-2 w-2 rounded-full" style="background: {c.accent_color};"></span>
					<span>{c.name}</span>
				</button>
			{/each}
		</div>
	</section>

	<!-- Estantes horizontales -->
	{#if libraryState.loadingHome && libraryState.shelves.length === 0}
		<ShelfRow title="Super Nintendo" subtitle="Conectando fuentes en paralelo…" items={[]} loading={true} />
		<ShelfRow title="Game Boy Advance" subtitle="Conectando fuentes en paralelo…" items={[]} loading={true} accentColor="#818cf8" />
		<ShelfRow title="PlayStation" subtitle="Conectando fuentes en paralelo…" items={[]} loading={true} accentColor="#60a5fa" />
	{:else}
		{#each libraryState.shelves as shelf (shelf.id)}
			<ShelfRow
				title={shelf.title}
				subtitle={shelf.subtitle}
				accentColor={shelf.accent_color}
				items={shelf.items}
				onSelectRom={openRom}
				onViewAll={shelf.console ? () => goto(`/search?console=${shelf.console}`) : undefined}
			/>
		{/each}
	{/if}
</div>
