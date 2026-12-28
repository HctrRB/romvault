<script lang="ts">
	import { open } from '@tauri-apps/plugin-dialog';
	import Icon from './Icon.svelte';
	import { api, type ImportLocalResult } from '$lib/stores/api';
	import { t } from '$lib/stores/i18n.svelte';
	import { addToast, libraryState, loadConsolesAndStats, loadHomeShelves } from '$lib/stores/library.svelte';

	interface Props {
		openModal: boolean;
		initialPaths?: string[];
		onClose: () => void;
		onImported?: (res: ImportLocalResult) => void;
	}

	let { openModal = $bindable(), initialPaths = [], onClose, onImported }: Props = $props();

	let selectedPaths = $state<string[]>([]);
	let consoleOverride = $state<string>('auto');
	let copyToLibrary = $state<boolean>(true);
	let busy = $state<boolean>(false);
	let result = $state<ImportLocalResult | null>(null);

	$effect(() => {
		if (openModal) {
			result = null;
			if (initialPaths.length > 0) {
				selectedPaths = [...initialPaths];
			}
		}
	});

	async function pickFiles() {
		try {
			const picked = await open({
				multiple: true,
				directory: false,
				filters: [
					{
						name: 'ROMs',
						extensions: [
							'sfc', 'smc', 'z64', 'n64', 'v64', 'gba', 'gb', 'gbc', 'nds',
							'3ds', 'cci', 'cia', 'chd', 'cue', 'bin', 'gdi', 'cdi', 'iso',
							'pbp', 'm3u', 'zip', '7z'
						]
					}
				]
			});
			if (!picked) return;
			const list = Array.isArray(picked) ? picked : [picked];
			selectedPaths = Array.from(new Set([...selectedPaths, ...list]));
		} catch (e) {
			addToast(String(e), 'error');
		}
	}

	async function pickFolder() {
		try {
			const picked = await open({
				multiple: true,
				directory: true
			});
			if (!picked) return;
			const list = Array.isArray(picked) ? picked : [picked];
			selectedPaths = Array.from(new Set([...selectedPaths, ...list]));
		} catch (e) {
			addToast(String(e), 'error');
		}
	}

	function removePath(p: string) {
		selectedPaths = selectedPaths.filter((x) => x !== p);
	}

	async function runImport() {
		if (selectedPaths.length === 0 || busy) return;
		busy = true;
		result = null;
		try {
			const res = await api.importLocalRoms(
				selectedPaths,
				consoleOverride === 'auto' ? null : consoleOverride,
				copyToLibrary
			);
			result = res;
			await Promise.all([loadConsolesAndStats(), loadHomeShelves(true)]);
			onImported?.(res);
			addToast(
				t('import.summary', {
					imported: res.imported,
					skipped: res.skipped_existing,
					failed: res.failed
				}),
				res.imported > 0 ? 'success' : 'info'
			);
			if (res.imported > 0) {
				selectedPaths = [];
			}
		} catch (e) {
			addToast(String(e), 'error');
		} finally {
			busy = false;
		}
	}

	function close() {
		if (busy) return;
		openModal = false;
		onClose();
	}
</script>

{#if openModal}
	<div class="fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4 backdrop-blur-sm">
		<div class="w-full max-w-xl rounded-xl border border-white/[0.12] bg-[#111114] p-6 shadow-2xl">
			<div class="mb-5 flex items-center justify-between gap-3">
				<div class="flex items-center gap-2.5">
					<div class="flex h-9 w-9 items-center justify-center rounded-lg border border-white/[0.1] bg-[#18181c] text-zinc-200">
						<Icon name="folder" size={18} />
					</div>
					<h2 class="text-lg font-bold text-white">{t('import.title')}</h2>
				</div>
				<button
					type="button"
					disabled={busy}
					onclick={close}
					class="flex h-8 w-8 items-center justify-center rounded-md border border-white/[0.1] bg-[#18181c] text-zinc-400 hover:text-white disabled:opacity-40"
					aria-label={t('import.close')}
				>
					<Icon name="x" size={16} />
				</button>
			</div>

			<div class="grid grid-cols-2 gap-3">
				<button
					type="button"
					disabled={busy}
					onclick={pickFiles}
					class="flex items-center justify-center gap-2 rounded-lg border border-white/[0.1] bg-[#18181c] px-4 py-3 text-xs font-semibold text-white transition hover:border-white/25 hover:bg-white/[0.1] disabled:opacity-50"
				>
					<Icon name="download" size={15} />
					<span>{t('import.pickFiles')}</span>
				</button>
				<button
					type="button"
					disabled={busy}
					onclick={pickFolder}
					class="flex items-center justify-center gap-2 rounded-lg border border-white/[0.1] bg-[#18181c] px-4 py-3 text-xs font-semibold text-white transition hover:border-white/25 hover:bg-white/[0.1] disabled:opacity-50"
				>
					<Icon name="folder" size={15} />
					<span>{t('import.pickFolder')}</span>
				</button>
			</div>

			{#if selectedPaths.length > 0}
				<div class="mt-4 max-h-36 space-y-1.5 overflow-y-auto rounded-lg border border-white/[0.08] bg-[#0b0b0e] p-3">
					<div class="mb-1 text-[11px] font-semibold uppercase tracking-wider text-zinc-500">
						{t('import.selectedCount', { count: selectedPaths.length })}
					</div>
					{#each selectedPaths as p}
						<div class="flex items-center justify-between gap-2 rounded-md bg-white/[0.04] px-2.5 py-1.5 text-xs text-zinc-200">
							<span class="truncate font-mono" title={p}>{p.split('/').pop() || p}</span>
							<button
								type="button"
								disabled={busy}
								onclick={() => removePath(p)}
								class="shrink-0 text-zinc-500 hover:text-rose-400"
							>
								<Icon name="x" size={13} />
							</button>
						</div>
					{/each}
				</div>
			{:else}
				<p class="mt-3 text-center text-xs text-zinc-500">{t('import.dropHint')}</p>
			{/if}

			<div class="mt-5 grid gap-4 sm:grid-cols-2">
				<label class="flex flex-col gap-1.5 text-xs font-medium text-zinc-400">
					<span>{t('import.consoleLabel')}</span>
					<select
						bind:value={consoleOverride}
						disabled={busy}
						class="rounded-md border border-white/[0.1] bg-[#0b0b0e] px-3 py-2 text-xs text-white outline-none focus:border-white/35"
					>
						<option value="auto">{t('import.consoleAuto')}</option>
						{#each libraryState.consoles as c}
							<option value={c.id}>{c.name}</option>
						{/each}
					</select>
				</label>

				<div class="flex flex-col gap-1.5 text-xs font-medium text-zinc-400">
					<span>{t('import.modeLabel')}</span>
					<div class="grid grid-cols-2 gap-1 rounded-md border border-white/[0.1] bg-[#0b0b0e] p-1">
						<button
							type="button"
							disabled={busy}
							onclick={() => (copyToLibrary = true)}
							class="rounded px-2 py-1.5 text-xs font-semibold transition {copyToLibrary
								? 'bg-white text-black'
								: 'text-zinc-400 hover:text-white'}"
						>
							{t('import.modeCopy')}
						</button>
						<button
							type="button"
							disabled={busy}
							onclick={() => (copyToLibrary = false)}
							class="rounded px-2 py-1.5 text-xs font-semibold transition {!copyToLibrary
								? 'bg-white text-black'
								: 'text-zinc-400 hover:text-white'}"
						>
							{t('import.modeInPlace')}
						</button>
					</div>
				</div>
			</div>

			{#if result}
				<div class="mt-4 rounded-lg border border-white/[0.08] bg-[#0b0b0e] p-3.5">
					<p class="text-xs font-semibold text-emerald-400">
						{t('import.summary', {
							imported: result.imported,
							skipped: result.skipped_existing,
							failed: result.failed
						})}
					</p>
					{#if result.errors.length > 0}
						<ul class="mt-2 max-h-24 space-y-1 overflow-y-auto text-xs text-rose-400">
							{#each result.errors.slice(0, 6) as err}
								<li>• {err}</li>
							{/each}
						</ul>
					{/if}
				</div>
			{/if}

			<div class="mt-6 flex items-center justify-end gap-2">
				<button
					type="button"
					disabled={busy}
					onclick={close}
					class="rounded-md border border-white/[0.1] bg-[#18181c] px-4 py-2 text-xs font-semibold text-zinc-300 hover:text-white disabled:opacity-40"
				>
					{t('import.close')}
				</button>
				<button
					type="button"
					disabled={busy || selectedPaths.length === 0}
					onclick={runImport}
					class="flex items-center gap-2 rounded-md bg-white px-5 py-2 text-xs font-bold text-black transition hover:bg-zinc-200 disabled:opacity-40"
				>
					{#if busy}
						<span class="h-3.5 w-3.5 animate-spin rounded-full border-2 border-black/25 border-t-black"></span>
						<span>{t('import.importing')}</span>
					{:else}
						<span>{t('import.startBtn')}</span>
					{/if}
				</button>
			</div>
		</div>
	</div>
{/if}
