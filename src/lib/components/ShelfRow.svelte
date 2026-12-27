<script lang="ts">
	import Card from './Card.svelte';
	import SkeletonCard from './SkeletonCard.svelte';
	import Icon from './Icon.svelte';
	import type { RomEntry } from '$lib/stores/api';
	import { t } from '$lib/stores/i18n.svelte';

	interface Props {
		title: string;
		subtitle?: string | null;
		accentColor?: string;
		items: RomEntry[];
		loading?: boolean;
		onSelectRom?: (rom: RomEntry) => void;
		onViewAll?: () => void;
	}

	let {
		title,
		subtitle = null,
		accentColor = '#00d4ff',
		items = [],
		loading = false,
		onSelectRom,
		onViewAll
	}: Props = $props();

	let scroller: HTMLDivElement | undefined = $state();
	let visibleCount = $state(10);

	let visibleItems = $derived(items.slice(0, visibleCount));
	let remaining = $derived(Math.max(0, items.length - visibleCount));

	function scrollBy(delta: number) {
		if (delta > 0 && remaining > 0) {
			visibleCount = Math.min(items.length, visibleCount + 8);
		}
		scroller?.scrollBy({ left: delta, behavior: 'smooth' });
	}
</script>

<section
	class="relative flex flex-col gap-3"
	style="content-visibility: auto; contain-intrinsic-size: auto 430px;"
>
	<div class="flex items-end justify-between px-6 lg:px-10">
		<div class="flex items-center gap-3">
			<span class="h-7 w-1.5 rounded-full" style="background: {accentColor}; box-shadow: 0 0 12px {accentColor}99;"></span>
			<div>
				<h2 class="text-2xl font-extrabold tracking-tight text-white lg:text-[26px]">{title}</h2>
				{#if subtitle}
					<p class="text-xs font-medium text-slate-400">{subtitle} · {t('shelf.titles', { count: items.length })}</p>
				{/if}
			</div>
		</div>

		<div class="flex items-center gap-2">
			{#if onViewAll}
				<button
					type="button"
					data-bp-focus="true"
					onclick={onViewAll}
					class="bp-focusable rounded-xl border border-white/10 bg-white/[0.05] px-3.5 py-1.5 text-xs font-semibold text-slate-200 transition hover:bg-white/10 hover:text-white"
				>
					{t('shelf.viewAll')}
				</button>
			{/if}
			<button
				type="button"
				onclick={() => scrollBy(-680)}
				class="flex h-9 w-9 items-center justify-center rounded-xl border border-white/10 bg-white/[0.05] text-slate-300 transition hover:bg-white/15 hover:text-white"
				aria-label={t('shelf.scrollLeft')}
			>
				<Icon name="chevron-left" size={18} />
			</button>
			<button
				type="button"
				onclick={() => scrollBy(680)}
				class="flex h-9 w-9 items-center justify-center rounded-xl border border-white/10 bg-white/[0.05] text-slate-300 transition hover:bg-white/15 hover:text-white"
				aria-label={t('shelf.scrollRight')}
			>
				<Icon name="chevron-right" size={18} />
			</button>
		</div>
	</div>

	<div
		bind:this={scroller}
		class="shelf-scroll flex gap-5 overflow-x-auto px-6 pb-5 pt-2 lg:px-10"
	>
		{#if loading}
			{#each Array(6) as _}
				<SkeletonCard />
			{/each}
		{:else if items.length === 0}
			<div class="flex h-44 w-full items-center justify-center rounded-2xl border border-dashed border-white/10 bg-white/[0.02] px-6 text-center text-sm text-slate-400">
				{t('shelf.empty')}
			</div>
		{:else}
			{#each visibleItems as rom (rom.id)}
				<Card {rom} onclick={onSelectRom} />
			{/each}
			{#if remaining > 0}
				<button
					type="button"
					onclick={() => (visibleCount = items.length)}
					class="bp-card flex shrink-0 flex-col items-center justify-center gap-2 rounded-2xl border border-dashed border-white/15 bg-[#121424] text-sm font-bold text-slate-200 hover:border-[#00d4ff]/60 hover:text-[#00d4ff]"
				>
					<span>{t('shelf.showMore')}</span>
					<span class="text-xs font-semibold text-slate-400">{t('shelf.moreTitles', { count: remaining })}</span>
				</button>
			{/if}
		{/if}
	</div>
</section>
