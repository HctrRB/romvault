<script lang="ts">
	import { onMount } from 'svelte';
	import Icon from '$lib/components/Icon.svelte';
	import { api, formatBytes, formatEta, formatSpeed, resolveMediaSrc } from '$lib/stores/api';
	import { downloadsState, refreshDownloads } from '$lib/stores/downloads.svelte';
	import { addToast } from '$lib/stores/library.svelte';

	let torrentPath = $state('');
	let importing = $state(false);

	const statusLabel: Record<string, string> = {
		queued: 'En cola',
		downloading: 'Descargando',
		verifying: 'Verificando…',
		paused: 'Pausada',
		completed: 'Completada',
		error: 'Error',
		cancelled: 'Cancelada'
	};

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
			addToast(`Historial limpiado (${removed} entradas)`, 'info');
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

<div class="mx-auto flex max-w-6xl flex-col gap-8 px-6 pb-12 pt-24 lg:px-10">
	<div class="flex flex-wrap items-center justify-between gap-4">
		<div>
			<h1 class="text-3xl font-black tracking-tight text-white lg:text-4xl">Gestor de descargas</h1>
			<p class="text-sm text-slate-400">
				Control en tiempo real con resume HTTP (Archive.org), extracción selectiva con aria2c (Minerva/Myrient) y verificación automática.
			</p>
		</div>
		<div class="flex items-center gap-2">
			<button
				type="button"
				data-bp-focus="true"
				onclick={clearHistory}
				class="bp-focusable flex items-center gap-2 rounded-xl border border-white/10 bg-white/[0.06] px-4 py-2.5 text-sm font-semibold text-slate-200 hover:bg-white/15"
			>
				<Icon name="x" size={16} /> Limpiar historial
			</button>
			<button
				type="button"
				data-bp-focus="true"
				onclick={refreshDownloads}
				class="bp-focusable flex items-center gap-2 rounded-xl border border-white/10 bg-white/[0.06] px-4 py-2.5 text-sm font-semibold text-white hover:bg-white/15"
			>
				<Icon name="refresh" size={16} /> Actualizar
			</button>
		</div>
	</div>

	<!-- Importador de torrent de Minerva / Myrient -->
	<div class="flex flex-col gap-3 rounded-3xl border border-white/10 bg-[#16162b] p-5 sm:flex-row sm:items-center">
		<div class="flex-1">
			<div class="text-sm font-bold text-white">Importar archivo .torrent (Minerva / Myrient)</div>
			<input
				type="text"
				bind:value={torrentPath}
				placeholder="/ruta/al/pack-snes-nointro.torrent"
				class="mt-2 w-full rounded-xl border border-white/10 bg-[#0f1022] px-4 py-2.5 text-sm text-white placeholder-slate-500 outline-none focus:border-[#00d4ff]"
			/>
		</div>
		<button
			type="button"
			data-bp-focus="true"
			disabled={importing || !torrentPath.trim()}
			onclick={importTorrent}
			class="bp-focusable shrink-0 rounded-xl bg-[#00d4ff] px-6 py-3 text-sm font-extrabold text-slate-950 hover:bg-[#38bdf8] disabled:opacity-50"
		>
			{importing ? 'Importando…' : 'Importar torrent'}
		</button>
	</div>

	<!-- Lista de tareas -->
	<div class="space-y-4">
		{#if downloadsState.items.length === 0}
			<div class="flex flex-col items-center justify-center gap-3 rounded-3xl border border-dashed border-white/10 bg-white/[0.02] py-20 text-center text-slate-400">
				<Icon name="download" size={36} class="text-slate-600" />
				<p class="text-base font-semibold text-slate-300">Tu cola de descargas está vacía</p>
				<a href="/search" class="rounded-xl bg-[#00d4ff] px-5 py-2.5 text-sm font-bold text-slate-950">
					Explorar ROMs
				</a>
			</div>
		{:else}
			{#each downloadsState.items as task (task.id)}
				<div class="flex flex-col gap-4 rounded-2xl border border-white/10 bg-[#1a1a32] p-5 sm:flex-row sm:items-center">
					<div class="h-24 w-18 shrink-0 overflow-hidden rounded-xl bg-[#101022]">
						{#if resolveMediaSrc(task.boxart_local, task.boxart_url)}
							<img src={resolveMediaSrc(task.boxart_local, task.boxart_url)} alt={task.title} class="h-full w-full object-cover" />
						{:else}
							<div class="flex h-full w-full items-center justify-center text-xs font-black text-[#00d4ff]">
								{task.console.toUpperCase()}
							</div>
						{/if}
					</div>

					<div class="min-w-0 flex-1">
						<div class="flex flex-wrap items-center justify-between gap-2">
							<h3 class="truncate text-lg font-extrabold text-white">{task.title}</h3>
							<span class="rounded-lg bg-white/10 px-2.5 py-0.5 text-xs font-bold uppercase text-[#00d4ff]">
								{statusLabel[task.status] ?? task.status}
							</span>
						</div>
						<div class="mt-1 text-xs text-slate-400">
							{task.console.toUpperCase()} · {task.source} · {task.file_name}
						</div>

						<div class="mt-3 h-2 overflow-hidden rounded-full bg-white/10">
							<div
								class="h-full rounded-full transition-all duration-300 {task.status === 'error'
									? 'bg-rose-500'
									: task.status === 'completed'
										? 'bg-emerald-400'
										: 'bg-[#00d4ff]'}"
								style="width: {task.progress_pct}%"
							></div>
						</div>

						<div class="mt-2 flex flex-wrap items-center justify-between gap-2 text-xs tabular-nums text-slate-300">
							<span>{formatBytes(task.downloaded_bytes)} / {formatBytes(task.total_bytes)} ({task.progress_pct.toFixed(1)}%)</span>
							<span>
								{#if task.status === 'downloading'}
									{formatSpeed(task.speed_bps)} · ETA {formatEta(task.eta_seconds)}
								{:else if task.error_message}
									<span class="text-rose-300">{task.error_message}</span>
								{/if}
							</span>
						</div>
					</div>

					<div class="flex shrink-0 flex-wrap items-center gap-2">
						{#if task.status === 'downloading' || task.status === 'queued'}
							<button
								type="button"
								onclick={() => doAction(() => api.pauseDownload(task.id))}
								class="rounded-xl bg-white/10 px-3.5 py-2 text-xs font-bold text-white hover:bg-white/20"
							>
								Pausar
							</button>
						{/if}
						{#if task.status === 'paused' || (task.status === 'queued' && task.retries > 0)}
							<button
								type="button"
								onclick={() => doAction(() => api.resumeDownload(task.id))}
								class="rounded-xl bg-[#00d4ff] px-3.5 py-2 text-xs font-bold text-slate-950"
							>
								Reanudar
							</button>
						{/if}
						{#if task.status === 'error' || task.status === 'cancelled'}
							<button
								type="button"
								onclick={() => doAction(() => api.retryDownload(task.id))}
								class="rounded-xl bg-[#00d4ff] px-3.5 py-2 text-xs font-bold text-slate-950"
							>
								Reintentar
							</button>
						{/if}
						{#if task.status !== 'completed' && task.status !== 'cancelled'}
							<button
								type="button"
								onclick={() => doAction(() => api.cancelDownload(task.id))}
								class="rounded-xl bg-rose-500/20 px-3.5 py-2 text-xs font-bold text-rose-300"
							>
								Cancelar
							</button>
						{/if}
					</div>
				</div>
			{/each}
		{/if}
	</div>
</div>
