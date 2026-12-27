<script lang="ts">
	import '../app.css';
	import { onMount } from 'svelte';
	import { fly, fade } from 'svelte/transition';
	import { page } from '$app/state';
	import { getCurrentWindow } from '@tauri-apps/api/window';
	import Navbar from '$lib/components/Navbar.svelte';
	import DownloadQueue from '$lib/components/DownloadQueue.svelte';
	import GamepadHints from '$lib/components/GamepadHints.svelte';
	import { startGamepadEngine } from '$lib/gamepad/gamepad';
	import { initDownloadListeners } from '$lib/stores/downloads.svelte';
	import { api, initMediaBaseUrl } from '$lib/stores/api';
	import { initLocale, t } from '$lib/stores/i18n.svelte';
	import { addToast, libraryState, loadConsolesAndStats, updateRomInShelves } from '$lib/stores/library.svelte';

	let { children } = $props();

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

		window.addEventListener('romvault:toggle-favorite', onFav);
		window.addEventListener('keydown', onKeydown);
		window.addEventListener('wheel', onWheel, { passive: false });
		window.addEventListener('gesturestart', onGesture, { passive: false });
		window.addEventListener('gesturechange', onGesture, { passive: false });
		window.addEventListener('gestureend', onGesture, { passive: false });
		window.addEventListener('touchmove', onTouchMove, { passive: false });
		return () => {
			stopGamepad();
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

<div class="flex min-h-screen flex-col text-slate-100">
	<Navbar />

	<main class="flex-1 pb-14">
		{#key page.url.pathname}
			<div in:fade={{ duration: 120 }}>
				{@render children()}
			</div>
		{/key}
	</main>

	<DownloadQueue />
	<GamepadHints />

	<!-- Notificaciones toast -->
	<div class="pointer-events-none fixed right-6 top-20 z-50 flex flex-col gap-2">
		{#each libraryState.toasts as t (t.id)}
			<div
				in:fly={{ x: 24, duration: 160 }}
				out:fade={{ duration: 120 }}
				class="pointer-events-auto max-w-sm rounded-2xl border px-4 py-3 text-sm font-semibold shadow-xl {t.kind === 'success'
					? 'border-emerald-400/40 bg-emerald-950 text-emerald-200'
					: t.kind === 'error'
						? 'border-rose-400/40 bg-rose-950 text-rose-200'
						: 'border-[#00d4ff]/35 bg-[#161b33] text-slate-100'}"
			>
				{t.text}
			</div>
		{/each}
	</div>
</div>
