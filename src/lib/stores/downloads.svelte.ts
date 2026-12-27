import { api, type DownloadTask } from './api';
import { addToast, loadConsolesAndStats, updateRomInShelves } from './library.svelte';

export const downloadsState = $state<{
	items: DownloadTask[];
	drawerOpen: boolean;
	initialized: boolean;
}>({
	items: [],
	drawerOpen: false,
	initialized: false
});

function upsertTask(task: DownloadTask) {
	const idx = downloadsState.items.findIndex((d) => d.id === task.id);
	if (idx >= 0) {
		downloadsState.items[idx] = task;
	} else {
		downloadsState.items.unshift(task);
	}
}

export function activeDownloadCount(): number {
	return downloadsState.items.filter((d) =>
		['queued', 'downloading', 'verifying', 'paused'].includes(d.status)
	).length;
}

export function findDownloadForRom(romId: string): DownloadTask | undefined {
	return downloadsState.items.find(
		(d) => d.rom_id === romId && ['queued', 'downloading', 'verifying', 'paused'].includes(d.status)
	);
}

export async function refreshDownloads() {
	try {
		downloadsState.items = await api.getDownloads();
	} catch (err) {
		console.warn('No se pudieron cargar descargas:', err);
	}
}

let initPromise: Promise<void> | null = null;

export async function initDownloadListeners() {
	if (downloadsState.initialized) return;
	if (initPromise) return initPromise;
	initPromise = (async () => {
		await refreshDownloads();
		try {
			await api.onDownloadEvent('download-progress', upsertTask);
			await api.onDownloadEvent('download-completed', async (task) => {
				upsertTask(task);
				addToast(`Descarga completada: ${task.title}`, 'success');
				try {
					const updated = await api.getRomDetail(task.rom_id);
					updateRomInShelves(updated);
				} catch {
					// ignorar si no se encuentra
				}
				await loadConsolesAndStats();
			});
			await api.onDownloadEvent('download-error', (task) => {
				upsertTask(task);
				addToast(`Error en descarga: ${task.title}`, 'error');
			});
			downloadsState.initialized = true;
		} catch (err) {
			initPromise = null;
			console.warn('Eventos de descarga no disponibles fuera de Tauri:', err);
		}
	})();
	return initPromise;
}

export function toggleDrawer(force?: boolean) {
	downloadsState.drawerOpen = force ?? !downloadsState.drawerOpen;
}
