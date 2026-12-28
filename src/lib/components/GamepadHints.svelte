<script lang="ts">
	import { gamepadState } from '$lib/stores/gamepad.svelte';
	import { t } from '$lib/stores/i18n.svelte';
</script>

{#if gamepadState.connected}
	<div class="pointer-events-none fixed bottom-4 right-6 z-30 hidden items-center gap-3.5 rounded-full border border-white/[0.1] bg-[#0b0b0e]/92 px-4 py-1.5 text-[11px] font-medium text-zinc-300 shadow-2xl backdrop-blur-md sm:flex">
		<span class="flex items-center gap-1.5">
			<kbd class="flex h-4 w-4 items-center justify-center rounded-full bg-white text-[9px] font-bold text-black">A</kbd>
			{t('hints.select')}
		</span>
		<span class="flex items-center gap-1.5">
			<kbd class="flex h-4 w-4 items-center justify-center rounded-full bg-white/15 text-[9px] font-bold text-white">B</kbd>
			{t('hints.back')}
		</span>
		<span class="flex items-center gap-1.5">
			<kbd class="flex h-4 w-4 items-center justify-center rounded-full bg-white/15 text-[9px] font-bold text-white">X</kbd>
			{t('hints.queue')}
		</span>
		<span class="flex items-center gap-1.5">
			<kbd class="flex h-4 w-4 items-center justify-center rounded-full bg-white/15 text-[9px] font-bold text-white">Y</kbd>
			{t('hints.favorite')}
		</span>
		<span class="flex items-center gap-1.5">
			<kbd class="rounded bg-white/10 px-1.5 py-0.5 text-[9px] font-semibold text-zinc-200">LB/RB</kbd>
			{t('hints.sections')}
		</span>
	</div>
{/if}
