<script lang="ts">
	import Icon from './Icon.svelte';
	import type { ConsoleMeta, SearchQuery } from '$lib/stores/api';
	import { t } from '$lib/stores/i18n.svelte';

	interface Props {
		consoles: ConsoleMeta[];
		query: SearchQuery;
		loading?: boolean;
		suggestions?: string[];
		onSearch: (q: SearchQuery) => void;
		onInput?: (q: SearchQuery) => void;
	}

	let { consoles, query = $bindable(), loading = false, suggestions = [], onSearch, onInput }: Props = $props();
	let showSuggestions = $state(false);

	const regions = ['USA', 'Europe', 'Japan', 'Spain', 'World'];
	const languages = ['En', 'Es', 'Fr', 'De', 'It', 'Ja'];
	const sources = [
		{ id: 'all', label: 'Fuente: Automática (todas)' },
		{ id: 'json_feeds', label: 'Fuentes JSON / FC2 CDN' },
		{ id: 'retrostic', label: 'Retrostic (CDN Directo)' },
		{ id: 'archive_org', label: 'Archive.org' },
		{ id: 'vimm', label: "Vimm's Lair" },
		{ id: 'minerva', label: 'Minerva / Myrient API' },
		{ id: 'romsfun', label: 'RomsFun' },
		{ id: 'wowroms', label: 'WowROMs' },
		{ id: 'lolroms', label: 'LoLROMs' }
	];

	function submit(e?: Event) {
		e?.preventDefault();
		showSuggestions = false;
		onSearch({ ...query });
	}

	function pickSuggestion(text: string) {
		query.text = text;
		showSuggestions = false;
		onSearch({ ...query });
	}
</script>

<form onsubmit={submit} class="flex flex-col gap-4 rounded-3xl border border-white/10 bg-[#141628] p-5 shadow-xl">
	<div class="relative flex flex-col gap-3 sm:flex-row">
		<div class="relative flex-1">
			<Icon name="search" size={20} class="pointer-events-none absolute left-4 top-1/2 -translate-y-1/2 text-slate-400" />
			<input
				type="text"
				bind:value={query.text}
				oninput={() => onInput?.({ ...query })}
				onfocus={() => (showSuggestions = true)}
				onblur={() => setTimeout(() => (showSuggestions = false), 180)}
				placeholder={t('search.placeholder')}
				class="w-full rounded-2xl border border-white/10 bg-[#0f1022] py-3.5 pl-12 pr-4 text-base text-white placeholder-slate-500 outline-none transition focus:border-[#00d4ff] focus:ring-2 focus:ring-[#00d4ff]/25"
			/>

			{#if showSuggestions && suggestions.length > 0 && query.text.trim().length > 0}
				<div class="absolute inset-x-0 top-[calc(100%+6px)] z-30 max-h-60 overflow-y-auto rounded-2xl border border-white/10 bg-[#141428] p-1.5 shadow-2xl">
					{#each suggestions as s}
						<button
							type="button"
							onmousedown={() => pickSuggestion(s)}
							class="flex w-full items-center gap-2 rounded-xl px-3 py-2 text-left text-sm text-slate-200 transition hover:bg-[#00d4ff]/15 hover:text-[#00d4ff]"
						>
							<Icon name="search" size={14} class="text-slate-500" />
							<span class="truncate">{s}</span>
						</button>
					{/each}
				</div>
			{/if}
		</div>

		<button
			type="submit"
			data-bp-focus="true"
			disabled={loading}
			class="bp-focusable flex items-center justify-center gap-2 rounded-2xl bg-[#00d4ff] px-7 py-3.5 text-base font-extrabold text-slate-950 shadow-lg shadow-[#00d4ff]/25 transition hover:bg-[#38bdf8] disabled:opacity-60"
		>
			<Icon name="search" size={19} />
			<span>{loading ? t('search.searching') : t('search.button')}</span>
		</button>
	</div>

	<div class="grid grid-cols-2 gap-3 md:grid-cols-4 lg:grid-cols-7">
		<select
			bind:value={query.console}
			onchange={() => submit()}
			class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm font-medium text-slate-200 outline-none focus:border-[#00d4ff]"
		>
			<option value="all">{t('search.allConsoles')}</option>
			{#each consoles as c}
				<option value={c.id}>{c.name}</option>
			{/each}
		</select>

		<select
			bind:value={query.region}
			onchange={() => submit()}
			class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm font-medium text-slate-200 outline-none focus:border-[#00d4ff]"
		>
			<option value="all">{t('search.anyRegion')}</option>
			{#each regions as r}
				<option value={r}>{r}</option>
			{/each}
		</select>

		<select
			bind:value={query.language}
			onchange={() => submit()}
			class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm font-medium text-slate-200 outline-none focus:border-[#00d4ff]"
		>
			<option value="all">{t('search.anyLanguage')}</option>
			{#each languages as l}
				<option value={l}>{l}</option>
			{/each}
		</select>

		<select
			bind:value={query.sort_by}
			onchange={() => submit()}
			class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm font-medium text-slate-200 outline-none focus:border-[#00d4ff]"
		>
			<option value="title_asc">{t('search.sortAZ')}</option>
			<option value="title_desc">{t('search.sortZA')}</option>
			<option value="year_desc">{t('search.sortYear')}</option>
			<option value="local_first">{t('search.sortLocal')}</option>
		</select>

		<input
			type="number"
			bind:value={query.year}
			placeholder={t('search.yearPlaceholder')}
			min="1980"
			max="2026"
			class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm font-medium text-slate-200 placeholder-slate-500 outline-none focus:border-[#00d4ff]"
		/>

		<select
			bind:value={query.source}
			onchange={() => submit()}
			class="rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm font-medium text-slate-200 outline-none focus:border-[#00d4ff]"
		>
			{#each sources as s}
				<option value={s.id}>{s.id === 'all' ? t('search.sourceAuto') : s.label}</option>
			{/each}
		</select>

		<label class="flex cursor-pointer items-center justify-center gap-2 rounded-xl border border-white/10 bg-[#0f1022] px-3 py-2.5 text-sm font-semibold text-slate-200 hover:border-[#00d4ff]/50">
			<input type="checkbox" bind:checked={query.only_local} onchange={() => submit()} class="accent-[#00d4ff]" />
			<span>{t('search.onlyLocal')}</span>
		</label>
	</div>
</form>
