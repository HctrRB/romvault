<script lang="ts">
	import { onDestroy } from 'svelte';
	import { goto } from '$app/navigation';
	import Icon from './Icon.svelte';
	import { api, resolveMediaSrc, formatBytes, type RomEntry } from '$lib/stores/api';
	import { findDownloadForRom, refreshDownloads, toggleDrawer } from '$lib/stores/downloads.svelte';
	import { t, translateDownloadStatus } from '$lib/stores/i18n.svelte';
	import { addToast, consoleMetaById, libraryState, queueCoverRepair, updateRomInShelves } from '$lib/stores/library.svelte';

	interface Props {
		rom: RomEntry;
		onclick?: (rom: RomEntry) => void;
	}

	let { rom, onclick }: Props = $props();
	let imgFailed = $state(false);
	let hoverTimer: ReturnType<typeof setTimeout> | null = null;

	let mediaSrc = $derived(resolveMediaSrc(rom.boxart_local, rom.boxart_url));
	let meta = $derived(consoleMetaById(rom.console));
	let dlTask = $derived(findDownloadForRom(rom.id));

	$effect(() => {
		const src = mediaSrc;
		imgFailed = false;
		if (!src) {
			queueCoverRepair(rom.id);
		}
	});

	function handleImgError() {
		imgFailed = true;
		queueCoverRepair(rom.id);
	}

	function handleFocus() {
		libraryState.featured = rom;
	}

	function handleMouseEnter() {
		if (hoverTimer) clearTimeout(hoverTimer);
		hoverTimer = setTimeout(() => {
			libraryState.featured = rom;
		}, 200);
	}

	function handleMouseLeave() {
		if (hoverTimer) {
			clearTimeout(hoverTimer);
			hoverTimer = null;
		}
	}

	onDestroy(() => {
		if (hoverTimer) {
			clearTimeout(hoverTimer);
			hoverTimer = null;
		}
	});

	function handleClick() {
		libraryState.selectedRom = rom;
		onclick?.(rom);
	}

	function quickPlay(ev: Event) {
		ev.stopPropagation();
		libraryState.selectedRom = rom;
		goto(`/play/${encodeURIComponent(rom.id)}`);
	}

	async function quickDownload(ev: Event) {
		ev.stopPropagation();
		try {
			await api.enqueueDownload(rom.id);
			await refreshDownloads();
			toggleDrawer(true);
			addToast(t('card.downloadingToast', { title: rom.clean_title }), 'success');
		} catch (e) {
			addToast(String(e), 'error');
		}
	}

	async function quickFav(ev: Event) {
		ev.stopPropagation();
		try {
			const fav = await api.toggleFavorite(rom.id);
			updateRomInShelves({ ...rom, is_favorite: fav });
			addToast(fav ? t('card.addedFav') : t('card.removedFav'), 'info');
		} catch (e) {
			addToast(String(e), 'error');
		}
	}
</script>

<div
	role="button"
	tabindex="0"
	data-bp-focus="true"
	data-rom-id={rom.id}
	onfocus={handleFocus}
	onmouseenter={handleMouseEnter}
	onmouseleave={handleMouseLeave}
	onclick={handleClick}
	onkeydown={(e) => (e.key === 'Enter' || e.key === ' ') && (e.preventDefault(), handleClick())}
	class="bp-card bp-focusable group relative flex shrink-0 cursor-pointer flex-col overflow-hidden rounded-lg border border-white/[0.07] bg-[#111114] text-left shadow-lg"
>
	<div class="relative flex-1 overflow-hidden bg-[#0a0a0d]">
		{#if mediaSrc && !imgFailed}
			<img
				src={mediaSrc}
				alt=""
				aria-hidden="true"
				loading="lazy"
				decoding="async"
				class="pointer-events-none absolute inset-0 h-full w-full scale-110 object-cover opacity-18 blur-lg"
			/>
			<div class="pointer-events-none absolute inset-0 bg-gradient-to-b from-black/20 via-transparent to-[#0a0a0d]/85"></div>
			<img
				src={mediaSrc}
				alt={rom.clean_title}
				loading="lazy"
				decoding="async"
				onerror={handleImgError}
				class="relative z-10 h-full w-full object-contain p-2.5 drop-shadow-[0_10px_20px_rgba(0,0,0,0.8)]"
			/>
		{:else}
			<div class="flex h-full w-full flex-col items-center justify-center bg-gradient-to-b from-[#16161b] to-[#0a0a0d] p-5 text-center">
				<div class="mb-2.5 text-[10px] font-semibold uppercase tracking-[0.2em] text-zinc-400">
					{meta?.short_name ?? rom.console.toUpperCase()}
				</div>
				<div class="line-clamp-4 text-sm font-semibold leading-snug text-zinc-100">
					{rom.clean_title}
				</div>
				{#if rom.region}
					<div class="mt-2 text-[11px] text-zinc-500">{rom.region}</div>
				{/if}
			</div>
		{/if}

		<!-- Indicadores sobrios solo cuando aportan información real -->
		{#if rom.local_path || (rom.disc_count ?? 1) > 1}
			<div class="absolute right-2 top-2 z-20 flex items-center gap-1">
				{#if (rom.disc_count ?? 1) > 1}
					<span class="rounded bg-black/80 px-1.5 py-0.5 text-[9px] font-semibold uppercase tracking-wider text-zinc-200 backdrop-blur-sm">
						{rom.disc_count}D
					</span>
				{/if}
				{#if rom.local_path}
					<span
						class="flex items-center gap-1 rounded bg-black/80 px-1.5 py-0.5 text-[9px] font-semibold uppercase tracking-wider text-zinc-200 backdrop-blur-sm"
						title={t('card.ready')}
					>
						<span class="h-1.5 w-1.5 rounded-full bg-emerald-400"></span>
						<span>{t('card.ready')}</span>
					</span>
				{/if}
			</div>
		{/if}

		{#if dlTask}
			<div class="absolute inset-x-2 bottom-2 z-20 rounded-md border border-white/10 bg-[#09090c]/95 p-2 shadow-lg">
				<div class="mb-1 flex items-center justify-between text-[10px] font-semibold text-zinc-200">
					<span class="truncate">{translateDownloadStatus(dlTask.status)}</span>
					<span class="shrink-0 tabular-nums text-[#00d4ff]">{dlTask.progress_pct.toFixed(0)}%</span>
				</div>
				<div class="h-1 overflow-hidden rounded-full bg-white/15">
					<div class="h-full rounded-full bg-[#00d4ff] transition-[width] duration-200" style="width: {dlTask.progress_pct}%"></div>
				</div>
			</div>
		{:else}
			<!-- Acciones rápidas sobrias al pasar o enfocar -->
			<div class="absolute inset-x-2 bottom-2 z-20 flex items-center gap-1.5 opacity-0 transition-opacity duration-150 group-hover:opacity-100 group-focus-visible:opacity-100">
				<button
					type="button"
					onclick={quickPlay}
					class="flex flex-1 items-center justify-center gap-1.5 rounded-md bg-white py-1.5 text-xs font-bold text-black shadow-md transition hover:bg-zinc-200"
				>
					<Icon name="play" size={12} />
					<span>{t('card.play')}</span>
				</button>
				{#if !rom.local_path}
					<button
						type="button"
						onclick={quickDownload}
						class="flex h-7 w-7 items-center justify-center rounded-md border border-white/15 bg-black/85 text-zinc-200 shadow-md transition hover:bg-white hover:text-black"
						title={t('card.download')}
					>
						<Icon name="download" size={13} />
					</button>
				{/if}
				<button
					type="button"
					onclick={quickFav}
					class="flex h-7 w-7 items-center justify-center rounded-md border border-white/15 bg-black/85 shadow-md transition {rom.is_favorite ? 'text-white' : 'text-zinc-300 hover:text-white'}"
					title={t('card.myList')}
				>
					<Icon name={rom.is_favorite ? 'heart-filled' : 'heart'} size={13} />
				</button>
			</div>
		{/if}
	</div>

	<div class="flex flex-col gap-0.5 bg-[#111114] px-3 py-2.5">
		<h3 class="truncate text-[13px] font-semibold text-zinc-100 group-hover:text-white">
			{rom.clean_title}
		</h3>
		<div class="flex items-center justify-between gap-2 text-[11px] font-medium text-zinc-500">
			<span class="truncate">
				{meta?.short_name ?? rom.console.toUpperCase()} · {#if rom.available_regions && rom.available_regions.length > 1}{t('home.regionsCount', { count: rom.available_regions.length })}{:else}{rom.region ?? 'Global'}{/if}
			</span>
			<span class="shrink-0 tabular-nums text-zinc-400">{formatBytes(rom.file_size)}</span>
		</div>
	</div>
</div>
