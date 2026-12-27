<script lang="ts">
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import DetailView from '$lib/components/DetailView.svelte';
	import { api, type RomEntry } from '$lib/stores/api';
	import { libraryState } from '$lib/stores/library.svelte';

	let rom = $state<RomEntry | null>(null);
	let error = $state<string | null>(null);

	onMount(async () => {
		const id = decodeURIComponent(page.params.id ?? '');
		if (libraryState.selectedRom?.id === id) {
			rom = libraryState.selectedRom;
		}
		try {
			rom = await api.getRomDetail(id);
			libraryState.selectedRom = rom;
		} catch (e) {
			if (!rom) error = String(e);
		}
	});
</script>

{#if error}
	<div class="mx-auto max-w-xl px-6 py-24 text-center">
		<h1 class="text-2xl font-black text-white">No se pudo cargar la ROM</h1>
		<p class="mt-2 text-sm text-rose-300">{error}</p>
		<a
			href="/"
			class="mt-6 inline-block rounded-xl bg-[#00d4ff] px-6 py-3 text-sm font-bold text-slate-950"
		>
			Volver al inicio
		</a>
	</div>
{:else if rom}
	<DetailView bind:rom />
{:else}
	<div class="flex min-h-[60vh] items-center justify-center">
		<div class="h-10 w-10 animate-spin rounded-full border-4 border-[#00d4ff]/20 border-t-[#00d4ff]"></div>
	</div>
{/if}
