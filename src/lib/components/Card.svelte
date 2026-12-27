<script lang="ts">
	import { onDestroy } from 'svelte';
	import { goto } from '$app/navigation';
	import Icon from './Icon.svelte';
	import { api, resolveMediaSrc, formatBytes, INTEGRATED_CONSOLES, type RomEntry } from '$lib/stores/api';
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
	let accent = $derived(meta?.accent_color ?? '#00d4ff');
	let dlTask = $derived(findDownloadForRom(rom.id));
	let isIntegratedReady = $derived(INTEGRATED_CONSOLES.includes(rom.console));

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
		}, 220);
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
	class="bp-card bp-focusable group relative flex shrink-0 cursor-pointer flex-col overflow-hidden rounded-2xl bg-[#141626] text-left shadow-lg"
>
	<div class="relative flex-1 overflow-hidden bg-[#0c0d18]">
		{#if mediaSrc && !imgFailed}
			<img
				src={mediaSrc}
				alt={rom.clean_title}
				loading="lazy"
				decoding="async"
				onerror={handleImgError}
				class="h-full w-full object-contain p-2"
			/>
		{:else}
			<div
				class="flex h-full w-full flex-col items-center justify-center p-5 text-center"
				style="background: linear-gradient(160deg, #1d2038 0%, #0a0b15 100%);"
			>
				<div
					class="mb-3 rounded-lg px-2.5 py-0.5 text-[10px] font-black uppercase tracking-[0.22em]"
					style="color: {accent}; background: {accent}22;"
				>
					{meta?.short_name ?? rom.console.toUpperCase()}
				</div>
				<div class="line-clamp-4 text-base font-extrabold leading-snug text-white">
					{rom.clean_title}
				</div>
				{#if rom.region}
					<div class="mt-2 text-[11px] font-medium text-slate-400">{rom.region}</div>
				{/if}
			</div>
		{/if}

		<div class="pointer-events-none absolute inset-x-0 bottom-0 h-20 bg-gradient-to-t from-[#0d0e1a] to-transparent"></div>

		<div class="absolute inset-x-2.5 top-2.5 flex items-center justify-between gap-1.5">
			<span
				class="rounded-md bg-[#090a14]/90 px-2 py-0.5 text-[10px] font-black uppercase tracking-wider"
				style="color: {accent};"
			>
				{meta?.short_name ?? rom.console.toUpperCase()}
			</span>

			<div class="flex items-center gap-1">
				{#if rom.local_path}
					<span class="rounded-md bg-emerald-500 px-1.5 py-0.5 text-[9px] font-black uppercase text-slate-950">
						{t('card.ready')}
					</span>
				{:else if isIntegratedReady}
					<span class="rounded-md bg-[#090a14]/90 px-1.5 py-0.5 text-[9px] font-extrabold uppercase text-[#00d4ff]">
						{t('card.integrated')}
					</span>
				{/if}
				{#if rom.dat_verified}
					<span class="flex h-6 w-6 items-center justify-center rounded-md bg-[#090a14]/90 text-emerald-300" title={t('card.verifiedDat')}>
						<Icon name="shield-check" size={13} />
					</span>
				{/if}
			</div>
		</div>

		<!-- Overlay de acciones rápidas estilo Netflix -->
		<div class="absolute inset-x-2.5 bottom-2.5 flex items-center justify-between gap-1.5 opacity-0 transition-opacity duration-150 group-hover:opacity-100">
			<button
				type="button"
				onclick={quickPlay}
				class="flex flex-1 items-center justify-center gap-1.5 rounded-xl bg-white py-2 text-xs font-black text-slate-950 hover:bg-[#00d4ff]"
			>
				<Icon name="play" size={13} />
				<span>{t('card.play')}</span>
			</button>
			{#if !rom.local_path}
				<button
					type="button"
					onclick={quickDownload}
					class="flex h-8 w-8 items-center justify-center rounded-xl bg-[#090a14]/92 text-white hover:bg-[#00d4ff] hover:text-slate-950"
					title={t('card.download')}
				>
					<Icon name="download" size={14} />
				</button>
			{/if}
			<button
				type="button"
				onclick={quickFav}
				class="flex h-8 w-8 items-center justify-center rounded-xl bg-[#090a14]/92 {rom.is_favorite ? 'text-rose-400' : 'text-white hover:text-rose-300'}"
				title={t('card.myList')}
			>
				<Icon name={rom.is_favorite ? 'heart-filled' : 'heart'} size={14} />
			</button>
		</div>

		{#if dlTask}
			<div class="absolute inset-x-2.5 bottom-2.5 rounded-xl bg-[#090a14]/95 p-2">
				<div class="mb-1 flex items-center justify-between text-[10px] font-bold text-[#00d4ff]">
					<span>{translateDownloadStatus(dlTask.status)}</span>
					<span>{dlTask.progress_pct.toFixed(0)}%</span>
				</div>
				<div class="h-1.5 overflow-hidden rounded-full bg-white/15">
					<div class="h-full rounded-full bg-[#00d4ff]" style="width: {dlTask.progress_pct}%"></div>
				</div>
			</div>
		{/if}
	</div>

	<div class="flex flex-col gap-0.5 bg-[#101220] px-3.5 py-3">
		<h3 class="truncate text-sm font-bold text-white group-hover:text-[#00d4ff]">
			{rom.clean_title}
		</h3>
		<div class="flex items-center justify-between gap-2 text-[11px] font-medium text-slate-400">
			<span class="truncate">
				{#if rom.available_regions && rom.available_regions.length > 1}
					{t('home.regionsCount', { count: rom.available_regions.length })}
				{:else}
					{rom.region ?? 'Global'}
				{/if}
			</span>
			<span class="shrink-0 tabular-nums text-slate-300">{formatBytes(rom.file_size)}</span>
		</div>
	</div>
</div>
