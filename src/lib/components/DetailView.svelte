<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import Icon from './Icon.svelte';
	import {
		api,
		formatBytes,
		INTEGRATED_CONSOLES,
		resolveMediaSrc,
		type DiscOption,
		type LanguageOption,
		type RegionVariant,
		type RomEntry,
		type SaveStateInfo,
		type VerificationResult
	} from '$lib/stores/api';
	import { findDownloadForRom, refreshDownloads, toggleDrawer } from '$lib/stores/downloads.svelte';
	import { t } from '$lib/stores/i18n.svelte';
	import { addToast, consoleMetaById, updateRomInShelves } from '$lib/stores/library.svelte';

	interface Props {
		rom: RomEntry;
		onUpdated?: (rom: RomEntry) => void;
	}

	let { rom = $bindable(), onUpdated }: Props = $props();
	let busy = $state(false);
	let verifyInfo = $state<VerificationResult | null>(null);
	let saveStates = $state<SaveStateInfo[]>([]);
	let selectedState = $state<string>('');
	let imgFailed = $state(false);
	let confirmingDelete = $state(false);
	let variants = $state<RegionVariant[]>([]);
	let loadingVariant = $state(false);
	let enriching = $state(false);

	let meta = $derived(consoleMetaById(rom.console));
	let boxSrc = $derived(resolveMediaSrc(rom.boxart_local, rom.boxart_url));
	let snapSrc = $derived(resolveMediaSrc(rom.screenshot_local, rom.screenshot_url));
	let backdropSrc = $derived(snapSrc ?? boxSrc);
	let dlTask = $derived(findDownloadForRom(rom.id));
	let currentRegion = $derived(rom.region?.trim() || 'Global');
	let selectedVariant = $derived(
		variants.find((v) => v.region.toLowerCase() === currentRegion.toLowerCase()) ??
			variants.find((v) => v.primary_rom_id === rom.id) ??
			variants[0] ??
			null
	);

	let allLanguageChoices = $derived.by(() => {
		const map = new Map<string, { opt: LanguageOption; region: string; inCurrentRegion: boolean }>();
		if (selectedVariant) {
			for (const opt of selectedVariant.language_options ?? []) {
				map.set(opt.code, { opt, region: selectedVariant.region, inCurrentRegion: true });
			}
		}
		for (const v of variants) {
			for (const opt of v.language_options ?? []) {
				if (!map.has(opt.code)) {
					map.set(opt.code, { opt, region: v.region, inCurrentRegion: false });
				}
			}
		}
		return Array.from(map.values());
	});

	let activeLanguageCodes = $derived(selectedVariant?.languages ?? []);
	let variantDiscs = $derived<DiscOption[]>(selectedVariant?.discs ?? []);
	let playableDiscs = $derived(variantDiscs.filter((d) => !d.is_bonus));
	let missingPlayableDiscs = $derived(playableDiscs.filter((d) => !d.is_downloaded));
	let isMultiDisc = $derived(playableDiscs.length > 1 || (selectedVariant?.disc_count ?? 1) > 1);

	async function handleDownloadAllDiscs() {
		busy = true;
		try {
			const tasks = await api.enqueueAllDiscs(rom.id);
			await refreshDownloads();
			toggleDrawer(true);
			addToast(t('detail.allDiscsQueued', { count: tasks.length }), 'success');
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			busy = false;
		}
	}

	async function handleDownloadSingleDisc(disc: DiscOption, ev: Event) {
		ev.stopPropagation();
		busy = true;
		try {
			await api.enqueueDownload(disc.rom_id);
			await refreshDownloads();
			toggleDrawer(true);
			addToast(t('detail.queuedToast', { title: `${rom.clean_title} (${t('detail.discLabel', { num: disc.disc_number })})` }), 'success');
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			busy = false;
		}
	}

	async function switchRomById(targetRomId: string) {
		if (!targetRomId || targetRomId === rom.id) return;
		loadingVariant = true;
		confirmingDelete = false;
		verifyInfo = null;
		try {
			const detail = await api.getRomDetail(targetRomId);
			loadedVariantsForId = detail.id;
			rom = detail;
			onUpdated?.(detail);
			if (detail.local_path) {
				saveStates = await api.listSaveStates(detail.id).catch(() => []);
			} else {
				saveStates = [];
				selectedState = '';
			}
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			loadingVariant = false;
		}
	}

	async function selectRegion(variant: RegionVariant) {
		await switchRomById(variant.primary_rom_id);
	}

	async function selectLanguage(opt: LanguageOption) {
		await switchRomById(opt.rom_id);
	}

	let loadedVariantsForId = '';
	$effect(() => {
		const id = rom.id;
		void boxSrc;
		imgFailed = false;
		if (id && id !== loadedVariantsForId) {
			loadedVariantsForId = id;
			api.getGameVariants(id)
				.then((list) => {
					variants = list;
				})
				.catch(() => {
					variants = [];
				});
		}
	});

	onMount(async () => {
		if (rom.local_path) {
			try {
				saveStates = await api.listSaveStates(rom.id);
			} catch {
				// sin save states
			}
		}
		if (!rom.description || !rom.boxart_local) {
			enriching = true;
			try {
				const enriched = await api.fetchRomMetadata(rom.id);
				rom = enriched;
				updateRomInShelves(enriched);
				onUpdated?.(enriched);
			} catch {
				// silencioso
			} finally {
				enriching = false;
			}
		}
	});

	async function handleDownload() {
		busy = true;
		try {
			await api.enqueueDownload(rom.id);
			await refreshDownloads();
			toggleDrawer(true);
			addToast(t('detail.queuedToast', { title: rom.clean_title }), 'success');
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			busy = false;
		}
	}

	async function handlePlay() {
		busy = true;
		try {
			const msg = await api.launchRom(rom.id, selectedState || null);
			addToast(msg, 'success');
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			busy = false;
		}
	}

	async function handleFavorite() {
		try {
			const fav = await api.toggleFavorite(rom.id);
			rom = { ...rom, is_favorite: fav };
			updateRomInShelves(rom);
			onUpdated?.(rom);
			addToast(fav ? t('detail.addedFav') : t('detail.removedFav'), 'info');
		} catch (e) {
			addToast(String(e), 'error');
		}
	}

	async function handleVerify() {
		busy = true;
		try {
			verifyInfo = await api.verifyRom(rom.id);
			const refreshed = await api.getRomDetail(rom.id);
			rom = refreshed;
			updateRomInShelves(refreshed);
			onUpdated?.(refreshed);
			addToast(verifyInfo.message, verifyInfo.verified ? 'success' : 'info');
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			busy = false;
		}
	}

	async function handleDelete() {
		if (!confirmingDelete) {
			confirmingDelete = true;
			return;
		}
		confirmingDelete = false;
		busy = true;
		try {
			const msg = await api.deleteLocalRom(rom.id);
			const refreshed = await api.getRomDetail(rom.id);
			rom = refreshed;
			updateRomInShelves(refreshed);
			onUpdated?.(refreshed);
			addToast(msg, 'info');
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			busy = false;
		}
	}
</script>

<div class="relative min-h-[calc(100vh-80px)] overflow-hidden bg-[#060608] pb-16">
	<!-- Backdrop cinematográfico neutro desvanecido a negro puro -->
	{#if backdropSrc}
		<div class="pointer-events-none absolute inset-x-0 top-0 h-[440px] overflow-hidden">
			<img
				src={backdropSrc}
				alt=""
				decoding="async"
				class="h-full w-full object-cover opacity-20"
			/>
			<div
				class="absolute inset-0"
				style="background: linear-gradient(180deg, rgba(6,6,8,0.55) 0%, rgba(6,6,8,0.86) 65%, #060608 100%);"
			></div>
		</div>
	{/if}

	<div class="relative z-10 mx-auto max-w-7xl px-6 pt-24 lg:px-10">
		<button
			type="button"
			data-bp-focus="true"
			onclick={() => (window.history.length > 1 ? window.history.back() : goto('/'))}
			class="bp-focusable mb-6 inline-flex items-center gap-2 rounded-md border border-white/[0.1] bg-[#111114]/90 px-3.5 py-2 text-xs font-semibold text-zinc-300 transition hover:border-white/25 hover:text-white"
		>
			<Icon name="chevron-left" size={16} />
			<span>{t('detail.back')}</span>
		</button>

		<div class="grid grid-cols-1 gap-8 lg:grid-cols-[340px_1fr] xl:grid-cols-[380px_1fr]">
			<!-- Box Art izquierda -->
			<div class="flex flex-col gap-4">
				<div class="overflow-hidden rounded-xl border border-white/[0.08] bg-[#111114] shadow-2xl">
					{#if boxSrc && !imgFailed}
						<div class="relative aspect-[3/4] w-full overflow-hidden bg-[#0a0a0d]">
							<img
								src={boxSrc}
								alt=""
								aria-hidden="true"
								decoding="async"
								class="pointer-events-none absolute inset-0 h-full w-full scale-110 object-cover opacity-18 blur-lg"
							/>
							<div class="pointer-events-none absolute inset-0 bg-gradient-to-b from-black/20 via-transparent to-black/70"></div>
							<img
								src={boxSrc}
								alt={rom.clean_title}
								decoding="async"
								onerror={() => {
									imgFailed = true;
									api.resolveRomCover(rom.id)
										.then((updated) => {
											if (updated.boxart_url && updated.boxart_url !== rom.boxart_url) {
												rom = updated;
												updateRomInShelves(updated);
											}
										})
										.catch(() => {});
								}}
								class="relative z-10 h-full w-full object-contain p-3 drop-shadow-[0_16px_28px_rgba(0,0,0,0.85)]"
							/>
						</div>
					{:else}
						<div class="flex aspect-[3/4] w-full flex-col items-center justify-center bg-gradient-to-b from-[#16161b] to-[#0a0a0d] p-8 text-center">
							<span class="mb-3 text-xs font-semibold uppercase tracking-[0.2em] text-zinc-400">
								{meta?.name ?? rom.console.toUpperCase()}
							</span>
							<p class="text-xl font-bold text-white">{rom.clean_title}</p>
						</div>
					{/if}
				</div>

				{#if snapSrc}
					<div class="overflow-hidden rounded-lg border border-white/[0.08] bg-black">
						<img src={snapSrc} alt="Captura de {rom.clean_title}" class="aspect-video w-full object-cover" />
					</div>
				{/if}
			</div>

			<!-- Metadatos y acciones derecha -->
			<div class="flex flex-col gap-6">
				<div>
					<div class="mb-3 flex flex-wrap items-center gap-2.5 text-xs font-medium tracking-wide text-zinc-400">
						<span class="font-semibold uppercase tracking-[0.16em] text-white">
							{meta?.name ?? rom.console.toUpperCase()}
						</span>
						{#if rom.year}
							<span>·</span>
							<span>{rom.year}</span>
						{/if}
						{#if rom.region}
							<span>·</span>
							<span>{rom.region}</span>
						{/if}
						{#if rom.dat_verified}
							<span>·</span>
							<span class="inline-flex items-center gap-1 text-emerald-400">
								<Icon name="shield-check" size={13} /> {t('detail.verified')}
							</span>
						{/if}
					</div>

					<h1 class="text-3xl font-bold tracking-tight text-white lg:text-5xl">{rom.clean_title}</h1>
					{#if rom.developer || rom.genre}
						<p class="mt-2 text-sm font-medium text-zinc-400">
							{rom.developer ?? ''}{rom.developer && rom.genre ? ' · ' : ''}{rom.genre ?? ''}
						</p>
					{/if}

					{#if variants.length > 0}
						<div class="mt-5 flex flex-col gap-3.5">
							<div class="flex flex-col gap-2">
								<span class="text-[11px] font-semibold uppercase tracking-wider text-zinc-500">
									{t('detail.availableRegion')}
								</span>
								<div class="flex flex-wrap items-center gap-2">
									{#each variants as v (v.region)}
										<button
											type="button"
											data-bp-focus="true"
											disabled={loadingVariant}
											onclick={() => selectRegion(v)}
											class="bp-focusable inline-flex items-center gap-2 rounded-md border px-3 py-1.5 text-xs font-semibold transition {v.region.toLowerCase() === currentRegion.toLowerCase() || v.primary_rom_id === rom.id
												? 'border-white bg-white text-black'
												: 'border-white/[0.1] bg-[#111114] text-zinc-300 hover:border-white/25 hover:text-white'} disabled:opacity-60"
										>
											<span>{v.region}</span>
											{#if v.is_downloaded}
												<span class="h-1.5 w-1.5 rounded-full bg-emerald-400" title={t('detail.localDownloaded')}></span>
											{/if}
											{#if v.sources_count > 1}
												<span class="text-[10px] opacity-65">({v.sources_count})</span>
											{/if}
										</button>
									{/each}
								</div>
							</div>

							{#if allLanguageChoices.length > 0}
								<div class="flex flex-col gap-2">
									<span class="text-[11px] font-semibold uppercase tracking-wider text-zinc-500">
										{t('detail.availableLanguage')}
									</span>
									<div class="flex flex-wrap items-center gap-2">
										{#each allLanguageChoices as choice (choice.opt.code)}
											<button
												type="button"
												data-bp-focus="true"
												disabled={loadingVariant}
												onclick={() => selectLanguage(choice.opt)}
												class="bp-focusable inline-flex items-center gap-1.5 rounded-md border px-3 py-1.5 text-xs font-medium transition {activeLanguageCodes.includes(choice.opt.code)
													? 'border-white/50 bg-white/[0.14] text-white'
													: 'border-white/[0.1] bg-[#111114] text-zinc-400 hover:border-white/25 hover:text-white'} disabled:opacity-60"
											>
												<span>{choice.opt.label}</span>
												<span class="font-mono text-[10px] uppercase opacity-70">{choice.opt.code}</span>
												{#if !choice.inCurrentRegion}
													<span class="text-[10px] text-zinc-500">({choice.region})</span>
												{/if}
											</button>
										{/each}
									</div>
								</div>
							{/if}

							{#if isMultiDisc && variantDiscs.length > 0}
								<div class="flex flex-col gap-2">
									<div class="flex flex-wrap items-center justify-between gap-2">
										<span class="text-[11px] font-semibold uppercase tracking-wider text-zinc-500">
											{t('detail.discs', { count: Math.max(playableDiscs.length, selectedVariant?.disc_count ?? 1) })}
										</span>
										{#if missingPlayableDiscs.length > 1}
											<button
												type="button"
												data-bp-focus="true"
												disabled={busy}
												onclick={handleDownloadAllDiscs}
												class="bp-focusable inline-flex items-center gap-1.5 rounded-md bg-white px-3 py-1.5 text-xs font-bold text-black transition hover:bg-zinc-200 disabled:opacity-60"
											>
												<Icon name="download" size={13} />
												<span>{t('detail.downloadAllDiscs', { count: playableDiscs.length })}</span>
											</button>
										{/if}
									</div>
									<div class="flex flex-wrap items-center gap-2">
										{#each variantDiscs as disc (disc.rom_id)}
											<div
												class="inline-flex items-center overflow-hidden rounded-md border transition {disc.rom_id === rom.id
													? 'border-white/50 bg-white/[0.14] text-white'
													: 'border-white/[0.1] bg-[#111114] text-zinc-300'}"
											>
												<button
													type="button"
													data-bp-focus="true"
													disabled={loadingVariant}
													onclick={() => switchRomById(disc.rom_id)}
													class="bp-focusable inline-flex items-center gap-1.5 px-3 py-1.5 text-xs font-semibold hover:text-white disabled:opacity-60"
												>
													<span>{t('detail.discLabel', { num: disc.disc_number })}</span>
													{#if disc.is_bonus}
														<span class="text-[10px] text-amber-300">{t('detail.bonusDisc')}</span>
													{/if}
													{#if disc.is_downloaded}
														<span class="h-1.5 w-1.5 rounded-full bg-emerald-400"></span>
													{/if}
												</button>
												{#if !disc.is_downloaded}
													<button
														type="button"
														disabled={busy}
														onclick={(ev) => handleDownloadSingleDisc(disc, ev)}
														title={t('card.download')}
														class="border-l border-white/[0.1] px-2 py-1.5 text-zinc-400 transition hover:bg-white hover:text-black"
													>
														<Icon name="download" size={12} />
													</button>
												{/if}
											</div>
										{/each}
									</div>
								</div>
							{/if}
						</div>
					{/if}
				</div>

				<!-- Acciones principales estilo HBO / Netflix -->
				<div class="flex flex-wrap items-center gap-3">
					<button
						type="button"
						data-bp-focus="true"
						onclick={() => goto(`/play/${encodeURIComponent(rom.id)}`)}
						class="bp-focusable flex items-center gap-2.5 rounded-md bg-white px-7 py-3.5 text-base font-bold text-black transition hover:bg-zinc-200"
					>
						<Icon name="play" size={20} />
						<span>{INTEGRATED_CONSOLES.includes(rom.console) ? t('detail.playIntegrated') : t('detail.play')}</span>
					</button>

					{#if rom.local_path && selectedState}
						<button
							type="button"
							data-bp-focus="true"
							disabled={busy}
							onclick={handlePlay}
							class="bp-focusable flex items-center gap-2 rounded-md border border-emerald-400/35 bg-emerald-500/15 px-5 py-3.5 text-sm font-semibold text-emerald-200 transition hover:bg-emerald-500 hover:text-black"
						>
							<Icon name="play" size={17} />
							<span>{t('detail.loadState')}</span>
						</button>
					{/if}

					{#if rom.download_url || rom.torrent_path}
						<button
							type="button"
							data-bp-focus="true"
							disabled={busy || !!dlTask}
							onclick={handleDownload}
							class="bp-focusable flex items-center gap-2 rounded-md bg-white/[0.12] px-6 py-3.5 text-sm font-semibold text-white transition hover:bg-white/[0.2] disabled:opacity-50"
						>
							<Icon name="download" size={18} />
							<span>{dlTask ? t('detail.downloadingPct', { pct: dlTask.progress_pct.toFixed(0) }) : rom.local_path ? t('detail.redownload') : t('detail.download')}</span>
						</button>
					{/if}

					<button
						type="button"
						data-bp-focus="true"
						onclick={handleFavorite}
						class="bp-focusable flex items-center gap-2 rounded-md border px-5 py-3.5 text-sm font-semibold transition {rom.is_favorite
							? 'border-white/40 bg-white/[0.14] text-white'
							: 'border-white/[0.12] bg-[#111114] text-zinc-200 hover:border-white/25 hover:text-white'}"
					>
						<Icon name={rom.is_favorite ? 'heart-filled' : 'heart'} size={18} />
						<span>{rom.is_favorite ? t('detail.favorited') : t('detail.favorite')}</span>
					</button>

					{#if rom.local_path}
						<button
							type="button"
							data-bp-focus="true"
							disabled={busy}
							onclick={handleVerify}
							class="bp-focusable flex items-center gap-2 rounded-md border border-white/[0.12] bg-[#111114] px-4 py-3.5 text-sm font-medium text-zinc-300 transition hover:border-white/25 hover:text-white"
						>
							<Icon name="shield-check" size={18} />
							<span>{t('detail.verifyDat')}</span>
						</button>

						{#if confirmingDelete}
							<button
								type="button"
								data-bp-focus="true"
								disabled={busy}
								onclick={handleDelete}
								class="bp-focusable flex items-center gap-2 rounded-md bg-rose-600 px-4 py-3.5 text-sm font-bold text-white transition hover:bg-rose-500"
							>
								<Icon name="trash" size={17} />
								<span>{t('detail.confirmDelete')}</span>
							</button>
							<button
								type="button"
								onclick={() => (confirmingDelete = false)}
								class="rounded-md border border-white/[0.12] bg-[#111114] px-4 py-3.5 text-sm font-medium text-zinc-300 hover:text-white"
							>
								{t('detail.cancel')}
							</button>
						{:else}
							<button
								type="button"
								data-bp-focus="true"
								disabled={busy}
								onclick={handleDelete}
								class="bp-focusable flex items-center gap-2 rounded-md border border-rose-500/25 bg-rose-500/[0.08] px-4 py-3.5 text-sm font-medium text-rose-300 transition hover:bg-rose-500/20"
							>
								<Icon name="trash" size={17} />
								<span>{t('detail.delete')}</span>
							</button>
						{/if}
					{/if}
				</div>

				{#if saveStates.length > 0}
					<div class="flex flex-wrap items-center gap-3 rounded-lg border border-white/[0.08] bg-[#111114] p-4">
						<span class="text-xs font-semibold text-zinc-300">{t('detail.loadSaveState')}</span>
						<select
							bind:value={selectedState}
							class="rounded-md border border-white/[0.1] bg-[#0b0b0e] px-3 py-2 text-xs text-white outline-none focus:border-white/35"
						>
							<option value="">{t('detail.normalBoot')}</option>
							{#each saveStates as s}
								<option value={s.path}>{s.name} ({formatBytes(s.size_bytes)})</option>
							{/each}
						</select>
					</div>
				{/if}

				<!-- Sinopsis -->
				{#if rom.description || enriching}
					<div class="rounded-xl border border-white/[0.08] bg-[#111114] p-5">
						<h2 class="mb-2 text-xs font-semibold uppercase tracking-wider text-zinc-500">{t('detail.description')}</h2>
						<p class="text-sm leading-relaxed text-zinc-300">
							{rom.description ?? t('detail.loadingDescription')}
						</p>
					</div>
				{/if}

				<!-- Ficha técnica y hashes -->
				<div class="grid grid-cols-1 gap-4 md:grid-cols-2">
					<div class="rounded-xl border border-white/[0.08] bg-[#111114] p-5">
						<h3 class="mb-3 text-xs font-semibold uppercase tracking-wider text-zinc-500">{t('detail.fileInfo')}</h3>
						<dl class="space-y-2 text-xs">
							<div class="flex justify-between gap-2"><dt class="text-zinc-500">{t('detail.file')}</dt><dd class="truncate font-mono text-zinc-200">{rom.file_name}</dd></div>
							<div class="flex justify-between gap-2"><dt class="text-zinc-500">{t('detail.size')}</dt><dd class="font-semibold tabular-nums text-white">{formatBytes(rom.file_size)}</dd></div>
							<div class="flex justify-between gap-2"><dt class="text-zinc-500">{t('detail.language')}</dt><dd class="text-zinc-300">{selectedVariant?.language_options?.length ? selectedVariant.language_options.map((o) => o.label).join(', ') : (rom.language ?? t('detail.unspecified'))}</dd></div>
							<div class="flex justify-between gap-2"><dt class="text-zinc-500">{t('detail.plays')}</dt><dd class="tabular-nums text-zinc-300">{rom.play_count}</dd></div>
							{#if rom.local_path}
								<div class="flex justify-between gap-2"><dt class="text-zinc-500">{t('detail.localPath')}</dt><dd class="truncate font-mono text-[11px] text-emerald-400" title={rom.local_path}>{rom.local_path}</dd></div>
							{/if}
						</dl>
					</div>

					<div class="rounded-xl border border-white/[0.08] bg-[#111114] p-5">
						<h3 class="mb-3 text-xs font-semibold uppercase tracking-wider text-zinc-500">{t('detail.hashes')}</h3>
						<dl class="space-y-2 font-mono text-[11px]">
							<div class="flex justify-between gap-2"><dt class="text-zinc-500">CRC32</dt><dd class="text-zinc-200">{rom.crc32 ?? verifyInfo?.crc32 ?? t('detail.pending')}</dd></div>
							<div class="flex justify-between gap-2"><dt class="text-zinc-500">MD5</dt><dd class="truncate text-zinc-300">{rom.md5 ?? verifyInfo?.md5 ?? t('detail.pending')}</dd></div>
							<div class="flex justify-between gap-2"><dt class="text-zinc-500">SHA1</dt><dd class="truncate text-zinc-300">{rom.sha1 ?? verifyInfo?.sha1 ?? t('detail.pending')}</dd></div>
							{#if verifyInfo?.duplicate_of}
								<div class="mt-2 rounded-md bg-amber-500/15 p-2 font-sans text-amber-300">
									{t('detail.duplicateOf')} {verifyInfo.duplicate_of}
								</div>
							{/if}
						</dl>
					</div>
				</div>
			</div>
		</div>
	</div>
</div>
