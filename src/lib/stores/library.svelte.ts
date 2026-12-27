import { api, type ConsoleMeta, type HomeShelf, type LibraryStats, type RomEntry } from './api';

export interface ToastMessage {
	id: number;
	text: string;
	kind: 'info' | 'success' | 'error';
}

export const libraryState = $state<{
	consoles: ConsoleMeta[];
	shelves: HomeShelf[];
	stats: LibraryStats | null;
	featured: RomEntry | null;
	selectedRom: RomEntry | null;
	loadingHome: boolean;
	isFullscreen: boolean;
	toasts: ToastMessage[];
}>({
	consoles: [],
	shelves: [],
	stats: null,
	featured: null,
	selectedRom: null,
	loadingHome: false,
	isFullscreen: false,
	toasts: []
});

let toastSeq = 1;

export function addToast(text: string, kind: ToastMessage['kind'] = 'info') {
	const id = toastSeq++;
	libraryState.toasts.push({ id, text, kind });
	setTimeout(() => {
		const idx = libraryState.toasts.findIndex((t) => t.id === id);
		if (idx >= 0) libraryState.toasts.splice(idx, 1);
	}, 4200);
}

let inFlightStats: Promise<void> | null = null;

export async function loadConsolesAndStats() {
	if (inFlightStats) return inFlightStats;
	inFlightStats = (async () => {
		try {
			const [consoles, stats] = await Promise.all([api.getConsoles(), api.getStats()]);
			libraryState.consoles = consoles;
			libraryState.stats = stats;
		} catch (err) {
			console.warn('Error cargando consolas/estadísticas:', err);
		} finally {
			inFlightStats = null;
		}
	})();
	return inFlightStats;
}

let repairRanThisSession = false;
const attemptedCoverIds = new Set<string>();
const pendingCoverQueue: string[] = [];
let activeCoverWorkers = 0;
const MAX_COVER_WORKERS = 3;

function pumpCoverQueue() {
	while (activeCoverWorkers < MAX_COVER_WORKERS && pendingCoverQueue.length > 0) {
		const romId = pendingCoverQueue.shift();
		if (!romId) break;
		activeCoverWorkers++;
		api.resolveRomCover(romId)
			.then((updated) => {
				if (updated.boxart_url || updated.boxart_local) {
					updateRomInShelves(updated);
				}
			})
			.catch(() => {
				// ignorar fallos transitorios de red
			})
			.finally(() => {
				activeCoverWorkers--;
				pumpCoverQueue();
			});
	}
}

/** Encola una reparación de portada individual (deduplicada por sesión, máx. 3 en paralelo). */
export function queueCoverRepair(romId: string) {
	if (!romId || attemptedCoverIds.has(romId)) return;
	attemptedCoverIds.add(romId);
	pendingCoverQueue.push(romId);
	pumpCoverQueue();
}

export async function loadHomeShelves(force = false) {
	if (libraryState.loadingHome) return;
	if (!force && libraryState.shelves.length > 0) return;
	libraryState.loadingHome = true;
	try {
		const shelves = await api.getHomeShelves();
		libraryState.shelves = shelves;
		if (!libraryState.featured) {
			const firstNonEmpty = shelves.find((s) => s.items.length > 0);
			if (firstNonEmpty) libraryState.featured = firstNonEmpty.items[0];
		}
		await loadConsolesAndStats();

		// Lanzar auditoría/reparación silenciosa de portadas en segundo plano una vez por sesión
		if (!repairRanThisSession) {
			repairRanThisSession = true;
			api.repairBoxarts()
				.then(async (res) => {
					if (res.updated > 0) {
						const refreshed = await api.getHomeShelves();
						libraryState.shelves = refreshed;
						addToast(`Portadas actualizadas automáticamente (${res.updated})`, 'success');
					}
				})
				.catch(() => {
					// no bloquear inicio si GitHub no responde
				});
		}
	} catch (err) {
		console.error('Error cargando estantes de inicio:', err);
		addToast('Error cargando catálogo de Archive.org', 'error');
	} finally {
		libraryState.loadingHome = false;
	}
}

export function consoleMetaById(id: string): ConsoleMeta | undefined {
	return libraryState.consoles.find((c) => c.id === id);
}

export function updateRomInShelves(updated: RomEntry) {
	if (libraryState.featured?.id === updated.id) libraryState.featured = updated;
	if (libraryState.selectedRom?.id === updated.id) libraryState.selectedRom = updated;
	for (const shelf of libraryState.shelves) {
		const idx = shelf.items.findIndex((i) => i.id === updated.id);
		if (idx >= 0) shelf.items[idx] = updated;
	}
}
