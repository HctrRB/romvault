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
	class="relative mx-auto flex w-full max-w-[1800px] flex-col gap-1"
	style="content-visibility: auto; contain-intrinsic-size: auto 400px;"
>
	<div class="flex items-end justify-between px-6 lg:px-10">
		<div class="flex items-baseline gap-3">
			<h2 class="text-xl font-semibold tracking-tight text-white lg:text-2xl">{title}</h2>
			{#if subtitle}
				<p class="hidden text-xs font-medium text-zinc-500 sm:block">
					{subtitle} · {t('shelf.titles', { count: items.length })}
				</p>
			{/if}
		</div>

		<div class="flex items-center gap-1.5 py-1">
			{#if onViewAll}
				<button
					type="button"
					data-bp-focus="true"
					onclick={onViewAll}
					class="bp-focusable rounded-md px-2.5 py-1.5 text-xs font-medium text-zinc-400 transition hover:bg-white/[0.06] hover:text-white"
				>
					{t('shelf.viewAll')}
				</button>
			{/if}
			<button
				type="button"
				onclick={() => scrollBy(-680)}
				class="flex h-8 w-8 items-center justify-center rounded-md border border-white/[0.08] bg-[#111114] text-zinc-400 transition hover:border-white/20 hover:text-white"
				aria-label={t('shelf.scrollLeft')}
			>
				<Icon name="chevron-left" size={16} />
			</button>
			<button
				type="button"
				onclick={() => scrollBy(680)}
				class="flex h-8 w-8 items-center justify-center rounded-md border border-white/[0.08] bg-[#111114] text-zinc-400 transition hover:border-white/20 hover:text-white"
				aria-label={t('shelf.scrollRight')}
			>
				<Icon name="chevron-right" size={16} />
			</button>
		</div>
	</div>

	<div
		bind:this={scroller}
		class="shelf-scroll -my-3 flex gap-4 overflow-x-auto px-6 py-6 lg:px-10"
	>
		{#if loading}
			{#each Array(6) as _}
				<SkeletonCard />
			{/each}
		{:else if items.length === 0}
			<div class="flex h-40 w-full items-center justify-center rounded-lg border border-dashed border-white/[0.1] bg-[#0b0b0e] px-6 text-center text-sm text-zinc-500">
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
					class="bp-card flex shrink-0 flex-col items-center justify-center gap-1.5 rounded-lg border border-dashed border-white/[0.12] bg-[#111114] text-sm font-semibold text-zinc-300 transition hover:border-white/30 hover:text-white"
				>
					<span>{t('shelf.showMore')}</span>
					<span class="text-xs font-normal text-zinc-500">{t('shelf.moreTitles', { count: remaining })}</span>
				</button>
			{/if}
		{/if}
	</div>
</section>
