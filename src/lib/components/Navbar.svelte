<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { getCurrentWindow } from '@tauri-apps/api/window';
	import Icon from './Icon.svelte';
	import { activeDownloadCount, toggleDrawer } from '$lib/stores/downloads.svelte';
	import { gamepadState } from '$lib/stores/gamepad.svelte';
	import { i18nState, switchAndPersistLocale, t, type TranslationKey } from '$lib/stores/i18n.svelte';
	import { libraryState } from '$lib/stores/library.svelte';

	const tabs: { href: string; labelKey: TranslationKey; icon: string }[] = [
		{ href: '/', labelKey: 'nav.home', icon: 'home' },
		{ href: '/search', labelKey: 'nav.explore', icon: 'search' },
		{ href: '/mylist', labelKey: 'nav.mylist', icon: 'heart' },
		{ href: '/downloads', labelKey: 'nav.downloads', icon: 'download' },
		{ href: '/settings', labelKey: 'nav.settings', icon: 'settings' }
	];

	function toggleLanguage() {
		void switchAndPersistLocale(i18nState.locale === 'es' ? 'en' : 'es');
	}

	let activeCount = $derived(activeDownloadCount());
	let scrolled = $state(false);
	let quickQuery = $state('');
	let searchInput: HTMLInputElement | undefined = $state();

	onMount(() => {
		const onScroll = () => (scrolled = window.scrollY > 28);
		const onKey = (e: KeyboardEvent) => {
			if ((e.ctrlKey && e.key.toLowerCase() === 'k') || (e.key === '/' && (e.target as HTMLElement)?.tagName !== 'INPUT')) {
				e.preventDefault();
				searchInput?.focus();
			}
		};
		window.addEventListener('scroll', onScroll, { passive: true });
		window.addEventListener('keydown', onKey);
		return () => {
			window.removeEventListener('scroll', onScroll);
			window.removeEventListener('keydown', onKey);
		};
	});

	function submitQuickSearch(e: Event) {
		e.preventDefault();
		const q = quickQuery.trim();
		goto(q ? `/search?q=${encodeURIComponent(q)}` : '/search');
	}

	async function toggleFullscreen() {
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

	function isActive(href: string): boolean {
		const path = page.url.pathname;
		return href === '/' ? path === '/' : path.startsWith(href);
	}
</script>

<header
	class="fixed inset-x-0 top-0 z-40 flex items-center justify-between gap-4 px-6 py-3 transition-colors duration-200 lg:px-10 {scrolled
		? 'border-b border-white/10 bg-[#07080f]/96 shadow-xl'
		: 'bg-gradient-to-b from-[#07080f]/95 via-[#07080f]/65 to-transparent'}"
>
	<div class="flex items-center gap-6">
		<a
			href="/"
			data-bp-focus="true"
			class="bp-focusable flex items-center gap-2.5 rounded-xl px-1.5 py-1 text-white transition hover:opacity-90"
		>
			<div class="flex h-9 w-9 items-center justify-center rounded-xl bg-gradient-to-br from-[#00d4ff] via-sky-500 to-indigo-600 shadow-lg shadow-[#00d4ff]/30">
				<Icon name="gamepad" size={20} class="text-slate-950" />
			</div>
			<div class="leading-none">
				<div class="text-xl font-black tracking-tight text-white">ROM<span class="text-[#00d4ff]">Vault</span></div>
				<div class="mt-0.5 text-[9px] font-bold uppercase tracking-[0.26em] text-slate-400">Open Arcade</div>
			</div>
		</a>

		<nav class="hidden items-center gap-1 md:flex">
			{#each tabs as tab}
				<a
					href={tab.href}
					data-bp-focus="true"
					class="bp-focusable relative flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-sm font-semibold transition {isActive(tab.href)
						? 'bg-white text-slate-950 shadow-lg'
						: 'text-slate-300 hover:bg-white/10 hover:text-white'}"
				>
					<span>{t(tab.labelKey)}</span>
					{#if tab.href === '/downloads' && activeCount > 0}
						<span
							class="ml-0.5 flex h-4 min-w-4 items-center justify-center rounded-full px-1 text-[10px] font-black {isActive(tab.href)
								? 'bg-[#00d4ff] text-slate-950'
								: 'bg-[#e50914] text-white'}"
						>
							{activeCount}
						</span>
					{/if}
				</a>
			{/each}
		</nav>
	</div>

	<div class="flex items-center gap-2.5">
		<form onsubmit={submitQuickSearch} class="relative hidden sm:block">
			<Icon name="search" size={15} class="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-slate-400" />
			<input
				bind:this={searchInput}
				bind:value={quickQuery}
				type="text"
				placeholder={t('nav.searchPlaceholder')}
				class="w-44 rounded-full border border-white/10 bg-[#0c0e1a]/92 py-1.5 pl-9 pr-3 text-xs font-medium text-white placeholder-slate-400 outline-none transition-[width,border-color] focus:w-64 focus:border-[#00d4ff] focus:bg-[#0c0f1e]"
			/>
		</form>

		{#if gamepadState.connected}
			<div
				class="hidden items-center gap-1.5 rounded-full border border-emerald-400/30 bg-emerald-500/10 px-2.5 py-1 text-[11px] font-bold text-emerald-300 xl:flex"
				title={gamepadState.name}
			>
				<span class="h-2 w-2 animate-pulse rounded-full bg-emerald-400"></span>
				<Icon name="gamepad" size={13} />
			</div>
		{/if}

		<button
			type="button"
			data-bp-focus="true"
			onclick={toggleLanguage}
			class="bp-focusable flex h-9 items-center justify-center rounded-full border border-white/10 bg-[#151728]/92 px-3 text-[11px] font-black uppercase tracking-wider text-slate-100 transition hover:border-[#00d4ff]/50 hover:text-[#00d4ff]"
			title={t('nav.languageTitle')}
			aria-label={t('nav.languageTitle')}
		>
			{i18nState.locale.toUpperCase()}
		</button>

		<button
			type="button"
			data-bp-focus="true"
			onclick={() => toggleDrawer()}
			class="bp-focusable relative flex h-9 items-center gap-1.5 rounded-full border border-white/10 bg-[#151728]/92 px-3 text-xs font-bold text-slate-100 transition hover:bg-white/15"
			title={t('nav.queueTitle')}
		>
			<Icon name="download" size={15} />
			<span class="hidden lg:inline">{t('nav.queue')}</span>
			{#if activeCount > 0}
				<span class="flex h-4 min-w-4 items-center justify-center rounded-full bg-[#00d4ff] px-1 text-[10px] font-black text-slate-950">
					{activeCount}
				</span>
			{/if}
		</button>

		<button
			type="button"
			data-bp-focus="true"
			onclick={toggleFullscreen}
			class="bp-focusable flex h-9 w-9 items-center justify-center rounded-full border border-white/10 bg-[#151728]/92 text-slate-100 transition hover:bg-white/15"
			title={t('nav.fullscreen')}
			aria-label={t('nav.fullscreen')}
		>
			<Icon name="maximize" size={15} />
		</button>
	</div>
</header>
