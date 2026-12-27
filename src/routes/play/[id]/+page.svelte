<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import Icon from '$lib/components/Icon.svelte';
	import {
		api,
		formatBytes,
		formatEta,
		formatSpeed,
		resolveMediaSrc,
		type PlayerInfo,
		type RomEntry
	} from '$lib/stores/api';
	import { downloadsState, refreshDownloads } from '$lib/stores/downloads.svelte';
	import { addToast } from '$lib/stores/library.svelte';

	let rom = $state<RomEntry | null>(null);
	let info = $state<PlayerInfo | null>(null);
	let loading = $state(true);
	let error = $state<string | null>(null);
	let hudVisible = $state(true);
	let hudTimer: ReturnType<typeof setTimeout> | null = null;
	let iframeEl: HTMLIFrameElement | undefined = $state();
	let autoDownloadStarted = $state(false);
	let currentRomId = $state('');
	let iframeSlow = $state(false);
	let iframeTimer: ReturnType<typeof setTimeout> | null = null;
	let playerStatusText = $state<string | null>(null);
	let playerError = $state<string | null>(null);
	let gameStarted = $state(false);
	let iframeKey = $state(0);
	let nativeRunning = $state(false);
	let nativeStarting = $state(false);
	let nativeAutoStarted = $state(false);
	let nativeStatusMsg = $state<string>('Preparando motor Libretro GL integrado…');

	let dlTask = $derived(
		rom ? downloadsState.items.find((d) => d.rom_id === rom!.id) : undefined
	);
	let coverSrc = $derived(rom ? resolveMediaSrc(rom.boxart_local, rom.boxart_url) : null);

	async function syncDownloadedState(id: string) {
		const p = await api.getPlayerInfo(id).catch(() => null);
		if (p?.is_downloaded) {
			info = p;
			rom = await api.getRomDetail(id).catch(() => rom);
		}
	}

	// Reaccionar al instante cuando el evento push de Tauri marque la descarga como completada
	$effect(() => {
		if (currentRomId && info && !info.is_downloaded && dlTask?.status === 'completed') {
			void syncDownloadedState(currentRomId);
		}
	});

	// Si el iframe del motor WASM tarda en cargar, ofrecer aviso de recarga
	$effect(() => {
		if (info?.is_downloaded && info?.supported_in_app && info.engine_type === 'wasm') {
			iframeSlow = false;
			if (iframeTimer) clearTimeout(iframeTimer);
			iframeTimer = setTimeout(() => {
				iframeSlow = true;
			}, 12000);
		}
		return () => {
			if (iframeTimer) {
				clearTimeout(iframeTimer);
				iframeTimer = null;
			}
		};
	});

	// Auto-iniciar el motor Libretro GL embebido cuando la ROM de Dreamcast/PS2/3DS/PS1(.7z) esté lista
	$effect(() => {
		if (
			info?.is_downloaded &&
			info?.supported_in_app &&
			info.engine_type === 'native' &&
			!nativeAutoStarted &&
			!nativeRunning &&
			!nativeStarting
		) {
			nativeAutoStarted = true;
			void startEmbeddedNative();
		}
	});

	async function startEmbeddedNative() {
		if (!rom || nativeStarting) return;
		nativeStarting = true;
		playerError = null;
		nativeStatusMsg = info?.core_installed
			? `Iniciando ${info.engine_label}…`
			: `Descargando e iniciando ${info?.engine_label ?? 'motor integrado'}…`;
		try {
			const st = await api.startNativePlayer(rom.id);
			nativeRunning = st.running;
			nativeStatusMsg = st.message;
		} catch (e) {
			nativeRunning = false;
			playerError = String(e);
			addToast(String(e), 'error');
		} finally {
			nativeStarting = false;
		}
	}

	async function sendNativeCmd(cmd: 'SAVE_STATE' | 'LOAD_STATE' | 'TOGGLE_FULLSCREEN' | 'QUIT') {
		try {
			await api.nativePlayerCommand(cmd);
			if (cmd === 'QUIT') {
				nativeRunning = false;
				nativeStatusMsg = 'Sesión detenida';
			}
		} catch (e) {
			addToast(String(e), 'error');
		}
	}

	async function exitPlayer() {
		if (info?.engine_type === 'native' && nativeRunning) {
			await api.stopNativePlayer().catch(() => {});
			nativeRunning = false;
		}
		if (window.history.length > 1) {
			window.history.back();
		} else {
			goto('/');
		}
	}

	async function loadState(id: string) {
		try {
			const [r, p] = await Promise.all([api.getRomDetail(id), api.getPlayerInfo(id)]);
			rom = r;
			info = p;
			error = null;

			// Si no está descargada aún, auto-descargar para experiencia 1-clic tipo Netflix
			if (!p.is_downloaded && !autoDownloadStarted && (r.download_url || r.torrent_path)) {
				autoDownloadStarted = true;
				await api.enqueueDownload(id);
				await refreshDownloads();
			}
		} catch (e) {
			error = String(e);
		} finally {
			loading = false;
		}
	}

	function revealHud() {
		hudVisible = true;
		if (hudTimer) clearTimeout(hudTimer);
		hudTimer = setTimeout(() => {
			if (info?.is_downloaded && info?.supported_in_app && info.engine_type === 'wasm') hudVisible = false;
		}, 3200);
	}

	function sendSaveState() {
		if (info?.engine_type === 'native') {
			void sendNativeCmd('SAVE_STATE');
			return;
		}
		iframeEl?.contentWindow?.postMessage({ type: 'romvault:save-state' }, '*');
		addToast('Guardando estado…', 'info');
	}

	function sendLoadState() {
		if (info?.engine_type === 'native') {
			void sendNativeCmd('LOAD_STATE');
			return;
		}
		iframeEl?.contentWindow?.postMessage({ type: 'romvault:load-state' }, '*');
		addToast('Cargando último estado…', 'info');
	}

	function sendSaveSram() {
		iframeEl?.contentWindow?.postMessage({ type: 'romvault:save-sram' }, '*');
		addToast('Guardando partida SRAM…', 'info');
	}

	function reloadPlayer() {
		if (info?.engine_type === 'native') {
			void startEmbeddedNative();
			return;
		}
		playerError = null;
		gameStarted = false;
		playerStatusText = 'Reiniciando núcleo…';
		iframeSlow = false;
		iframeKey += 1;
	}

	async function retryCurrentDownload() {
		if (!rom) return;
		try {
			if (dlTask?.status === 'paused') {
				await api.resumeDownload(dlTask.id);
			} else if (dlTask?.status === 'error' || dlTask?.status === 'cancelled') {
				await api.retryDownload(dlTask.id);
			} else {
				await api.enqueueDownload(rom.id);
			}
			await refreshDownloads();
			addToast('Reintentando descarga…', 'info');
		} catch (e) {
			addToast(String(e), 'error');
		}
	}

	async function launchNativeFallback() {
		if (!rom) return;
		try {
			const msg = await api.launchRom(rom.id);
			addToast(msg, 'success');
		} catch (e) {
			addToast(String(e), 'error');
		}
	}

	onMount(() => {
		const id = decodeURIComponent(page.params.id ?? '');
		currentRomId = id;
		loadState(id);
		// Polling suave de respaldo solo mientras haya descarga activa
		const poll = setInterval(async () => {
			if (!info || info.is_downloaded) {
				clearInterval(poll);
				return;
			}
			const status = dlTask?.status;
			if (status === 'error' || status === 'paused' || status === 'cancelled') {
				return;
			}
			await refreshDownloads();
			await syncDownloadedState(id);
		}, 2500);

		const onMsg = (ev: MessageEvent) => {
			const data = ev.data;
			if (!data?.type) return;
			if (data.type === 'romvault:state-saved') addToast('Estado guardado en ~/Games/States/romvault/', 'success');
			if (data.type === 'romvault:state-loaded') addToast('Estado restaurado', 'success');
			if (data.type === 'romvault:sram-saved') addToast('Partida guardada en ~/Games/Saves/romvault/', 'success');
			if (data.type === 'romvault:player-status') playerStatusText = data.status;
			if (data.type === 'romvault:game-started') {
				gameStarted = true;
				playerStatusText = null;
				playerError = null;
				iframeSlow = false;
				if (iframeTimer) clearTimeout(iframeTimer);
			}
			if (data.type === 'romvault:telemetry' && data.kind === 'error') {
				const msg = String(data.message || 'Error desconocido en el motor integrado');
				if (/permission was denied|wake-lock|wakelock|feature-policy|notallowederror/i.test(msg)) {
					return;
				}
				if (!gameStarted) {
					playerError = msg;
				}
			}
		};
		let unlistenNative: (() => void) | null = null;
		api.onNativePlayerEvent((ev) => {
			if (ev.rom_id && ev.rom_id !== id) return;
			if (ev.event === 'downloading_core' || ev.event === 'loading') {
				nativeStatusMsg = ev.message;
			} else if (ev.event === 'started') {
				nativeRunning = true;
				nativeStarting = false;
				playerError = null;
				nativeStatusMsg = ev.message;
			} else if (ev.event === 'state_saved') {
				addToast(`Estado guardado (${ev.message}) en ~/Games/States/romvault/`, 'success');
			} else if (ev.event === 'state_loaded') {
				addToast('Estado restaurado', 'success');
			} else if (ev.event === 'state_error') {
				addToast(ev.message, 'info');
			} else if (ev.event === 'error') {
				nativeRunning = false;
				nativeStarting = false;
				playerError = ev.message;
			} else if (ev.event === 'exited') {
				nativeRunning = false;
				nativeStarting = false;
				nativeStatusMsg = 'Sesión finalizada (partida SRAM guardada)';
			}
		})
			.then((fn) => {
				unlistenNative = fn;
			})
			.catch(() => {});

		window.addEventListener('message', onMsg);
		revealHud();
		return () => {
			clearInterval(poll);
			if (hudTimer) clearTimeout(hudTimer);
			if (iframeTimer) clearTimeout(iframeTimer);
			window.removeEventListener('message', onMsg);
			unlistenNative?.();
			if (info?.engine_type === 'native' && nativeRunning) {
				void api.stopNativePlayer().catch(() => {});
			}
		};
	});
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
	onmousemove={revealHud}
	class="fixed inset-0 z-50 flex flex-col bg-[#07080f] text-white"
>
	<!-- HUD superior auto-ocultable -->
	<div
		class="pointer-events-none fixed inset-x-0 top-0 z-50 flex items-center justify-between gap-4 bg-gradient-to-b from-black/90 via-black/55 to-transparent px-6 py-4 transition-opacity duration-300 {hudVisible ? 'opacity-100' : 'opacity-0'}"
	>
		<div class="pointer-events-auto flex items-center gap-3">
			<button
				type="button"
				onclick={exitPlayer}
				class="flex items-center gap-2 rounded-full border border-white/15 bg-black/85 px-4 py-2 text-sm font-bold text-white transition hover:bg-white hover:text-slate-950"
			>
				<Icon name="chevron-left" size={18} />
				<span>Salir</span>
			</button>
			{#if rom && info}
				<div class="hidden sm:block">
					<div class="text-sm font-black leading-tight text-white">{rom.clean_title}</div>
					<div class="text-[11px] font-semibold text-[#00d4ff]">{info.engine_label}</div>
				</div>
			{/if}
		</div>

		{#if info?.is_downloaded}
			<div class="pointer-events-auto flex items-center gap-2">
				{#if info.supported_in_app}
					<button
						type="button"
						onclick={sendSaveState}
						class="rounded-full border border-white/15 bg-black/85 px-3.5 py-2 text-xs font-bold text-white hover:bg-[#00d4ff] hover:text-slate-950"
					>
						Guardar estado
					</button>
					{#if info.engine_type === 'wasm'}
						<button
							type="button"
							onclick={sendSaveSram}
							class="rounded-full border border-white/15 bg-black/60 px-3.5 py-2 text-xs font-bold text-white hover:bg-[#00d4ff] hover:text-slate-950"
						>
							Guardar SRAM
						</button>
					{/if}
					<button
						type="button"
						onclick={sendLoadState}
						class="rounded-full border border-white/15 bg-black/60 px-3.5 py-2 text-xs font-bold text-white hover:bg-[#00d4ff] hover:text-slate-950"
					>
						Cargar estado
					</button>
				{/if}
				<button
					type="button"
					onclick={reloadPlayer}
					class="rounded-full border border-white/15 bg-black/60 px-3.5 py-2 text-xs font-bold text-white hover:bg-white/20"
				>
					{info.engine_type === 'native' ? 'Reiniciar motor' : 'Recargar'}
				</button>
			</div>
		{/if}
	</div>

	{#if loading}
		<div class="flex flex-1 flex-col items-center justify-center gap-4">
			<div class="h-12 w-12 animate-spin rounded-full border-4 border-[#00d4ff]/20 border-t-[#00d4ff]"></div>
			<p class="text-sm font-semibold text-slate-300">Preparando motor integrado…</p>
		</div>
	{:else if error}
		<div class="flex flex-1 flex-col items-center justify-center gap-4 px-6 text-center">
			<p class="text-xl font-black text-rose-300">No se pudo iniciar el juego</p>
			<p class="max-w-md text-sm text-slate-400">{error}</p>
			<button onclick={() => goto('/')} class="rounded-xl bg-white px-6 py-3 text-sm font-black text-slate-950">Volver al inicio</button>
		</div>
	{:else if info && !info.is_downloaded}
		<!-- Pantalla cine de auto-descarga antes de arrancar -->
		<div class="relative flex flex-1 flex-col items-center justify-center overflow-hidden px-6 text-center">
			<div class="relative z-10 flex max-w-md flex-col items-center gap-5">
				{#if coverSrc}
					<img src={coverSrc} alt={rom?.clean_title} class="h-56 w-auto rounded-2xl shadow-2xl" />
				{/if}
				<div>
					<h1 class="text-2xl font-black text-white">{rom?.clean_title}</h1>
					<p class="mt-1 text-sm {dlTask?.status === 'error' ? 'text-rose-300' : 'text-slate-300'}">
						{#if dlTask?.status === 'error'}
							Error al descargar: {dlTask.error_message ?? 'No se pudo completar la descarga'}
						{:else if dlTask?.status === 'paused'}
							Descarga pausada: {dlTask.error_message ?? 'Pulsa Reanudar para continuar'}
						{:else if dlTask?.status === 'verifying'}
							Verificando hashes y preparando motor…
						{:else}
							Descargando para reproducir al instante dentro de ROMVault…
						{/if}
					</p>
				</div>

				<div class="h-2.5 w-full overflow-hidden rounded-full bg-white/10">
					<div
						class="h-full rounded-full transition-all duration-300 {dlTask?.status === 'error'
							? 'bg-rose-500'
							: 'bg-[#00d4ff]'}"
						style="width: {dlTask?.progress_pct ?? 4}%"
					></div>
				</div>

				{#if dlTask}
					<div class="flex w-full justify-between text-xs font-semibold tabular-nums text-slate-400">
						<span>{formatBytes(dlTask.downloaded_bytes)} / {formatBytes(dlTask.total_bytes)} ({dlTask.progress_pct.toFixed(0)}%)</span>
						<span>{formatSpeed(dlTask.speed_bps)} · ETA {formatEta(dlTask.eta_seconds)}</span>
					</div>
				{/if}

				{#if dlTask?.status === 'error' || dlTask?.status === 'paused'}
					<div class="flex items-center gap-3 pt-1">
						<button
							type="button"
							onclick={retryCurrentDownload}
							class="rounded-xl bg-[#00d4ff] px-5 py-2.5 text-sm font-extrabold text-slate-950 hover:bg-[#38bdf8]"
						>
							{dlTask.status === 'paused' ? 'Reanudar descarga' : 'Reintentar descarga'}
						</button>
						<button
							type="button"
							onclick={() => (window.history.length > 1 ? window.history.back() : goto('/'))}
							class="rounded-xl border border-white/15 bg-white/10 px-5 py-2.5 text-sm font-bold text-white hover:bg-white/20"
						>
							Volver
						</button>
					</div>
				{/if}
			</div>
		</div>
	{:else if info && info.supported_in_app && info.engine_type === 'wasm'}
		<!-- Motor Libretro WASM integrado dentro de la app -->
		<div class="relative h-full w-full">
			{#if info.needs_bios_warning}
				<div class="absolute inset-x-6 top-16 z-40 rounded-xl border border-amber-400/40 bg-[#1a1622]/95 px-4 py-2.5 text-xs text-amber-200 shadow-lg">
					<strong>Aviso BIOS:</strong> {info.needs_bios_warning}
				</div>
			{/if}

			{#if playerError}
				<div class="absolute inset-0 z-40 flex flex-col items-center justify-center gap-4 bg-[#07080f]/95 px-6 text-center">
					<p class="text-xl font-black text-rose-300">Error al iniciar {info.engine_label}</p>
					<p class="max-w-lg text-sm text-slate-300">{playerError}</p>
					<div class="flex flex-wrap items-center justify-center gap-3">
						<button type="button" onclick={reloadPlayer} class="rounded-xl bg-[#00d4ff] px-5 py-2.5 text-sm font-extrabold text-slate-950 hover:bg-[#38bdf8]">
							Reintentar
						</button>
						<button type="button" onclick={() => goto('/')} class="rounded-xl border border-white/15 bg-white/10 px-5 py-2.5 text-sm font-bold text-white hover:bg-white/20">
							Volver
						</button>
					</div>
				</div>
			{/if}

			{#key iframeKey}
				<iframe
					bind:this={iframeEl}
					src={info.player_url}
					title={rom?.clean_title ?? 'ROMVault Player'}
					allow="autoplay; fullscreen; gamepad; screen-wake-lock"
					onload={() => {
						iframeSlow = false;
						if (iframeTimer) clearTimeout(iframeTimer);
					}}
					class="h-full w-full border-0 bg-[#07080f]"
				></iframe>
			{/key}

			{#if playerStatusText && !playerError}
				<div class="pointer-events-none absolute bottom-5 left-5 z-40 rounded-xl border border-white/10 bg-[#121426]/95 px-3.5 py-2 text-xs font-semibold text-[#00d4ff]">
					{playerStatusText}
				</div>
			{/if}

			{#if iframeSlow && !playerError}
				<div class="absolute bottom-5 right-5 z-40 flex items-center gap-3 rounded-2xl border border-amber-400/40 bg-[#121426] px-4 py-3 text-xs text-slate-200 shadow-xl">
					<span>El núcleo WASM está tardando en cargar.</span>
					<button
						type="button"
						onclick={reloadPlayer}
						class="rounded-lg bg-[#00d4ff] px-3 py-1.5 font-extrabold text-slate-950 hover:bg-[#38bdf8]"
					>
						Reintentar
					</button>
				</div>
			{/if}
		</div>
	{:else if info && info.supported_in_app && info.engine_type === 'native'}
		<!-- Motor Libretro GL nativo embebido en ROMVault (Dreamcast / PS2 / 3DS / PS1 .7z) -->
		<div class="flex flex-1 flex-col items-center justify-center gap-6 px-6 pt-16 text-center">
			{#if coverSrc}
				<img src={coverSrc} alt={rom?.clean_title} class="h-52 w-auto rounded-2xl border border-white/10 shadow-2xl" />
			{/if}

			<div class="max-w-xl space-y-2">
				<span class="inline-flex items-center gap-2 rounded-full border border-[#00d4ff]/40 bg-[#00d4ff]/15 px-3.5 py-1 text-xs font-extrabold text-[#00d4ff]">
					{info.engine_label}
				</span>
				<h1 class="text-3xl font-black text-white">{rom?.clean_title}</h1>
				<p class="text-sm {playerError ? 'text-rose-300' : 'text-slate-300'}">
					{playerError ?? nativeStatusMsg}
				</p>
			</div>

			{#if info.needs_bios_warning}
				<div class="max-w-xl rounded-xl border border-amber-400/35 bg-amber-500/10 px-4 py-2.5 text-xs text-amber-200">
					{info.needs_bios_warning}
				</div>
			{/if}

			<div class="flex flex-wrap items-center justify-center gap-3">
				{#if nativeRunning}
					<button
						type="button"
						onclick={() => sendNativeCmd('SAVE_STATE')}
						class="rounded-2xl bg-[#00d4ff] px-5 py-3 text-sm font-extrabold text-slate-950 hover:bg-[#38bdf8]"
					>
						Guardar estado (F5)
					</button>
					<button
						type="button"
						onclick={() => sendNativeCmd('LOAD_STATE')}
						class="rounded-2xl border border-white/15 bg-white/10 px-5 py-3 text-sm font-bold text-white hover:bg-white/20"
					>
						Cargar estado (F7)
					</button>
					<button
						type="button"
						onclick={() => sendNativeCmd('TOGGLE_FULLSCREEN')}
						class="rounded-2xl border border-white/15 bg-white/10 px-5 py-3 text-sm font-bold text-white hover:bg-white/20"
					>
						Pantalla completa (F11)
					</button>
					<button
						type="button"
						onclick={() => sendNativeCmd('QUIT')}
						class="rounded-2xl border border-rose-400/35 bg-rose-500/15 px-5 py-3 text-sm font-bold text-rose-200 hover:bg-rose-500/30"
					>
						Detener (Esc)
					</button>
				{:else}
					<button
						type="button"
						disabled={nativeStarting}
						onclick={startEmbeddedNative}
						class="flex items-center gap-2 rounded-2xl bg-white px-7 py-3.5 text-base font-black text-slate-950 hover:bg-[#00d4ff] disabled:opacity-60"
					>
						<Icon name="play" size={20} />
						<span>{nativeStarting ? 'Iniciando motor integrado…' : 'Iniciar / Reabrir juego'}</span>
					</button>
				{/if}
			</div>

			<div class="max-w-2xl rounded-2xl border border-white/10 bg-[#121426] px-5 py-3.5 text-xs text-slate-300">
				<div class="font-bold text-white">Controles integrados (Teclado, Mando automático y Táctil 3DS con ratón)</div>
				<p class="mt-1 leading-relaxed text-slate-400">
					Stick: <code>WASD</code> · Cruceta: <code>Flechas</code> · Botones: <code>Z/X/U/I</code> · L/R: <code>Q/E</code> · Start/Select: <code>Enter / Shift Der.</code> · Guardar/Cargar: <code>F5 / F7</code> · Pantalla completa: <code>F11</code> · Salir: <code>Esc</code> (o <code>Select+Start</code> en mando).
				</p>
			</div>
		</div>
	{:else if info && !info.supported_in_app}
		<!-- Respaldo para consolas no reconocidas -->
		<div class="flex flex-1 flex-col items-center justify-center gap-5 px-6 text-center">
			{#if coverSrc}
				<img src={coverSrc} alt={rom?.clean_title} class="h-60 w-auto rounded-2xl shadow-2xl" />
			{/if}
			<h1 class="text-3xl font-black text-white">{rom?.clean_title}</h1>
			<p class="max-w-lg text-sm text-slate-300">{info.engine_label}</p>
			<button
				type="button"
				onclick={launchNativeFallback}
				class="flex items-center gap-2 rounded-2xl bg-white px-7 py-3.5 text-base font-black text-slate-950 hover:bg-[#00d4ff]"
			>
				<Icon name="play" size={20} /> Reintentar
			</button>
		</div>
	{/if}
</div>
