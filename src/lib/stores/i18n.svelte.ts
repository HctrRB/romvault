import { api, type EmulationPresetMeta } from './api';

export type Locale = 'es' | 'en';

export const AVAILABLE_LOCALES: { id: Locale; label: string; short: string }[] = [
	{ id: 'es', label: 'Español', short: 'ES' },
	{ id: 'en', label: 'English', short: 'EN' }
];

const STORAGE_KEY = 'romvault.locale';

function readInitialLocale(): Locale {
	if (typeof localStorage !== 'undefined') {
		const saved = localStorage.getItem(STORAGE_KEY);
		if (saved === 'en' || saved === 'es') return saved;
	}
	return 'es';
}

export const i18nState = $state<{ locale: Locale }>({
	locale: readInitialLocale()
});

function applyHtmlLang(locale: Locale) {
	if (typeof document !== 'undefined') {
		document.documentElement.lang = locale;
	}
	if (typeof localStorage !== 'undefined') {
		localStorage.setItem(STORAGE_KEY, locale);
	}
}

export function setLocale(locale: Locale) {
	i18nState.locale = locale;
	applyHtmlLang(locale);
}

export async function initLocale(): Promise<void> {
	applyHtmlLang(i18nState.locale);
	try {
		const cfg = await api.getConfig();
		const lang = cfg.general?.language?.toLowerCase().startsWith('en') ? 'en' : 'es';
		setLocale(lang);
	} catch {
		// fuera de Tauri o error inicial
	}
}

export async function switchAndPersistLocale(locale: Locale): Promise<void> {
	setLocale(locale);
	try {
		const cfg = await api.getConfig();
		if (cfg.general.language !== locale) {
			cfg.general.language = locale;
			await api.saveConfig(cfg);
		}
	} catch {
		// silencioso fuera de Tauri
	}
}

const DICT = {
	es: {
		// Navbar
		'nav.home': 'Inicio',
		'nav.explore': 'Explorar',
		'nav.mylist': 'Mi Lista',
		'nav.downloads': 'Descargas',
		'nav.settings': 'Ajustes',
		'nav.searchPlaceholder': 'Buscar juegos… (Ctrl+K)',
		'nav.queue': 'Cola',
		'nav.queueTitle': 'Abrir cola de descargas (X)',
		'nav.fullscreen': 'Pantalla completa (F11)',
		'nav.languageTitle': 'Cambiar idioma (Español / English)',

		// Gamepad hints
		'hints.select': 'Seleccionar',
		'hints.back': 'Volver',
		'hints.queue': 'Cola / Menú',
		'hints.favorite': 'Favorito',
		'hints.sections': 'Secciones',
		'hints.keyboard': 'Teclado: Flechas · Enter · Esc · M (Cola) · F (Favorito)',

		// Home
		'home.featured': 'Destacado',
		'home.wasmBadge': 'Motor WASM integrado',
		'home.glBadge': 'Motor GL integrado',
		'home.heroFallbackDesc':
			'Disponible en {region} con selección automática de la fuente más rápida. Pulsa Jugar ahora para descargar y arrancar dentro de ROMVault.',
		'home.regionsCount': '{count} regiones',
		'home.playNow': 'Jugar ahora',
		'home.playOneClick': 'Jugar en un clic',
		'home.moreInfo': 'Más información',
		'home.favTitle': 'Añadir o quitar de Mi Lista',
		'home.indexed': 'juegos indexados',
		'home.offlineReady': 'listos offline',
		'home.verifiedDat': 'verificados DAT',
		'home.inMyList': 'en Mi Lista',
		'home.heroLoadingTitle': 'El Netflix de la',
		'home.heroLoadingAccent': 'emulación libre',
		'home.heroLoadingDesc':
			"Precargando las 8 fuentes en paralelo (FC2 JSON, Retrostic CDN, Archive.org, Minerva/Myrient API, Vimm's Lair, RomsFun, WowROMs y LoLROMs)…",
		'home.connecting': 'Conectando fuentes en paralelo…',
		'home.shelf.downloading': 'Descargando ahora',
		'home.shelf.downloadingSub': 'Cola activa en tiempo real',
		'home.shelf.recents': 'Recientes y Favoritos',
		'home.shelf.recentsSub': 'Tu biblioteca local y destacados',

		// Shelf & Card
		'shelf.titles': '{count} títulos',
		'shelf.viewAll': 'Ver todo',
		'shelf.scrollLeft': 'Desplazar izquierda',
		'shelf.scrollRight': 'Desplazar derecha',
		'shelf.empty': 'No hay ROMs cargadas para esta sección todavía. Usa Buscar o pulsa "Ver todo".',
		'shelf.showMore': 'Mostrar más',
		'shelf.moreTitles': '+{count} títulos',
		'card.ready': 'Listo',
		'card.integrated': 'Integrado',
		'card.verifiedDat': 'Verificada DAT',
		'card.play': 'Jugar',
		'card.download': 'Descargar',
		'card.myList': 'Mi Lista',
		'card.addedFav': 'Añadida a Mi Lista',
		'card.removedFav': 'Quitada de Mi Lista',
		'card.downloadingToast': 'Descargando: {title}',

		// Search
		'search.title': 'Explorar y buscar ROMs',
		'search.preloading': 'Precargando catálogo… ({done}/{total})',
		'search.preloaded': 'Catálogo precargado',
		'search.subtitle':
			"Búsqueda instantánea (SQLite + RAM precargada) + 8 fuentes online en paralelo: FC2 JSON, Retrostic CDN, Archive.org, Minerva/Myrient API, Vimm's Lair, RomsFun, WowROMs y LoLROMs.",
		'search.refreshOnline': 'Buscar en fuentes online',
		'search.updatingOnline': 'Actualizando online…',
		'search.querying': 'Consultando fuentes…',
		'search.resultsFound': 'resultados encontrados',
		'search.updatingSuffix': '· Actualizando desde fuentes online…',
		'search.noResults': 'No se encontraron ROMs con esos filtros',
		'search.noResultsHint': 'Prueba quitando el filtro de región o escribiendo parte del título.',
		'search.placeholder': 'Buscar juego (ej: Chrono Trigger, Mario Kart, Metal Gear, Pokemon…)',
		'search.button': 'Buscar',
		'search.searching': 'Buscando…',
		'search.allConsoles': 'Todas las consolas',
		'search.anyRegion': 'Cualquier región',
		'search.anyLanguage': 'Cualquier idioma',
		'search.yearPlaceholder': 'Año (ej. 1995)',
		'search.sourceAuto': 'Fuente: Automática (todas)',
		'search.onlyLocal': 'Solo locales',
		'search.sortAZ': 'Orden: A → Z',
		'search.sortZA': 'Orden: Z → A',
		'search.sortYear': 'Orden: Año (recientes)',
		'search.sortLocal': 'Orden: Descargados primero',
		'search.showingRange': 'Mostrando {from}–{to} de {total} juegos únicos',
		'search.pageOf': 'Página {page} de {pages}',
		'search.prevPage': 'Anterior',
		'search.nextPage': 'Siguiente',

		// Detail
		'detail.back': 'Volver',
		'detail.verified': 'Verificada',
		'detail.autoSource': 'Fuente automática',
		'detail.mirror': 'espejo',
		'detail.mirrors': 'espejos',
		'detail.availableRegion': 'Región disponible',
		'detail.availableLanguage': 'Idioma disponible',
		'detail.localDownloaded': 'Descargada en local',
		'detail.playIntegrated': 'Jugar (Integrado)',
		'detail.play': 'Jugar',
		'detail.loadState': 'Cargar estado',
		'detail.downloadingPct': 'Descargando {pct}%',
		'detail.redownload': 'Volver a descargar',
		'detail.download': 'Descargar',
		'detail.favorite': 'Favorito',
		'detail.favorited': 'Favorita',
		'detail.verifyDat': 'Verificar DAT',
		'detail.confirmDelete': '¿Confirmar borrado?',
		'detail.cancel': 'Cancelar',
		'detail.delete': 'Eliminar',
		'detail.loadSaveState': 'Cargar save state:',
		'detail.normalBoot': 'Inicio normal',
		'detail.description': 'Descripción',
		'detail.noDescription':
			'No hay sinopsis disponible aún. Configura tus credenciales gratuitas de ScreenScraper.fr o TheGamesDB en Ajustes para enriquecer automáticamente la ficha.',
		'detail.fileInfo': 'Información del archivo',
		'detail.file': 'Archivo',
		'detail.size': 'Tamaño',
		'detail.language': 'Idioma',
		'detail.unspecified': 'No especificado',
		'detail.plays': 'Partidas',
		'detail.localPath': 'Ruta local',
		'detail.hashes': 'Verificación (Hashes)',
		'detail.pending': 'Pendiente',
		'detail.duplicateOf': 'Duplicado detectado de:',
		'detail.queuedToast': 'Añadido a la cola: {title}',
		'detail.addedFav': 'Añadida a favoritos',
		'detail.removedFav': 'Quitada de favoritos',

		// My List
		'mylist.title': 'Mi Lista',
		'mylist.subtitle': 'Continuar jugando, favoritos y ROMs listas para reproducir offline.',
		'mylist.continue': 'Continuar jugando',
		'mylist.continueSub': 'Últimas sesiones y favoritos',
		'mylist.favorites': 'Favoritos',
		'mylist.favoritesSub': 'Tus imprescindibles',
		'mylist.downloaded': 'Descargados offline',
		'mylist.downloadedSub': 'Listos en tu disco',

		// Downloads
		'downloads.title': 'Gestor de descargas',
		'downloads.subtitle':
			'Control en tiempo real con resume HTTP (Archive.org), extracción selectiva con aria2c (Minerva/Myrient) y verificación automática.',
		'downloads.clearHistory': 'Limpiar historial',
		'downloads.refresh': 'Actualizar',
		'downloads.importTorrentTitle': 'Importar archivo .torrent (Minerva / Myrient)',
		'downloads.importTorrentBtn': 'Importar torrent',
		'downloads.importing': 'Importando…',
		'downloads.empty': 'Tu cola de descargas está vacía',
		'downloads.exploreRoms': 'Explorar ROMs',
		'downloads.queueTitle': 'Cola de descargas',
		'downloads.clear': 'Limpiar',
		'downloads.closeQueue': 'Cerrar cola de descargas',
		'downloads.emptyQueue': 'No hay descargas en la cola',
		'downloads.openFull': 'Abrir gestor completo de descargas',
		'downloads.pause': 'Pausar',
		'downloads.resume': 'Reanudar',
		'downloads.retry': 'Reintentar',
		'downloads.cancel': 'Cancelar',
		'downloads.historyCleared': 'Historial limpiado ({count} entradas)',
		'downloads.queueHistoryCleared': 'Historial de descargas limpiado',
		'status.queued': 'En cola',
		'status.downloading': 'Descargando',
		'status.verifying': 'Verificando…',
		'status.paused': 'Pausada',
		'status.completed': 'Completada',
		'status.error': 'Error',
		'status.cancelled': 'Cancelada',

		// Player
		'player.exit': 'Salir',
		'player.saveState': 'Guardar estado',
		'player.saveSram': 'Guardar SRAM',
		'player.loadState': 'Cargar estado',
		'player.restartEngine': 'Reiniciar motor',
		'player.reload': 'Recargar',
		'player.preparing': 'Preparando motor integrado…',
		'player.cannotStart': 'No se pudo iniciar el juego',
		'player.backHome': 'Volver al inicio',
		'player.dlError': 'Error al descargar: {msg}',
		'player.dlPaused': 'Descarga pausada: {msg}',
		'player.dlVerifying': 'Verificando hashes y preparando motor…',
		'player.dlInstant': 'Descargando para reproducir al instante dentro de ROMVault…',
		'player.resumeDl': 'Reanudar descarga',
		'player.retryDl': 'Reintentar descarga',
		'player.biosWarning': 'Aviso BIOS:',
		'player.startError': 'Error al iniciar {engine}',
		'player.slowCore': 'El núcleo WASM está tardando en cargar.',
		'player.saveStateKey': 'Guardar estado (F5)',
		'player.loadStateKey': 'Cargar estado (F7)',
		'player.fullscreenKey': 'Pantalla completa (F11)',
		'player.stopKey': 'Detener (Esc)',
		'player.startingEngine': 'Iniciando motor integrado…',
		'player.launchGame': 'Iniciar / Reabrir juego',
		'player.controlsTitle': 'Controles integrados (Teclado, Mando automático y Táctil 3DS con ratón)',
		'player.controlsBody':
			'Stick: WASD · Cruceta: Flechas · Botones: Z/X/U/I · L/R: Q/E · Start/Select: Enter / Shift Der. · Guardar/Cargar: F5 / F7 · Pantalla completa: F11 · Salir: Esc (o Select+Start en mando).',
		'player.savingState': 'Guardando estado…',
		'player.loadingState': 'Cargando último estado…',
		'player.savingSram': 'Guardando partida SRAM…',
		'player.restartingCore': 'Reiniciando núcleo…',
		'player.retryingDl': 'Reintentando descarga…',
		'player.stateSaved': 'Estado guardado en ~/Games/States/romvault/',
		'player.stateLoaded': 'Estado restaurado',
		'player.sramSaved': 'Partida guardada en ~/Games/Saves/romvault/',
		'player.sessionEnded': 'Sesión finalizada (partida SRAM guardada)',
		'player.sessionStopped': 'Sesión detenida',

		// Settings
		'settings.title': 'Ajustes de ROMVault',
		'settings.savedIn': 'Guardado en',
		'settings.saveBtn': 'Guardar configuración',
		'settings.saving': 'Guardando…',
		'settings.loading': 'Cargando configuración…',
		'settings.langSectionTitle': 'Idioma de la interfaz y apariencia',
		'settings.langSectionDesc':
			'Elige el idioma de ROMVault y del reproductor integrado. El cambio se aplica al instante.',
		'settings.languageLabel': 'Idioma',
		'settings.fullscreenStart': 'Iniciar en pantalla completa',
		'settings.emuTitle': 'Configuración de emulación (10 consolas integradas)',
		'settings.emuDesc':
			'Elige un perfil general para todas las consolas o personaliza los ajustes de cada consola de forma individual. Se aplica automáticamente a los motores WASM y Libretro GL.',
		'settings.applyPreset': 'Aplicar y guardar perfil',
		'settings.perConsoleTitle': 'Ajustes individuales por consola',
		'settings.perConsoleDesc':
			'Sobrescribe opciones concretas solo para la consola elegida. Deja «Heredar del perfil» para seguir el perfil general.',
		'settings.resetConsole': 'Restablecer {console} al perfil general',
		'settings.resetConsoleToast': 'Ajustes de {console} restablecidos al perfil general.',
		'settings.integratedCore': 'Núcleo integrado:',
		'settings.customBadge': 'Con ajustes propios',
		'settings.inheritedBadge': 'Usando perfil general',
		'settings.inheritOption': 'Heredar del perfil general',
		'settings.optResolution': 'Resolución interna 3D',
		'settings.optRes1': '1x Nativo (original / máximo FPS)',
		'settings.optRes2': '2x HD (equilibrado)',
		'settings.optRes3': '3x Full HD (GPU potente)',
		'settings.optAspect': 'Relación de aspecto',
		'settings.optAspect43': '4:3 Original (recomendado)',
		'settings.optAspect169': '16:9 Panorámico (widescreen)',
		'settings.optLayout': 'Distribución de pantallas',
		'settings.optLayoutLarge': 'Principal grande + táctil lateral',
		'settings.optLayoutSide': 'Lado a lado (50% / 50%)',
		'settings.optLayoutDefault': 'Vertical clásica (arriba / abajo)',
		'settings.optColor': 'Corrección de color LCD',
		'settings.optColorOn': 'Activada (colores fieles de portátil)',
		'settings.optColorOff': 'Desactivada (colores vivos sin filtrar)',
		'settings.optAudio': 'Calidad de audio',
		'settings.optAudioHigh': 'Alta fidelidad (Sinc / Gaussian / DSP)',
		'settings.optAudioFast': 'Rápida (mínima carga de CPU)',
		'settings.optLang': 'Idioma de la consola',
		'settings.optLangEs': 'Español',
		'settings.optLangEn': 'Inglés',
		'settings.optLangAuto': 'Automático',
		'settings.advancedSummary': 'Opciones avanzadas del núcleo ({count} personalizadas)',
		'settings.advancedDesc':
			'Permite sobrescribir cualquier clave exacta de Libretro para {console} (por ejemplo reicast_anisotropic_filtering = 16 o citra_texture_filter = xBRZ).',
		'settings.remove': 'Quitar',
		'settings.add': 'Añadir',
		'settings.effectiveSummary': 'Ver opciones reales que recibirá el núcleo ({count} claves verificadas)',
		'settings.sourcesTitle': 'Estado de fuentes de ROMs',
		'settings.recheckSources': 'Recomprobar fuentes',
		'settings.checking': 'Comprobando…',
		'settings.checkingBg': 'Comprobando conectividad de las fuentes en segundo plano…',
		'settings.jsonTitle': 'Fuentes JSON personalizadas (compatible con Hydra y ROMVault)',
		'settings.jsonDesc':
			'Solo admite URLs HTTPS y bloquea automáticamente ejecutables inseguros (.exe, .apk, .bat, .sh, etc.).',
		'settings.test': 'Probar',
		'settings.testing': 'Probando…',
		'settings.addJson': 'Añadir JSON',
		'settings.feedNamePlaceholder': 'Nombre del feed',
		'settings.examples': 'Ejemplos:',
		'settings.pathsTitle': 'Rutas y verificación No-Intro / Redump',
		'settings.scanLocal': 'Escanear biblioteca local',
		'settings.scanning': 'Escaneando…',
		'settings.syncDats': 'Sincronizar DATs',
		'settings.syncingDats': 'Descargando DATs…',
		'settings.romsDir': 'Carpeta de ROMs',
		'settings.mediaDir': 'Caché de portadas',
		'settings.aria2Path': 'Ruta de aria2c',
		'settings.maxConcurrent': 'Descargas simultáneas (1–6)',
		'settings.maxRetries': 'Reintentos por descarga (1–5)',
		'settings.verifyAfter': 'Verificar al descargar',
		'settings.autoRename': 'Renombrar según DAT',
		'settings.autoOrganize': 'Organizar por consola/región',
		'settings.metadataTitle': 'Metadatos y portadas',
		'settings.repairCovers': 'Reparar portadas faltantes',
		'settings.repairingCovers': 'Reparando portadas…',
		'settings.syncOpenVgdb': 'Descargar / Sincronizar OpenVGDB (9 MB)',
		'settings.syncingOpenVgdb': 'Descargando OpenVGDB…',
		'settings.useOpenVgdb': 'Usar OpenVGDB SQLite offline (sin cuenta)',
		'settings.useLibretroThumbs': 'Usar Libretro Thumbnails automáticamente (sin cuenta)',
		'settings.enginesTitle': 'Motores integrados (10 consolas sin apps externas) y Playlists .lpl',
		'settings.enginesDesc':
			'SNES, N64, GBA, GB, GBC, DS y PS1 funcionan con Libretro WASM; Dreamcast (Flycast), PS2 (Play! HLE / LRPS2) y 3DS (Azahar / Citra) funcionan con el motor Libretro GL nativo integrado en ROMVault.',
		'settings.ejsUrl': 'URL de datos de EmulatorJS (data/)',
		'settings.offlineEnginesTitle': 'Motores integrados para las 10 consolas (WASM + Libretro GL)',
		'settings.offlineEnginesDesc':
			'Guarda todos los núcleos oficiales en local para arrancar al instante y sin conexión (SNES, N64, GBA, GB, GBC, DS, PS1, Dreamcast, PS2 y 3DS).',
		'settings.precacheBtn': 'Pre-descargar los 10 motores offline',
		'settings.precaching': 'Descargando motores…',
		'settings.lplTitle': 'RetroArch Playlists (.lpl JSON)',
		'settings.lplDesc': 'Sincroniza tus ROMs locales con RetroArch nativo y Flatpak.',
		'settings.exportLpl': 'Exportar playlists .lpl a RetroArch',
		'settings.exporting': 'Exportando…',
		'settings.importLpl': 'Importar playlist .lpl',
		'settings.importing': 'Importando…',
		'settings.storageTitle': 'Gestión de almacenamiento y mantenimiento',
		'settings.storageDesc':
			'Controla el espacio ocupado, elimina archivos temporales (.part, .aria2, .tmp_rv), limpia rutas huérfanas y optimiza SQLite.',
		'settings.cleanStorage': 'Limpiar temporales y optimizar BD',
		'settings.cleaning': 'Limpiando…',
		'settings.romsLibrary': 'Biblioteca de ROMs',
		'settings.orphanPaths': '{count} rutas huérfanas detectadas',
		'settings.dlTemps': 'Temporales de descarga',
		'settings.tempFiles': '{count} archivos temporales',
		'settings.offlineMotors': 'Motores integrados offline',
		'settings.coversCache': 'Caché de portadas',
		'settings.systemBios': 'BIOS del sistema',
		'settings.sqliteDb': 'Base de datos SQLite',
		'settings.calculatingDisk': 'Calculando uso de disco…',
		'settings.biosTitle': 'BIOS del sistema (Open-Source + HLE)',
		'settings.biosDesc':
			'Carpeta local: ~/Games/BIOS/ · Solo se descargan BIOS open-source legales (MIT/BSD). Nunca se sobrescriben tus dumps retail.',
		'settings.biosBtn': 'Descargar / Verificar BIOS Open-Source',
		'settings.biosDownloading': 'Descargando BIOS…',
		'settings.biosReady': 'Lista (BIOS)',
		'settings.biosReadyHle': 'Lista (HLE / sin BIOS)',
		'settings.biosMissing': 'Requiere dump propio',
		'settings.emudeckTitle': 'Perfil óptimo estilo EmuDeck y emuladores',
		'settings.emudeckDesc':
			'Configura Vulkan, upscaling 3x, PGXP (PS1), widescreen patches (PS2), auto-save/auto-load, rewind y hotkeys Select+Start/R1/L1/R2/L2.',
		'settings.dlCores': 'Descargar cores RetroArch',
		'settings.dlsCores': 'Descargando cores…',
		'settings.applyEmuDeck': 'Aplicar perfil EmuDeck',
		'settings.applying': 'Aplicando…',
		'settings.detectingEmus': 'Detectando emuladores instalados…',
		'settings.notInstalled': 'no instalado',
		'settings.install': 'Instalar',
		'settings.installing': 'Instalando…',
		'settings.nav.general': 'General',
		'settings.nav.emulation': 'Emulación',
		'settings.nav.bios': 'BIOS',
		'settings.nav.library': 'Biblioteca',
		'settings.nav.sources': 'Fuentes',
		'settings.nav.storage': 'Almacenamiento',
		'settings.advancedEjsSummary': 'Opción avanzada: URL personalizada de datos EmulatorJS',
		'settings.libraryTitle': 'Biblioteca, rutas, verificación y portadas',
		'settings.libraryDesc':
			'Configura tus carpetas locales, descargas simultáneas, verificación No-Intro/Redump y obtención automática de carátulas.',
		'settings.credentialsSummary': 'Credenciales opcionales de metadatos (ScreenScraper / IGDB / TheGamesDB / RetroAPI)',
		'settings.lplSummary': 'Opcional: importar o exportar playlists de RetroArch (.lpl)',
		'settings.sourcesDesc':
			'Activa o desactiva las fuentes de búsqueda en paralelo y añade feeds JSON compatibles (solo HTTPS, ejecutables bloqueados).',
		'settings.feedAddedToast': 'Feed añadido. Pulsa "Guardar configuración" para persistirlo.',
		'settings.lplImportedToast': 'Playlist importada: {count} ROMs locales añadidas',
		'settings.datsSyncedToast': 'DATs sincronizados: {ok}/{total} consolas',
		'settings.scanDoneToast': 'Escaneo listo: {imported} importadas, {verified} verificadas, {duplicates} duplicados'
	},
	en: {
		// Navbar
		'nav.home': 'Home',
		'nav.explore': 'Explore',
		'nav.mylist': 'My List',
		'nav.downloads': 'Downloads',
		'nav.settings': 'Settings',
		'nav.searchPlaceholder': 'Search games… (Ctrl+K)',
		'nav.queue': 'Queue',
		'nav.queueTitle': 'Open download queue (X)',
		'nav.fullscreen': 'Fullscreen (F11)',
		'nav.languageTitle': 'Switch language (Español / English)',

		// Gamepad hints
		'hints.select': 'Select',
		'hints.back': 'Back',
		'hints.queue': 'Queue / Menu',
		'hints.favorite': 'Favorite',
		'hints.sections': 'Sections',
		'hints.keyboard': 'Keyboard: Arrows · Enter · Esc · M (Queue) · F (Favorite)',

		// Home
		'home.featured': 'Featured',
		'home.wasmBadge': 'Built-in WASM Engine',
		'home.glBadge': 'Built-in GL Engine',
		'home.heroFallbackDesc':
			'Available in {region} with automatic fastest-source selection. Click Play now to download and launch inside ROMVault.',
		'home.regionsCount': '{count} regions',
		'home.playNow': 'Play now',
		'home.playOneClick': 'One-click play',
		'home.moreInfo': 'More info',
		'home.favTitle': 'Add or remove from My List',
		'home.indexed': 'indexed games',
		'home.offlineReady': 'ready offline',
		'home.verifiedDat': 'DAT verified',
		'home.inMyList': 'in My List',
		'home.heroLoadingTitle': 'The Netflix of',
		'home.heroLoadingAccent': 'open emulation',
		'home.heroLoadingDesc':
			"Preloading all 8 sources in parallel (FC2 JSON, Retrostic CDN, Archive.org, Minerva/Myrient API, Vimm's Lair, RomsFun, WowROMs & LoLROMs)…",
		'home.connecting': 'Connecting sources in parallel…',
		'home.shelf.downloading': 'Downloading now',
		'home.shelf.downloadingSub': 'Live active queue',
		'home.shelf.recents': 'Recent & Favorites',
		'home.shelf.recentsSub': 'Your local library and highlights',

		// Shelf & Card
		'shelf.titles': '{count} titles',
		'shelf.viewAll': 'View all',
		'shelf.scrollLeft': 'Scroll left',
		'shelf.scrollRight': 'Scroll right',
		'shelf.empty': 'No ROMs loaded for this section yet. Use Search or click "View all".',
		'shelf.showMore': 'Show more',
		'shelf.moreTitles': '+{count} titles',
		'card.ready': 'Ready',
		'card.integrated': 'Built-in',
		'card.verifiedDat': 'DAT Verified',
		'card.play': 'Play',
		'card.download': 'Download',
		'card.myList': 'My List',
		'card.addedFav': 'Added to My List',
		'card.removedFav': 'Removed from My List',
		'card.downloadingToast': 'Downloading: {title}',

		// Search
		'search.title': 'Explore & Search ROMs',
		'search.preloading': 'Preloading catalog… ({done}/{total})',
		'search.preloaded': 'Catalog preloaded',
		'search.subtitle':
			"Instant search (SQLite + preloaded RAM) + 8 online sources in parallel: FC2 JSON, Retrostic CDN, Archive.org, Minerva/Myrient API, Vimm's Lair, RomsFun, WowROMs & LoLROMs.",
		'search.refreshOnline': 'Search online sources',
		'search.updatingOnline': 'Updating online…',
		'search.querying': 'Querying sources…',
		'search.resultsFound': 'results found',
		'search.updatingSuffix': '· Updating from online sources…',
		'search.noResults': 'No ROMs found with those filters',
		'search.noResultsHint': 'Try removing the region filter or typing part of the title.',
		'search.placeholder': 'Search game (e.g. Chrono Trigger, Mario Kart, Metal Gear, Pokemon…)',
		'search.button': 'Search',
		'search.searching': 'Searching…',
		'search.allConsoles': 'All consoles',
		'search.anyRegion': 'Any region',
		'search.anyLanguage': 'Any language',
		'search.yearPlaceholder': 'Year (e.g. 1995)',
		'search.sourceAuto': 'Source: Automatic (all)',
		'search.onlyLocal': 'Local only',
		'search.sortAZ': 'Sort: A → Z',
		'search.sortZA': 'Sort: Z → A',
		'search.sortYear': 'Sort: Year (newest)',
		'search.sortLocal': 'Sort: Downloaded first',
		'search.showingRange': 'Showing {from}–{to} of {total} unique games',
		'search.pageOf': 'Page {page} of {pages}',
		'search.prevPage': 'Previous',
		'search.nextPage': 'Next',

		// Detail
		'detail.back': 'Back',
		'detail.verified': 'Verified',
		'detail.autoSource': 'Automatic source',
		'detail.mirror': 'mirror',
		'detail.mirrors': 'mirrors',
		'detail.availableRegion': 'Available region',
		'detail.availableLanguage': 'Available language',
		'detail.localDownloaded': 'Downloaded locally',
		'detail.playIntegrated': 'Play (Built-in)',
		'detail.play': 'Play',
		'detail.loadState': 'Load state',
		'detail.downloadingPct': 'Downloading {pct}%',
		'detail.redownload': 'Download again',
		'detail.download': 'Download',
		'detail.favorite': 'Favorite',
		'detail.favorited': 'Favorited',
		'detail.verifyDat': 'Verify DAT',
		'detail.confirmDelete': 'Confirm delete?',
		'detail.cancel': 'Cancel',
		'detail.delete': 'Delete',
		'detail.loadSaveState': 'Load save state:',
		'detail.normalBoot': 'Normal boot',
		'detail.description': 'Description',
		'detail.noDescription':
			'No synopsis available yet. Configure your free ScreenScraper.fr or TheGamesDB credentials in Settings to automatically enrich game info.',
		'detail.fileInfo': 'File information',
		'detail.file': 'File',
		'detail.size': 'Size',
		'detail.language': 'Language',
		'detail.unspecified': 'Unspecified',
		'detail.plays': 'Plays',
		'detail.localPath': 'Local path',
		'detail.hashes': 'Verification (Hashes)',
		'detail.pending': 'Pending',
		'detail.duplicateOf': 'Duplicate detected of:',
		'detail.queuedToast': 'Added to queue: {title}',
		'detail.addedFav': 'Added to favorites',
		'detail.removedFav': 'Removed from favorites',

		// My List
		'mylist.title': 'My List',
		'mylist.subtitle': 'Continue playing, favorites, and offline-ready ROMs.',
		'mylist.continue': 'Continue playing',
		'mylist.continueSub': 'Recent sessions and favorites',
		'mylist.favorites': 'Favorites',
		'mylist.favoritesSub': 'Your top picks',
		'mylist.downloaded': 'Downloaded offline',
		'mylist.downloadedSub': 'Ready on your drive',

		// Downloads
		'downloads.title': 'Download Manager',
		'downloads.subtitle':
			'Real-time control with HTTP resume (Archive.org), selective aria2c extraction (Minerva/Myrient), and automatic verification.',
		'downloads.clearHistory': 'Clear history',
		'downloads.refresh': 'Refresh',
		'downloads.importTorrentTitle': 'Import .torrent file (Minerva / Myrient)',
		'downloads.importTorrentBtn': 'Import torrent',
		'downloads.importing': 'Importing…',
		'downloads.empty': 'Your download queue is empty',
		'downloads.exploreRoms': 'Explore ROMs',
		'downloads.queueTitle': 'Download queue',
		'downloads.clear': 'Clear',
		'downloads.closeQueue': 'Close download queue',
		'downloads.emptyQueue': 'No downloads in queue',
		'downloads.openFull': 'Open full download manager',
		'downloads.pause': 'Pause',
		'downloads.resume': 'Resume',
		'downloads.retry': 'Retry',
		'downloads.cancel': 'Cancel',
		'downloads.historyCleared': 'History cleared ({count} entries)',
		'downloads.queueHistoryCleared': 'Download history cleared',
		'status.queued': 'Queued',
		'status.downloading': 'Downloading',
		'status.verifying': 'Verifying…',
		'status.paused': 'Paused',
		'status.completed': 'Completed',
		'status.error': 'Error',
		'status.cancelled': 'Cancelled',

		// Player
		'player.exit': 'Exit',
		'player.saveState': 'Save state',
		'player.saveSram': 'Save SRAM',
		'player.loadState': 'Load state',
		'player.restartEngine': 'Restart engine',
		'player.reload': 'Reload',
		'player.preparing': 'Preparing built-in engine…',
		'player.cannotStart': 'Could not start the game',
		'player.backHome': 'Back to Home',
		'player.dlError': 'Download error: {msg}',
		'player.dlPaused': 'Download paused: {msg}',
		'player.dlVerifying': 'Verifying hashes and preparing engine…',
		'player.dlInstant': 'Downloading for instant playback inside ROMVault…',
		'player.resumeDl': 'Resume download',
		'player.retryDl': 'Retry download',
		'player.biosWarning': 'BIOS Notice:',
		'player.startError': 'Failed to start {engine}',
		'player.slowCore': 'The WASM core is taking longer than expected to load.',
		'player.saveStateKey': 'Save state (F5)',
		'player.loadStateKey': 'Load state (F7)',
		'player.fullscreenKey': 'Fullscreen (F11)',
		'player.stopKey': 'Stop (Esc)',
		'player.startingEngine': 'Starting built-in engine…',
		'player.launchGame': 'Start / Reopen game',
		'player.controlsTitle': 'Built-in Controls (Keyboard, Auto Gamepad & 3DS Mouse Touch)',
		'player.controlsBody':
			'Stick: WASD · D-Pad: Arrows · Buttons: Z/X/U/I · L/R: Q/E · Start/Select: Enter / Right Shift · Save/Load: F5 / F7 · Fullscreen: F11 · Exit: Esc (or Select+Start on gamepad).',
		'player.savingState': 'Saving state…',
		'player.loadingState': 'Loading last state…',
		'player.savingSram': 'Saving SRAM…',
		'player.restartingCore': 'Restarting core…',
		'player.retryingDl': 'Retrying download…',
		'player.stateSaved': 'State saved in ~/Games/States/romvault/',
		'player.stateLoaded': 'State restored',
		'player.sramSaved': 'Save file stored in ~/Games/Saves/romvault/',
		'player.sessionEnded': 'Session ended (SRAM saved)',
		'player.sessionStopped': 'Session stopped',

		// Settings
		'settings.title': 'ROMVault Settings',
		'settings.savedIn': 'Saved to',
		'settings.saveBtn': 'Save settings',
		'settings.saving': 'Saving…',
		'settings.loading': 'Loading settings…',
		'settings.langSectionTitle': 'Interface language & appearance',
		'settings.langSectionDesc':
			'Choose the display language for ROMVault and the built-in player. Changes apply immediately.',
		'settings.languageLabel': 'Language',
		'settings.fullscreenStart': 'Start in fullscreen',
		'settings.emuTitle': 'Emulation settings (10 built-in consoles)',
		'settings.emuDesc':
			'Pick a global preset for all consoles or fine-tune individual consoles below. Applied automatically to both WASM and native Libretro GL engines.',
		'settings.applyPreset': 'Apply & save preset',
		'settings.perConsoleTitle': 'Per-console individual overrides',
		'settings.perConsoleDesc':
			'Override specific options only for the selected console. Keep "Inherit from preset" to follow the global profile.',
		'settings.resetConsole': 'Reset {console} to global preset',
		'settings.resetConsoleToast': '{console} overrides reset to global preset.',
		'settings.integratedCore': 'Built-in core:',
		'settings.customBadge': 'Custom overrides',
		'settings.inheritedBadge': 'Using global preset',
		'settings.inheritOption': 'Inherit from global preset',
		'settings.optResolution': '3D Internal resolution',
		'settings.optRes1': '1x Native (original / max FPS)',
		'settings.optRes2': '2x HD (balanced)',
		'settings.optRes3': '3x Full HD (powerful GPU)',
		'settings.optAspect': 'Aspect ratio',
		'settings.optAspect43': '4:3 Original (recommended)',
		'settings.optAspect169': '16:9 Widescreen',
		'settings.optLayout': 'Screen layout',
		'settings.optLayoutLarge': 'Large main + side touch screen',
		'settings.optLayoutSide': 'Side by side (50% / 50%)',
		'settings.optLayoutDefault': 'Classic vertical (top / bottom)',
		'settings.optColor': 'LCD color correction',
		'settings.optColorOn': 'Enabled (authentic handheld colors)',
		'settings.optColorOff': 'Disabled (vivid raw colors)',
		'settings.optAudio': 'Audio quality',
		'settings.optAudioHigh': 'High fidelity (Sinc / Gaussian / DSP)',
		'settings.optAudioFast': 'Fast (minimal CPU load)',
		'settings.optLang': 'Console language',
		'settings.optLangEs': 'Spanish',
		'settings.optLangEn': 'English',
		'settings.optLangAuto': 'Automatic',
		'settings.advancedSummary': 'Advanced core options ({count} custom)',
		'settings.advancedDesc':
			'Override any exact Libretro key for {console} (e.g. reicast_anisotropic_filtering = 16 or citra_texture_filter = xBRZ).',
		'settings.remove': 'Remove',
		'settings.add': 'Add',
		'settings.effectiveSummary': 'View exact core options applied ({count} verified keys)',
		'settings.sourcesTitle': 'ROM Sources status',
		'settings.recheckSources': 'Recheck sources',
		'settings.checking': 'Checking…',
		'settings.checkingBg': 'Checking source connectivity in the background…',
		'settings.jsonTitle': 'Custom JSON Feeds (Hydra & ROMVault compatible)',
		'settings.jsonDesc':
			'HTTPS URLs only; automatically blocks unsafe executables (.exe, .apk, .bat, .sh, etc.).',
		'settings.test': 'Test',
		'settings.testing': 'Testing…',
		'settings.addJson': 'Add JSON',
		'settings.feedNamePlaceholder': 'Feed name',
		'settings.examples': 'Examples:',
		'settings.pathsTitle': 'Paths & No-Intro / Redump verification',
		'settings.scanLocal': 'Scan local library',
		'settings.scanning': 'Scanning…',
		'settings.syncDats': 'Sync DATs',
		'settings.syncingDats': 'Downloading DATs…',
		'settings.romsDir': 'ROMs folder',
		'settings.mediaDir': 'Cover art cache',
		'settings.aria2Path': 'aria2c path',
		'settings.maxConcurrent': 'Concurrent downloads (1–6)',
		'settings.maxRetries': 'Download retries (1–5)',
		'settings.verifyAfter': 'Verify after download',
		'settings.autoRename': 'Rename using DAT',
		'settings.autoOrganize': 'Organize by console/region',
		'settings.metadataTitle': 'Metadata & Cover Art',
		'settings.repairCovers': 'Repair missing covers',
		'settings.repairingCovers': 'Repairing covers…',
		'settings.syncOpenVgdb': 'Download / Sync OpenVGDB (9 MB)',
		'settings.syncingOpenVgdb': 'Downloading OpenVGDB…',
		'settings.useOpenVgdb': 'Use offline OpenVGDB SQLite (no account needed)',
		'settings.useLibretroThumbs': 'Use Libretro Thumbnails automatically (no account needed)',
		'settings.enginesTitle': 'Built-in Engines (10 consoles, no external apps) & .lpl Playlists',
		'settings.enginesDesc':
			'SNES, N64, GBA, GB, GBC, DS and PS1 run on Libretro WASM; Dreamcast (Flycast), PS2 (Play! HLE / LRPS2) and 3DS (Azahar / Citra) run on ROMVault built-in native Libretro GL.',
		'settings.ejsUrl': 'EmulatorJS data URL (data/)',
		'settings.offlineEnginesTitle': 'Built-in engines for all 10 consoles (WASM + Libretro GL)',
		'settings.offlineEnginesDesc':
			'Cache every official core locally for instant offline launch (SNES, N64, GBA, GB, GBC, DS, PS1, Dreamcast, PS2 & 3DS).',
		'settings.precacheBtn': 'Pre-download all 10 offline engines',
		'settings.precaching': 'Downloading engines…',
		'settings.lplTitle': 'RetroArch Playlists (.lpl JSON)',
		'settings.lplDesc': 'Sync your local ROMs with native or Flatpak RetroArch.',
		'settings.exportLpl': 'Export .lpl playlists to RetroArch',
		'settings.exporting': 'Exporting…',
		'settings.importLpl': 'Import .lpl playlist',
		'settings.importing': 'Importing…',
		'settings.storageTitle': 'Storage management & maintenance',
		'settings.storageDesc':
			'Monitor disk usage, remove temporary files (.part, .aria2, .tmp_rv), clean orphan paths, and optimize SQLite.',
		'settings.cleanStorage': 'Clean temp files & optimize DB',
		'settings.cleaning': 'Cleaning…',
		'settings.romsLibrary': 'ROMs Library',
		'settings.orphanPaths': '{count} orphan paths detected',
		'settings.dlTemps': 'Download temp files',
		'settings.tempFiles': '{count} temp files',
		'settings.offlineMotors': 'Offline built-in engines',
		'settings.coversCache': 'Cover art cache',
		'settings.systemBios': 'System BIOS',
		'settings.sqliteDb': 'SQLite database',
		'settings.calculatingDisk': 'Calculating disk usage…',
		'settings.biosTitle': 'System BIOS (Open-Source + HLE)',
		'settings.biosDesc':
			'Local folder: ~/Games/BIOS/ · Only legal open-source BIOS files (MIT/BSD) are downloaded. Your retail dumps are never overwritten.',
		'settings.biosBtn': 'Download / Verify Open-Source BIOS',
		'settings.biosDownloading': 'Downloading BIOS…',
		'settings.biosReady': 'Ready (BIOS)',
		'settings.biosReadyHle': 'Ready (HLE / no BIOS)',
		'settings.biosMissing': 'Requires user dump',
		'settings.emudeckTitle': 'EmuDeck-style profile & external emulators',
		'settings.emudeckDesc':
			'Configures Vulkan, 3x upscaling, PGXP (PS1), widescreen patches (PS2), auto-save/auto-load, rewind, and Select+Start/R1/L1/R2/L2 hotkeys.',
		'settings.dlCores': 'Download RetroArch cores',
		'settings.dlsCores': 'Downloading cores…',
		'settings.applyEmuDeck': 'Apply EmuDeck profile',
		'settings.applying': 'Applying…',
		'settings.detectingEmus': 'Detecting installed emulators…',
		'settings.notInstalled': 'not installed',
		'settings.install': 'Install',
		'settings.installing': 'Installing…',
		'settings.nav.general': 'General',
		'settings.nav.emulation': 'Emulation',
		'settings.nav.bios': 'BIOS',
		'settings.nav.library': 'Library',
		'settings.nav.sources': 'Sources',
		'settings.nav.storage': 'Storage',
		'settings.advancedEjsSummary': 'Advanced option: custom EmulatorJS data URL',
		'settings.libraryTitle': 'Library, paths, verification & cover art',
		'settings.libraryDesc':
			'Configure local folders, concurrent downloads, No-Intro/Redump verification, and automatic cover art.',
		'settings.credentialsSummary': 'Optional metadata credentials (ScreenScraper / IGDB / TheGamesDB / RetroAPI)',
		'settings.lplSummary': 'Optional: import or export RetroArch playlists (.lpl)',
		'settings.sourcesDesc':
			'Toggle parallel ROM search sources and manage custom JSON feeds (HTTPS only, unsafe executables blocked).',
		'settings.feedAddedToast': 'Feed added. Click "Save settings" to persist it.',
		'settings.lplImportedToast': 'Playlist imported: {count} local ROMs added',
		'settings.datsSyncedToast': 'DATs synced: {ok}/{total} consoles',
		'settings.scanDoneToast': 'Scan complete: {imported} imported, {verified} verified, {duplicates} duplicates'
	}
} as const;

export type TranslationKey = keyof (typeof DICT)['es'];

export function t(key: TranslationKey, vars?: Record<string, string | number>): string {
	const table = DICT[i18nState.locale] ?? DICT.es;
	let str: string = table[key] ?? DICT.es[key] ?? key;
	if (vars) {
		for (const [k, v] of Object.entries(vars)) {
			str = str.replaceAll(`{${k}}`, String(v));
		}
	}
	return str;
}

const PRESET_EN: Record<
	string,
	{ name: string; badge: string; description: string; highlights: string[] }
> = {
	optimal_hd: {
		name: 'Optimal HD 2x',
		badge: 'Recommended',
		description:
			'Best balance of crispness, accuracy, and smooth framerate (Batocera + RetroDECK + Libretro reference). 2x HD 3D upscaling, faithful filters, and quality audio.',
		highlights: [
			'Dreamcast 1280×960 VGA (480p progressive) + 8x anisotropic',
			'3DS 2x HD (800×480) large main screen + disk shader cache',
			'PS2 2x HD (720p) + MTVU + Instant VU1 + antiblur',
			'N64 authentic 3-point filter · GBA/GBC LCD color · Sinc/Gaussian audio'
		]
	},
	steam_deck: {
		name: 'Steam Deck (800p)',
		badge: 'Handheld · 16:10',
		description:
			'Tailored for the 1280×800 (16:10) screen, AMD RDNA 2 APU, and battery life of Steam Deck: locked 60 FPS, disk shader cache, and trackpad/touchscreen support for DS & 3DS.',
		highlights: [
			'3DS 2x (800×480) pixel-matched to 800p + large main screen + trackpad',
			'PS2 2x HD + MTVU + Instant VU1 + 16:9 widescreen + 4x anisotropic',
			'Dreamcast 1280×960 VGA + 4x anisotropic + per-triangle (smooth 60 FPS)',
			'N64 3-point · DS 2x hybrid · GBA/GBC LCD color · 15W TDP efficient'
		]
	},
	original: {
		name: 'Original Hardware (1x)',
		badge: 'Authentic',
		description:
			'Closest look to real console hardware: native 1x resolution without upscaling, original dithering, accurate LCD colorimetry, and no widescreen hacks.',
		highlights: [
			'Native 1x resolution across all consoles (4:3 / original aspect)',
			'Original dithering and hi-res blending on PS1 and SNES',
			'Accurate LCD color correction on GBA, GB, and GBC',
			'High-precision audio (sinc / gaussian) with zero frameskip'
		]
	},
	performance: {
		name: 'Max Performance',
		badge: 'Lightweight · 60 FPS',
		description:
			'Prioritizes steady 60 FPS on laptops, mini-PCs, or modest integrated GPUs by lowering 3D resolution and heavy filters while keeping crisp visuals.',
		highlights: [
			'1x 3D resolution (Dreamcast 640×480, 3DS 1x, PS2 1x, N64 640×480)',
			'Threaded rendering, JIT enabled, and disk shader cache',
			'MTVU + Instant VU1 + basic blending on PS2',
			'Lightweight audio & texture filters for lowest latency'
		]
	},
	ultra: {
		name: 'Ultra HD 3x',
		badge: 'High-End GPU',
		description:
			'Maximum sharpness for systems with a dedicated or high-end GPU: 3x 3D upscaling, 16x anisotropic filtering, and enhanced visual precision.',
		highlights: [
			'Dreamcast 1920×1440 (3x) VGA + 16x anisotropic + per-pixel OIT',
			'3DS 3x (1200×720) + accurate shaders cached on disk',
			'PS2 3x (1080p) + 16x anisotropic + antiblur',
			'N64 960×720 3-point · DS 768×576 (3x) · PS1 2x HD RGB32'
		]
	}
};

export function localizedPreset(preset: EmulationPresetMeta): EmulationPresetMeta {
	if (i18nState.locale === 'en') {
		const en = PRESET_EN[preset.id];
		if (en) {
			return { ...preset, ...en };
		}
	}
	return preset;
}

export function translateDownloadStatus(status: string): string {
	const key = `status.${status}` as TranslationKey;
	if (key in DICT.es) return t(key);
	return status;
}
