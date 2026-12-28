<script lang="ts">
	import '../app.css';
	import { onMount } from 'svelte';
	import { fly, fade } from 'svelte/transition';
	import { page } from '$app/state';
	import { getCurrentWindow } from '@tauri-apps/api/window';
	import { getCurrentWebview } from '@tauri-apps/api/webview';
	import Navbar from '$lib/components/Navbar.svelte';
	import DownloadQueue from '$lib/components/DownloadQueue.svelte';
	import GamepadHints from '$lib/components/GamepadHints.svelte';
	import ImportModal from '$lib/components/ImportModal.svelte';
	import { startGamepadEngine } from '$lib/gamepad/gamepad';
	import { initDownloadListeners } from '$lib/stores/downloads.svelte';
	import { api, initMediaBaseUrl } from '$lib/stores/api';
	import { initLocale, t } from '$lib/stores/i18n.svelte';
	import { addToast, libraryState, loadConsolesAndStats, updateRomInShelves } from '$lib/stores/library.svelte';

	let { children } = $props();
	let dragHover = $state(false);
	let dropImportOpen = $state(false);
	let droppedPaths = $state<string[]>([]);

	onMount(() => {
		void initMediaBaseUrl();
		void initLocale();
		loadConsolesAndStats();
		initDownloadListeners();
		const stopGamepad = startGamepadEngine();

		const onFav = async (ev: Event) => {
			const romId = (ev as CustomEvent<{ romId: string }>).detail?.romId;
			if (!romId) return;
			try {
				const fav = await api.toggleFavorite(romId);
				const updated = await api.getRomDetail(romId);
				updateRomInShelves(updated);
				addToast(`${fav ? t('detail.addedFav') : t('detail.removedFav')}: ${updated.clean_title}`, 'info');
			} catch (e) {
				addToast(String(e), 'error');
			}
		};

		// Bloquear zoom accidental por pinch-to-zoom (touchpad dos dedos), Ctrl+rueda o Ctrl+/-/0
		const onWheel = (ev: WheelEvent) => {
			if (ev.ctrlKey || ev.metaKey) {
				ev.preventDefault();
			}
		};
		const onGesture = (ev: Event) => {
			ev.preventDefault();
		};
		const onTouchMove = (ev: TouchEvent) => {
			if (ev.touches.length > 1) {
				ev.preventDefault();
			}
		};

		const onKeydown = async (ev: KeyboardEvent) => {
			if ((ev.ctrlKey || ev.metaKey) && ['+', '=', '-', '_', '0'].includes(ev.key)) {
				ev.preventDefault();
				return;
			}
			if (ev.key === 'F11') {
				ev.preventDefault();
				try {
					const win = getCurrentWindow();
					const cur = await win.isFullscreen();
					await win.setFullscreen(!cur);
					libraryState.isFullscreen = !cur;
				} catch {
					if (document.fullscreenElement) {
						await document.exitFullscreen().catch(() => {});
						libraryState.isFullscreen = false;
					} else {
						await document.documentElement.requestFullscreen().catch(() => {});
						libraryState.isFullscreen = true;
					}
				}
			}
		};

		let unlistenDrag: (() => void) | null = null;
		try {
			void getCurrentWebview()
				.onDragDropEvent((event) => {
					if (page.url.pathname.startsWith('/play/')) return;
					if (event.payload.type === 'over' || event.payload.type === 'enter') {
						dragHover = true;
					} else if (event.payload.type === 'leave') {
						dragHover = false;
					} else if (event.payload.type === 'drop') {
						dragHover = false;
						if (event.payload.paths && event.payload.paths.length > 0) {
							droppedPaths = [...event.payload.paths];
							dropImportOpen = true;
						}
					}
				})
				.then((fn) => {
					unlistenDrag = fn;
				})
				.catch(() => {});
		} catch {
			// fuera de Tauri
		}

		window.addEventListener('romvault:toggle-favorite', onFav);
		window.addEventListener('keydown', onKeydown);
		window.addEventListener('wheel', onWheel, { passive: false });
		window.addEventListener('gesturestart', onGesture, { passive: false });
		window.addEventListener('gesturechange', onGesture, { passive: false });
		window.addEventListener('gestureend', onGesture, { passive: false });
		window.addEventListener('touchmove', onTouchMove, { passive: false });
		return () => {
			stopGamepad();
			unlistenDrag?.();
			window.removeEventListener('romvault:toggle-favorite', onFav);
			window.removeEventListener('keydown', onKeydown);
			window.removeEventListener('wheel', onWheel);
			window.removeEventListener('gesturestart', onGesture);
			window.removeEventListener('gesturechange', onGesture);
			window.removeEventListener('gestureend', onGesture);
			window.removeEventListener('touchmove', onTouchMove);
		};
	});
</script>

<div class="flex min-h-screen flex-col bg-[#060608] text-zinc-100">
	<Navbar />

	<main class="flex-1 pb-12">
		{#key page.url.pathname}
			<div in:fade={{ duration: 120 }}>
				{@render children()}
			</div>
		{/key}
	</main>

	<DownloadQueue />
	<GamepadHints />

	{#if dragHover}
		<div class="pointer-events-none fixed inset-0 z-50 flex items-center justify-center bg-black/85 p-8">
			<div class="rounded-2xl border border-dashed border-white/40 bg-[#111114] px-10 py-8 text-center shadow-2xl">
				<p class="text-lg font-bold tracking-tight text-white">{t('import.dropOverlay')}</p>
			</div>
		</div>
	{/if}

	<ImportModal
		bind:openModal={dropImportOpen}
		initialPaths={droppedPaths}
		onClose={() => (droppedPaths = [])}
	/>

	<!-- Notificaciones toast -->
	<div class="pointer-events-none fixed right-6 top-20 z-50 flex flex-col gap-2">
		{#each libraryState.toasts as toast (toast.id)}
			<div
				in:fly={{ x: 20, duration: 160 }}
				out:fade={{ duration: 120 }}
				class="pointer-events-auto max-w-sm rounded-lg border px-4 py-3 text-sm font-medium shadow-2xl {toast.kind === 'success'
					? 'border-emerald-500/35 bg-[#0d1612] text-emerald-200'
					: toast.kind === 'error'
						? 'border-rose-500/35 bg-[#190e10] text-rose-200'
						: 'border-white/15 bg-[#141418] text-zinc-100'}"
			>
				{toast.text}
			</div>
		{/each}
	</div>
</div>
