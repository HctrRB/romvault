<script lang="ts">
	import { t } from '$lib/stores/i18n.svelte';
</script>

<div class="fixed inset-x-0 bottom-0 z-30 flex items-center justify-between border-t border-white/10 bg-[#0b0c15]/96 px-6 py-2 text-xs font-semibold text-slate-300 lg:px-10">
	<div class="flex flex-wrap items-center gap-4">
		<span class="flex items-center gap-1.5">
			<kbd class="flex h-5 w-5 items-center justify-center rounded-full bg-emerald-500/90 text-[10px] font-black text-slate-950">A</kbd>
			{t('hints.select')}
		</span>
		<span class="flex items-center gap-1.5">
			<kbd class="flex h-5 w-5 items-center justify-center rounded-full bg-rose-500/90 text-[10px] font-black text-white">B</kbd>
			{t('hints.back')}
		</span>
		<span class="flex items-center gap-1.5">
			<kbd class="flex h-5 w-5 items-center justify-center rounded-full bg-blue-500/90 text-[10px] font-black text-white">X</kbd>
			{t('hints.queue')}
		</span>
		<span class="flex items-center gap-1.5">
			<kbd class="flex h-5 w-5 items-center justify-center rounded-full bg-amber-400/95 text-[10px] font-black text-slate-950">Y</kbd>
			{t('hints.favorite')}
		</span>
		<span class="hidden items-center gap-1.5 sm:flex">
			<kbd class="rounded bg-white/15 px-1.5 py-0.5 text-[10px] font-bold">LB/RB</kbd>
			{t('hints.sections')}
		</span>
	</div>
	<div class="hidden text-[11px] text-slate-500 md:block">
		{t('hints.keyboard')}
	</div>
</div>
