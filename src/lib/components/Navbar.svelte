<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { getCurrentWindow } from '@tauri-apps/api/window';
	import Icon from './Icon.svelte';
	import BrandLogo from './BrandLogo.svelte';
	import { activeDownloadCount, toggleDrawer } from '$lib/stores/downloads.svelte';
	import { gamepadState } from '$lib/stores/gamepad.svelte';
	import { i18nState, switchAndPersistLocale, t, type TranslationKey } from '$lib/stores/i18n.svelte';
	import { libraryState } from '$lib/stores/library.svelte';

	const tabs: { href: string; labelKey: TranslationKey }[] = [
		{ href: '/', labelKey: 'nav.home' },
		{ href: '/search', labelKey: 'nav.explore' },
		{ href: '/mylist', labelKey: 'nav.mylist' },
		{ href: '/downloads', labelKey: 'nav.downloads' },
		{ href: '/settings', labelKey: 'nav.settings' }
	];

	function toggleLanguage() {
		void switchAndPersistLocale(i18nState.locale === 'es' ? 'en' : 'es');
	}

	let activeCount = $derived(activeDownloadCount());
	let scrolled = $state(false);
	let searchOpen = $state(false);
	let quickQuery = $state('');
	let searchInput: HTMLInputElement | undefined = $state();

	onMount(() => {
		const onScroll = () => (scrolled = window.scrollY > 24);
		const onKey = (e: KeyboardEvent) => {
			if (page.url.pathname.startsWith('/play/')) return;
			if ((e.ctrlKey && e.key.toLowerCase() === 'k') || (e.key === '/' && (e.target as HTMLElement)?.tagName !== 'INPUT')) {
				e.preventDefault();
				searchOpen = true;
				requestAnimationFrame(() => searchInput?.focus());
			} else if (e.key === 'Escape' && searchOpen) {
				searchOpen = false;
			}
		};
		window.addEventListener('scroll', onScroll, { passive: true });
		window.addEventListener('keydown', onKey);
		return () => {
			window.removeEventListener('scroll', onScroll);
			window.removeEventListener('keydown', onKey);
		};
	});

	function openSearch() {
		searchOpen = true;
		requestAnimationFrame(() => searchInput?.focus());
	}

	function submitQuickSearch(e: Event) {
		e.preventDefault();
		const q = quickQuery.trim();
		searchOpen = false;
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
	class="fixed inset-x-0 top-0 z-40 flex h-16 items-center justify-between gap-4 px-6 transition-colors duration-200 lg:px-10 {scrolled
		? 'border-b border-white/[0.08] bg-[#060608]/96'
		: 'bg-gradient-to-b from-[#060608]/92 via-[#060608]/55 to-transparent'}"
>
	<!-- Marca sobria estilo streaming -->
	<div class="flex items-center gap-8">
		<a
			href="/"
			data-bp-focus="true"
			class="bp-focusable rounded-md px-1 py-0.5 transition hover:opacity-85"
		>
			<BrandLogo size={26} />
		</a>

		<!-- Navegación tipográfica limpia (estilo Max / HBO) -->
		<nav class="hidden items-center gap-6 md:flex">
			{#each tabs as tab}
				<a
					href={tab.href}
					data-bp-focus="true"
					class="bp-focusable relative flex items-center gap-1.5 rounded-sm px-0.5 py-1.5 text-[13px] tracking-wide transition {isActive(tab.href)
						? 'font-semibold text-white'
						: 'font-medium text-zinc-400 hover:text-white'}"
				>
					<span>{t(tab.labelKey)}</span>
					{#if tab.href === '/downloads' && activeCount > 0}
						<span class="h-1.5 w-1.5 rounded-full bg-[#00d4ff]" aria-label={String(activeCount)}></span>
					{/if}
					{#if isActive(tab.href)}
						<span class="absolute inset-x-0 -bottom-0.5 h-[2px] rounded-full bg-white"></span>
					{/if}
				</a>
			{/each}
		</nav>
	</div>

	<!-- Utilidades compactas -->
	<div class="flex items-center gap-2">
		{#if searchOpen}
			<form onsubmit={submitQuickSearch} class="relative hidden sm:block">
				<Icon name="search" size={15} class="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-zinc-400" />
				<input
					bind:this={searchInput}
					bind:value={quickQuery}
					onblur={() => {
						if (!quickQuery.trim()) searchOpen = false;
					}}
					type="text"
					placeholder={t('nav.searchPlaceholder')}
					class="w-60 rounded-md border border-white/15 bg-[#111114] py-1.5 pl-9 pr-3 text-xs font-medium text-white placeholder-zinc-500 outline-none transition focus:border-white/40"
				/>
			</form>
		{:else}
			<button
				type="button"
				data-bp-focus="true"
				onclick={openSearch}
				class="bp-focusable flex h-9 w-9 items-center justify-center rounded-md text-zinc-300 transition hover:bg-white/[0.08] hover:text-white"
				title={t('nav.searchPlaceholder')}
				aria-label={t('nav.searchPlaceholder')}
			>
				<Icon name="search" size={17} />
			</button>
		{/if}

		{#if gamepadState.connected}
			<div
				class="hidden h-9 items-center gap-1.5 rounded-md border border-white/10 bg-[#111114] px-2.5 text-[11px] font-medium text-zinc-300 xl:flex"
				title={gamepadState.name}
			>
				<span class="h-1.5 w-1.5 rounded-full bg-emerald-400"></span>
				<Icon name="gamepad" size={13} />
			</div>
		{/if}

		<button
			type="button"
			data-bp-focus="true"
			onclick={() => toggleDrawer()}
			class="bp-focusable relative flex h-9 items-center gap-1.5 rounded-md px-2.5 text-xs font-medium text-zinc-300 transition hover:bg-white/[0.08] hover:text-white"
			title={t('nav.queueTitle')}
		>
			<Icon name="download" size={16} />
			{#if activeCount > 0}
				<span class="flex h-4 min-w-4 items-center justify-center rounded-full bg-[#00d4ff] px-1 text-[10px] font-bold text-black">
					{activeCount}
				</span>
			{/if}
		</button>

		<button
			type="button"
			data-bp-focus="true"
			onclick={toggleLanguage}
			class="bp-focusable flex h-8 items-center justify-center rounded-md border border-white/[0.12] px-2.5 text-[11px] font-semibold uppercase tracking-wider text-zinc-300 transition hover:border-white/30 hover:text-white"
			title={t('nav.languageTitle')}
			aria-label={t('nav.languageTitle')}
		>
			{i18nState.locale.toUpperCase()}
		</button>

		<button
			type="button"
			data-bp-focus="true"
			onclick={toggleFullscreen}
			class="bp-focusable flex h-9 w-9 items-center justify-center rounded-md text-zinc-300 transition hover:bg-white/[0.08] hover:text-white"
			title={t('nav.fullscreen')}
			aria-label={t('nav.fullscreen')}
		>
			<Icon name="maximize" size={15} />
		</button>
	</div>
</header>
