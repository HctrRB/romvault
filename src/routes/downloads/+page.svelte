<script lang="ts">
	import { onMount } from 'svelte';
	import Icon from '$lib/components/Icon.svelte';
	import { api, formatBytes, formatEta, formatSpeed, resolveMediaSrc } from '$lib/stores/api';
	import { downloadsState, refreshDownloads } from '$lib/stores/downloads.svelte';
	import { t, translateDownloadStatus } from '$lib/stores/i18n.svelte';
	import { addToast } from '$lib/stores/library.svelte';

	let torrentPath = $state('');
	let importing = $state(false);

	onMount(() => {
		refreshDownloads();
	});

	async function doAction(fn: () => Promise<unknown>) {
		try {
			await fn();
			await refreshDownloads();
		} catch (e) {
			addToast(String(e), 'error');
		}
	}

	async function clearHistory() {
		try {
			const removed = await api.clearDownloads();
			await refreshDownloads();
			addToast(t('downloads.historyCleared', { count: removed }), 'info');
		} catch (e) {
			addToast(String(e), 'error');
		}
	}

	async function importTorrent() {
		if (!torrentPath.trim()) return;
		importing = true;
		try {
			const msg = await api.importMinervaTorrent(torrentPath.trim());
			addToast(msg, 'success');
			torrentPath = '';
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			importing = false;
		}
	}
</script>

<div class="mx-auto flex max-w-6xl flex-col gap-6 px-6 pb-16 pt-24 lg:px-10">
	<div class="flex flex-wrap items-center justify-between gap-4 border-b border-white/[0.08] pb-5">
		<h1 class="text-3xl font-bold tracking-tight text-white">{t('downloads.title')}</h1>
		<div class="flex items-center gap-2">
			<button
				type="button"
				data-bp-focus="true"
				onclick={clearHistory}
				class="bp-focusable flex items-center gap-2 rounded-md border border-white/[0.1] bg-[#111114] px-3.5 py-2 text-xs font-medium text-zinc-300 transition hover:border-white/25 hover:text-white"
			>
				<Icon name="x" size={14} /> {t('downloads.clearHistory')}
			</button>
			<button
				type="button"
				data-bp-focus="true"
				onclick={refreshDownloads}
				class="bp-focusable flex items-center gap-2 rounded-md border border-white/[0.1] bg-[#111114] px-3.5 py-2 text-xs font-medium text-zinc-200 transition hover:border-white/25 hover:text-white"
			>
				<Icon name="refresh" size={14} /> {t('downloads.refresh')}
			</button>
		</div>
	</div>

	<!-- Lista limpia de descargas -->
	<div class="divide-y divide-white/[0.07] overflow-hidden rounded-xl border border-white/[0.08] bg-[#111114]">
		{#if downloadsState.items.length === 0}
			<div class="flex flex-col items-center justify-center gap-3 py-20 text-center text-zinc-500">
				<Icon name="download" size={32} class="text-zinc-600" />
				<p class="text-sm font-medium text-zinc-300">{t('downloads.empty')}</p>
				<a href="/search" class="rounded-md bg-white px-5 py-2.5 text-xs font-bold text-black transition hover:bg-zinc-200">
					{t('downloads.exploreRoms')}
				</a>
			</div>
		{:else}
			{#each downloadsState.items as task (task.id)}
				<div
					class="flex flex-col gap-4 p-4 sm:flex-row sm:items-center sm:px-5"
					style="content-visibility: auto; contain-intrinsic-size: auto 110px;"
				>
					<div class="relative h-20 w-16 shrink-0 overflow-hidden rounded-md border border-white/[0.06] bg-[#0a0a0d]">
						{#if resolveMediaSrc(task.boxart_local, task.boxart_url)}
							<img
								src={resolveMediaSrc(task.boxart_local, task.boxart_url)}
								alt={task.title}
								loading="lazy"
								decoding="async"
								class="h-full w-full object-contain p-1"
							/>
						{:else}
							<div class="flex h-full w-full items-center justify-center text-[10px] font-semibold uppercase text-zinc-400">
								{task.console}
							</div>
						{/if}
					</div>

					<div class="min-w-0 flex-1">
						<div class="flex flex-wrap items-center justify-between gap-2">
							<h3 class="truncate text-base font-semibold text-white">{task.title}</h3>
							<span class="rounded bg-white/[0.07] px-2 py-0.5 text-[11px] font-medium text-zinc-300">
								{translateDownloadStatus(task.status)}
							</span>
						</div>
						<div class="mt-0.5 truncate text-xs text-zinc-500">
							{task.console.toUpperCase()} · {task.source} · {task.file_name}
						</div>

						<div class="mt-2.5 h-1.5 overflow-hidden rounded-full bg-white/[0.08]">
							<div
								class="h-full rounded-full transition-all duration-300 {task.status === 'error'
									? 'bg-rose-500'
									: task.status === 'completed'
										? 'bg-emerald-400'
										: 'bg-[#00d4ff]'}"
								style="width: {task.progress_pct}%"
							></div>
						</div>

						<div class="mt-1.5 flex flex-wrap items-center justify-between gap-2 text-xs tabular-nums text-zinc-400">
							<span>{formatBytes(task.downloaded_bytes)} / {formatBytes(task.total_bytes)} ({task.progress_pct.toFixed(1)}%)</span>
							<span>
								{#if task.status === 'downloading'}
									{formatSpeed(task.speed_bps)} · ETA {formatEta(task.eta_seconds)}
								{:else if task.error_message}
									<span class="text-rose-400">{task.error_message}</span>
								{/if}
							</span>
						</div>
					</div>

					<div class="flex shrink-0 flex-wrap items-center gap-2">
						{#if task.status === 'downloading' || task.status === 'queued'}
							<button
								type="button"
								onclick={() => doAction(() => api.pauseDownload(task.id))}
								class="rounded-md border border-white/[0.12] bg-white/[0.06] px-3 py-1.5 text-xs font-semibold text-white transition hover:bg-white/[0.14]"
							>
								{t('downloads.pause')}
							</button>
						{/if}
						{#if task.status === 'paused' || (task.status === 'queued' && task.retries > 0)}
							<button
								type="button"
								onclick={() => doAction(() => api.resumeDownload(task.id))}
								class="rounded-md bg-white px-3 py-1.5 text-xs font-bold text-black transition hover:bg-zinc-200"
							>
								{t('downloads.resume')}
							</button>
						{/if}
						{#if task.status === 'error' || task.status === 'cancelled'}
							<button
								type="button"
								onclick={() => doAction(() => api.retryDownload(task.id))}
								class="rounded-md bg-white px-3 py-1.5 text-xs font-bold text-black transition hover:bg-zinc-200"
							>
								{t('downloads.retry')}
							</button>
						{/if}
						{#if task.status !== 'completed' && task.status !== 'cancelled'}
							<button
								type="button"
								onclick={() => doAction(() => api.cancelDownload(task.id))}
								class="rounded-md border border-rose-500/25 bg-rose-500/[0.08] px-3 py-1.5 text-xs font-medium text-rose-300 transition hover:bg-rose-500/20"
							>
								{t('downloads.cancel')}
							</button>
						{/if}
					</div>
				</div>
			{/each}
		{/if}
	</div>

	<!-- Importar .torrent opcional (plegable) -->
	<details class="rounded-xl border border-white/[0.08] bg-[#111114] p-4">
		<summary class="cursor-pointer select-none text-xs font-semibold text-zinc-400 hover:text-zinc-200">
			{t('downloads.importTorrentTitle')}
		</summary>
		<div class="mt-3 flex flex-col gap-2 sm:flex-row sm:items-center">
			<input
				type="text"
				bind:value={torrentPath}
				placeholder="/path/to/pack.torrent"
				class="flex-1 rounded-md border border-white/[0.1] bg-[#0b0b0e] px-3.5 py-2 text-sm text-white placeholder-zinc-600 outline-none focus:border-white/35"
			/>
			<button
				type="button"
				disabled={importing || !torrentPath.trim()}
				onclick={importTorrent}
				class="shrink-0 rounded-md bg-white px-4 py-2 text-xs font-bold text-black transition hover:bg-zinc-200 disabled:opacity-40"
			>
				{importing ? t('downloads.importing') : t('downloads.importTorrentBtn')}
			</button>
		</div>
	</details>
</div>
