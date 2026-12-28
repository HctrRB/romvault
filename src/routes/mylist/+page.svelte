<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import ShelfRow from '$lib/components/ShelfRow.svelte';
	import Icon from '$lib/components/Icon.svelte';
	import ImportModal from '$lib/components/ImportModal.svelte';
	import { api, type MyListData, type RomEntry } from '$lib/stores/api';
	import { t } from '$lib/stores/i18n.svelte';
	import { addToast, libraryState } from '$lib/stores/library.svelte';

	let data = $state<MyListData | null>(null);
	let loading = $state(true);
	let importOpen = $state(false);

	async function reloadList() {
		try {
			data = await api.getMyList();
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			loading = false;
		}
	}

	onMount(() => {
		void reloadList();
	});

	function openRom(rom: RomEntry) {
		libraryState.selectedRom = rom;
		goto(`/detail/${encodeURIComponent(rom.id)}`);
	}
</script>

<div class="flex flex-col gap-10 pb-16 pt-24">
	<div class="mx-auto flex w-full max-w-[1800px] flex-wrap items-center justify-between gap-4 px-6 lg:px-10">
		<div>
			<h1 class="text-3xl font-bold tracking-tight text-white">{t('mylist.title')}</h1>
			{#if t('mylist.subtitle')}
				<p class="mt-1 text-sm text-zinc-400">{t('mylist.subtitle')}</p>
			{/if}
		</div>
		<button
			type="button"
			data-bp-focus="true"
			onclick={() => (importOpen = true)}
			class="bp-focusable flex items-center gap-2 rounded-md bg-white px-5 py-2.5 text-xs font-bold text-black transition hover:bg-zinc-200"
		>
			<Icon name="folder" size={16} />
			<span>{t('mylist.importBtn')}</span>
		</button>
	</div>

	{#if loading}
		<ShelfRow title={t('mylist.continue')} items={[]} loading={true} />
	{:else if data}
		<ShelfRow title={t('mylist.continue')} subtitle={t('mylist.continueSub')} items={data.continue_playing} onSelectRom={openRom} />
		<ShelfRow title={t('mylist.favorites')} subtitle={t('mylist.favoritesSub')} items={data.favorites} onSelectRom={openRom} />
		<ShelfRow title={t('mylist.downloaded')} subtitle={t('mylist.downloadedSub')} items={data.downloaded} onSelectRom={openRom} />
	{/if}
</div>

<ImportModal
	bind:openModal={importOpen}
	onClose={() => {}}
	onImported={() => void reloadList()}
/>
