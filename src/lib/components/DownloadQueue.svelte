<script lang="ts">
	import Icon from './Icon.svelte';
	import { api, formatBytes, formatEta, formatSpeed, resolveMediaSrc } from '$lib/stores/api';
	import { downloadsState, toggleDrawer, refreshDownloads } from '$lib/stores/downloads.svelte';
	import { addToast } from '$lib/stores/library.svelte';

	const statusLabel: Record<string, string> = {
		queued: 'En cola',
		downloading: 'Descargando',
		verifying: 'Verificando hashes…',
		paused: 'Pausada',
		completed: 'Completada',
		error: 'Error',
		cancelled: 'Cancelada'
	};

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
		await action(() => api.clearDownloads(), 'Historial de descargas limpiado');
	}
</script>

{#if downloadsState.drawerOpen}
	<button
		type="button"
		aria-label="Cerrar cola de descargas"
		onclick={() => toggleDrawer(false)}
		class="fixed inset-0 z-40 bg-black/65"
	></button>
{/if}

<aside
	class="fixed inset-y-0 right-0 z-50 flex w-full max-w-md flex-col border-l border-white/10 bg-[#121324]/98 shadow-2xl transition-transform duration-200 {downloadsState.drawerOpen
		? 'translate-x-0'
		: 'translate-x-full'}"
>
	<div class="flex items-center justify-between border-b border-white/10 px-5 py-4">
		<div class="flex items-center gap-2.5">
			<Icon name="download" size={20} class="text-[#00d4ff]" />
			<h2 class="text-lg font-extrabold text-white">Cola de descargas</h2>
		</div>
		<div class="flex items-center gap-2">
			{#if downloadsState.items.some((t) => ['completed', 'error', 'cancelled'].includes(t.status))}
				<button
					type="button"
					onclick={clearHistory}
					class="rounded-lg border border-white/10 bg-white/5 px-2.5 py-1 text-[11px] font-bold text-slate-300 hover:bg-white/15 hover:text-white"
				>
					Limpiar
				</button>
			{/if}
			<button
				type="button"
				data-bp-focus="true"
				onclick={() => toggleDrawer(false)}
				class="bp-focusable flex h-9 w-9 items-center justify-center rounded-xl border border-white/10 bg-white/5 text-slate-300 hover:bg-white/15 hover:text-white"
			>
				<Icon name="x" size={18} />
			</button>
		</div>
	</div>

	<div class="flex-1 space-y-3 overflow-y-auto p-4">
		{#if downloadsState.items.length === 0}
			<div class="flex h-48 flex-col items-center justify-center gap-2 rounded-2xl border border-dashed border-white/10 text-center text-slate-400">
				<Icon name="download" size={28} class="text-slate-600" />
				<p class="text-sm font-medium">No hay descargas en la cola</p>
			</div>
		{:else}
			{#each downloadsState.items as task (task.id)}
				<div class="rounded-2xl border border-white/10 bg-[#1e1e36] p-3.5">
					<div class="flex gap-3">
						<div class="h-16 w-12 shrink-0 overflow-hidden rounded-lg bg-[#111124]">
							{#if resolveMediaSrc(task.boxart_local, task.boxart_url)}
								<img src={resolveMediaSrc(task.boxart_local, task.boxart_url)} alt={task.title} class="h-full w-full object-cover" />
							{:else}
								<div class="flex h-full w-full items-center justify-center text-[10px] font-bold text-[#00d4ff]">
									{task.console.toUpperCase()}
								</div>
							{/if}
						</div>

						<div class="min-w-0 flex-1">
							<div class="truncate text-sm font-bold text-white">{task.title}</div>
							<div class="mt-0.5 flex items-center justify-between text-xs text-slate-400">
								<span class="uppercase">{task.console} · {statusLabel[task.status] ?? task.status}</span>
								<span class="font-semibold text-[#00d4ff]">{task.progress_pct.toFixed(0)}%</span>
							</div>

							<div class="mt-2 h-1.5 overflow-hidden rounded-full bg-white/10">
								<div
									class="h-full rounded-full transition-all duration-300 {task.status === 'error'
										? 'bg-rose-500'
										: task.status === 'completed'
											? 'bg-emerald-400'
											: 'bg-[#00d4ff]'}"
									style="width: {task.progress_pct}%"
								></div>
							</div>

							<div class="mt-1.5 flex items-center justify-between text-[11px] tabular-nums text-slate-400">
								<span>{formatBytes(task.downloaded_bytes)} / {formatBytes(task.total_bytes)}</span>
								{#if task.status === 'downloading'}
									<span>{formatSpeed(task.speed_bps)} · ETA {formatEta(task.eta_seconds)}</span>
								{/if}
							</div>

							{#if task.error_message}
								<div class="mt-1.5 break-words text-[11px] leading-snug text-rose-300">
									{task.error_message}
								</div>
							{/if}

							<div class="mt-2.5 flex items-center gap-2">
								{#if task.status === 'downloading' || task.status === 'queued'}
									<button
										type="button"
										onclick={() => action(() => api.pauseDownload(task.id))}
										class="flex items-center gap-1 rounded-lg bg-white/10 px-2.5 py-1 text-[11px] font-semibold text-white hover:bg-white/20"
									>
										<Icon name="pause" size={12} /> Pausar
									</button>
								{/if}
								{#if task.status === 'paused' || (task.status === 'queued' && task.retries > 0)}
									<button
										type="button"
										onclick={() => action(() => api.resumeDownload(task.id))}
										class="flex items-center gap-1 rounded-lg bg-[#00d4ff] px-2.5 py-1 text-[11px] font-bold text-slate-950 hover:bg-[#38bdf8]"
									>
										<Icon name="play" size={12} /> Reanudar
									</button>
								{/if}
								{#if task.status === 'error' || task.status === 'cancelled'}
									<button
										type="button"
										onclick={() => action(() => api.retryDownload(task.id))}
										class="flex items-center gap-1 rounded-lg bg-[#00d4ff] px-2.5 py-1 text-[11px] font-bold text-slate-950 hover:bg-[#38bdf8]"
									>
										<Icon name="refresh" size={12} /> Reintentar
									</button>
								{/if}
								{#if task.status !== 'completed' && task.status !== 'cancelled'}
									<button
										type="button"
										onclick={() => action(() => api.cancelDownload(task.id))}
										class="flex items-center gap-1 rounded-lg bg-rose-500/15 px-2.5 py-1 text-[11px] font-semibold text-rose-300 hover:bg-rose-500/25"
									>
										<Icon name="x" size={12} /> Cancelar
									</button>
								{/if}
							</div>
						</div>
					</div>
				</div>
			{/each}
		{/if}
	</div>

	<div class="border-t border-white/10 p-4">
		<a
			href="/downloads"
			onclick={() => toggleDrawer(false)}
			class="flex w-full items-center justify-center gap-2 rounded-xl border border-white/10 bg-white/[0.06] py-2.5 text-sm font-semibold text-white transition hover:bg-[#00d4ff] hover:text-slate-950"
		>
			Abrir gestor completo de descargas
		</a>
	</div>
</aside>
