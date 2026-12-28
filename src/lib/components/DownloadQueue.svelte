<script lang="ts">
	import Icon from './Icon.svelte';
	import { api, formatBytes, formatEta, formatSpeed, resolveMediaSrc } from '$lib/stores/api';
	import { downloadsState, toggleDrawer, refreshDownloads } from '$lib/stores/downloads.svelte';
	import { t, translateDownloadStatus } from '$lib/stores/i18n.svelte';
	import { addToast } from '$lib/stores/library.svelte';

	async function action(fn: () => Promise<unknown>, okMsg?: string) {
		try {
			await fn();
			await refreshDownloads();
			if (okMsg) addToast(okMsg, 'info');
		} catch (e) {
			addToast(String(e), 'error');
		}
	}

	async function clearHistory() {
		await action(() => api.clearDownloads(), t('downloads.queueHistoryCleared'));
	}
</script>

{#if downloadsState.drawerOpen}
	<button
		type="button"
		aria-label={t('downloads.closeQueue')}
		onclick={() => toggleDrawer(false)}
		class="fixed inset-0 z-40 bg-black/75"
	></button>
{/if}

<aside
	class="fixed inset-y-0 right-0 z-50 flex w-full max-w-md flex-col border-l border-white/[0.08] bg-[#0b0b0e] shadow-2xl transition-transform duration-200 {downloadsState.drawerOpen
		? 'translate-x-0'
		: 'translate-x-full'}"
>
	<div class="flex items-center justify-between border-b border-white/[0.08] px-5 py-4">
		<div class="flex items-center gap-2.5">
			<Icon name="download" size={18} class="text-zinc-300" />
			<h2 class="text-base font-bold text-white">{t('downloads.queueTitle')}</h2>
		</div>
		<div class="flex items-center gap-2">
			{#if downloadsState.items.some((t) => ['completed', 'error', 'cancelled'].includes(t.status))}
				<button
					type="button"
					onclick={clearHistory}
					class="rounded-md border border-white/[0.1] bg-[#141418] px-2.5 py-1 text-[11px] font-medium text-zinc-300 hover:text-white"
				>
					{t('downloads.clear')}
				</button>
			{/if}
			<button
				type="button"
				data-bp-focus="true"
				onclick={() => toggleDrawer(false)}
				class="bp-focusable flex h-8 w-8 items-center justify-center rounded-md border border-white/[0.1] bg-[#141418] text-zinc-400 hover:text-white"
			>
				<Icon name="x" size={16} />
			</button>
		</div>
	</div>

	<div class="flex-1 space-y-2.5 overflow-y-auto p-4">
		{#if !downloadsState.drawerOpen}
			<!-- Lista diferida hasta abrir el cajón para no montar 100 tarjetas ocultas -->
		{:else if downloadsState.items.length === 0}
			<div class="flex h-48 flex-col items-center justify-center gap-2 rounded-xl border border-dashed border-white/[0.1] text-center text-zinc-500">
				<Icon name="download" size={26} class="text-zinc-600" />
				<p class="text-sm font-medium">{t('downloads.emptyQueue')}</p>
			</div>
		{:else}
			{#each downloadsState.items as task (task.id)}
				{@const taskCover = resolveMediaSrc(task.boxart_local, task.boxart_url)}
				<div class="rounded-lg border border-white/[0.08] bg-[#111114] p-3.5">
					<div class="flex gap-3">
						<div class="h-16 w-12 shrink-0 overflow-hidden rounded-md border border-white/[0.06] bg-[#0a0a0d]">
							{#if taskCover}
								<img
									src={taskCover}
									alt={task.title}
									loading="lazy"
									decoding="async"
									class="h-full w-full object-contain p-0.5"
								/>
							{:else}
								<div class="flex h-full w-full items-center justify-center text-[10px] font-semibold uppercase text-zinc-400">
									{task.console}
								</div>
							{/if}
						</div>

						<div class="min-w-0 flex-1">
							<div class="truncate text-sm font-semibold text-white">{task.title}</div>
							<div class="mt-0.5 flex items-center justify-between text-[11px] text-zinc-400">
								<span class="uppercase">{task.console} · {translateDownloadStatus(task.status)}</span>
								<span class="font-semibold tabular-nums text-zinc-200">{task.progress_pct.toFixed(0)}%</span>
							</div>

							<div class="mt-2 h-1 overflow-hidden rounded-full bg-white/[0.08]">
								<div
									class="h-full rounded-full transition-all duration-300 {task.status === 'error'
										? 'bg-rose-500'
										: task.status === 'completed'
											? 'bg-emerald-400'
											: 'bg-[#00d4ff]'}"
									style="width: {task.progress_pct}%"
								></div>
							</div>

							<div class="mt-1.5 flex items-center justify-between text-[11px] tabular-nums text-zinc-500">
								<span>{formatBytes(task.downloaded_bytes)} / {formatBytes(task.total_bytes)}</span>
								{#if task.status === 'downloading'}
									<span>{formatSpeed(task.speed_bps)} · ETA {formatEta(task.eta_seconds)}</span>
								{/if}
							</div>

							{#if task.error_message}
								<div class="mt-1.5 break-words text-[11px] leading-snug text-rose-400">
									{task.error_message}
								</div>
							{/if}

							<div class="mt-2.5 flex items-center gap-1.5">
								{#if task.status === 'downloading' || task.status === 'queued'}
									<button
										type="button"
										onclick={() => action(() => api.pauseDownload(task.id))}
										class="flex items-center gap-1 rounded-md border border-white/[0.1] bg-white/[0.06] px-2.5 py-1 text-[11px] font-medium text-white hover:bg-white/[0.14]"
									>
										<Icon name="pause" size={11} /> {t('downloads.pause')}
									</button>
								{/if}
								{#if task.status === 'paused' || (task.status === 'queued' && task.retries > 0)}
									<button
										type="button"
										onclick={() => action(() => api.resumeDownload(task.id))}
										class="flex items-center gap-1 rounded-md bg-white px-2.5 py-1 text-[11px] font-bold text-black hover:bg-zinc-200"
									>
										<Icon name="play" size={11} /> {t('downloads.resume')}
									</button>
								{/if}
								{#if task.status === 'error' || task.status === 'cancelled'}
									<button
										type="button"
										onclick={() => action(() => api.retryDownload(task.id))}
										class="flex items-center gap-1 rounded-md bg-white px-2.5 py-1 text-[11px] font-bold text-black hover:bg-zinc-200"
									>
										<Icon name="refresh" size={11} /> {t('downloads.retry')}
									</button>
								{/if}
								{#if task.status !== 'completed' && task.status !== 'cancelled'}
									<button
										type="button"
										onclick={() => action(() => api.cancelDownload(task.id))}
										class="flex items-center gap-1 rounded-md border border-rose-500/25 bg-rose-500/[0.08] px-2.5 py-1 text-[11px] font-medium text-rose-300 hover:bg-rose-500/20"
									>
										<Icon name="x" size={11} /> {t('downloads.cancel')}
									</button>
								{/if}
							</div>
						</div>
					</div>
				</div>
			{/each}
		{/if}
	</div>

	<div class="border-t border-white/[0.08] p-4">
		<a
			href="/downloads"
			onclick={() => toggleDrawer(false)}
			class="flex w-full items-center justify-center gap-2 rounded-md border border-white/[0.1] bg-[#141418] py-2.5 text-xs font-semibold text-white transition hover:bg-white hover:text-black"
		>
			{t('downloads.openFull')}
		</a>
	</div>
</aside>
