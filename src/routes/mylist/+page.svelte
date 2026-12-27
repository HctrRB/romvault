<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import ShelfRow from '$lib/components/ShelfRow.svelte';
	import { api, type MyListData, type RomEntry } from '$lib/stores/api';
	import { t } from '$lib/stores/i18n.svelte';
	import { addToast, libraryState } from '$lib/stores/library.svelte';

	let data = $state<MyListData | null>(null);
	let loading = $state(true);

	onMount(async () => {
		try {
			data = await api.getMyList();
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			loading = false;
		}
	});

	function openRom(rom: RomEntry) {
		libraryState.selectedRom = rom;
		goto(`/detail/${encodeURIComponent(rom.id)}`);
	}
</script>

<div class="flex flex-col gap-10 pb-16 pt-24">
	<div class="px-6 lg:px-10">
		<h1 class="text-4xl font-black tracking-tight text-white">{t('mylist.title')}</h1>
		<p class="mt-1 text-sm text-slate-400">{t('mylist.subtitle')}</p>
	</div>

	{#if loading}
		<ShelfRow title={t('mylist.continue')} items={[]} loading={true} />
	{:else if data}
		<ShelfRow title={t('mylist.continue')} subtitle={t('mylist.continueSub')} accentColor="#00d4ff" items={data.continue_playing} onSelectRom={openRom} />
		<ShelfRow title={t('mylist.favorites')} subtitle={t('mylist.favoritesSub')} accentColor="#f43f5e" items={data.favorites} onSelectRom={openRom} />
		<ShelfRow title={t('mylist.downloaded')} subtitle={t('mylist.downloadedSub')} accentColor="#4ade80" items={data.downloaded} onSelectRom={openRom} />
	{/if}
</div>
