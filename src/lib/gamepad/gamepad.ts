import { goto } from '$app/navigation';
import { page } from '$app/state';
import { gamepadState } from '$lib/stores/gamepad.svelte';
import { toggleDrawer, downloadsState } from '$lib/stores/downloads.svelte';

const NAV_ROUTES = ['/', '/search', '/downloads', '/settings'];
const FOCUS_SELECTOR = '[data-bp-focus="true"]';
const STICK_DEADZONE = 0.55;
const REPEAT_DELAY_MS = 320;
const REPEAT_INTERVAL_MS = 135;

let rafId: number | null = null;
let lastDir = '';
let dirHoldSince = 0;
let lastMoveAt = 0;
let prevButtons: boolean[] = [];

function getFocusables(): HTMLElement[] {
	return Array.from(document.querySelectorAll<HTMLElement>(FOCUS_SELECTOR)).filter((el) => {
		const rect = el.getBoundingClientRect();
		return rect.width > 0 && rect.height > 0 && !el.hasAttribute('disabled');
	});
}

function setFocus(el: HTMLElement | null) {
	document.querySelectorAll('.bp-focused').forEach((n) => n.classList.remove('bp-focused'));
	if (!el) return;
	el.classList.add('bp-focused');
	el.focus({ preventScroll: true });
	el.scrollIntoView({ behavior: 'smooth', block: 'nearest', inline: 'center' });
}

function moveSpatial(dir: 'left' | 'right' | 'up' | 'down') {
	const items = getFocusables();
	if (items.length === 0) return;

	const current = document.querySelector<HTMLElement>('.bp-focused') || (document.activeElement as HTMLElement | null);
	if (!current || !items.includes(current)) {
		setFocus(items[0]);
		return;
	}

	const curRect = current.getBoundingClientRect();
	const cx = curRect.left + curRect.width / 2;
	const cy = curRect.top + curRect.height / 2;

	let best: HTMLElement | null = null;
	let bestScore = Infinity;

	for (const el of items) {
		if (el === current) continue;
		const r = el.getBoundingClientRect();
		const ex = r.left + r.width / 2;
		const ey = r.top + r.height / 2;
		const dx = ex - cx;
		const dy = ey - cy;

		const valid =
			(dir === 'right' && dx > 12) ||
			(dir === 'left' && dx < -12) ||
			(dir === 'down' && dy > 16) ||
			(dir === 'up' && dy < -16);
		if (!valid) continue;

		const primary = dir === 'left' || dir === 'right' ? Math.abs(dx) : Math.abs(dy);
		const secondary = dir === 'left' || dir === 'right' ? Math.abs(dy) : Math.abs(dx);
		// Favorece fuertemente el movimiento dentro de la misma fila/columna
		const score = primary + secondary * 2.6;
		if (score < bestScore) {
			bestScore = score;
			best = el;
		}
	}

	if (best) setFocus(best);
}

function triggerPrimaryAction() {
	const current = document.querySelector<HTMLElement>('.bp-focused') || (document.activeElement as HTMLElement | null);
	if (current && current.dataset.bpFocus === 'true') {
		current.click();
	}
}

function triggerBack() {
	if (downloadsState.drawerOpen) {
		toggleDrawer(false);
		return;
	}
	if (window.location.pathname !== '/') {
		window.history.length > 1 ? window.history.back() : goto('/');
	}
}

function triggerFavoriteOnFocused() {
	const current = document.querySelector<HTMLElement>('.bp-focused');
	const romId = current?.dataset.romId;
	if (romId) {
		window.dispatchEvent(new CustomEvent('romvault:toggle-favorite', { detail: { romId } }));
	}
}

function cycleRoute(delta: number) {
	const curPath = page.url.pathname;
	const idx = NAV_ROUTES.findIndex((r) => (r === '/' ? curPath === '/' : curPath.startsWith(r)));
	const nextIdx = (Math.max(0, idx) + delta + NAV_ROUTES.length) % NAV_ROUTES.length;
	goto(NAV_ROUTES[nextIdx]);
}

function handleDirection(dir: '' | 'left' | 'right' | 'up' | 'down', now: number) {
	if (!dir) {
		lastDir = '';
		return;
	}
	if (dir !== lastDir) {
		lastDir = dir;
		dirHoldSince = now;
		lastMoveAt = now;
		gamepadState.lastButton = dir.toUpperCase();
		moveSpatial(dir);
	} else if (now - dirHoldSince >= REPEAT_DELAY_MS && now - lastMoveAt >= REPEAT_INTERVAL_MS) {
		lastMoveAt = now;
		moveSpatial(dir);
	}
}

function isPlayingRoute(): boolean {
	return typeof window !== 'undefined' && window.location.pathname.startsWith('/play/');
}

function pollGamepad(now: number) {
	const pads = navigator.getGamepads ? navigator.getGamepads() : [];
	const pad = Array.from(pads).find((p) => p && p.connected) || null;

	if (pad) {
		if (!gamepadState.connected || gamepadState.name !== pad.id) {
			gamepadState.connected = true;
			gamepadState.name = pad.id;
		}

		// Mientras se juega en /play/[id], el emulador tiene control exclusivo del mando
		if (isPlayingRoute()) {
			prevButtons = pad.buttons.map((b) => b.pressed);
			rafId = requestAnimationFrame(pollGamepad);
			return;
		}

		const btnPressed = (idx: number) => !!pad.buttons[idx]?.pressed;
		const justPressed = (idx: number) => btnPressed(idx) && !prevButtons[idx];

		// D-pad (botones 12..15) + stick izquierdo
		const lx = pad.axes[0] ?? 0;
		const ly = pad.axes[1] ?? 0;
		let dir: '' | 'left' | 'right' | 'up' | 'down' = '';
		if (btnPressed(12) || ly < -STICK_DEADZONE) dir = 'up';
		else if (btnPressed(13) || ly > STICK_DEADZONE) dir = 'down';
		else if (btnPressed(14) || lx < -STICK_DEADZONE) dir = 'left';
		else if (btnPressed(15) || lx > STICK_DEADZONE) dir = 'right';
		handleDirection(dir, now);

		// A = Seleccionar, B = Volver, X = Menú/Descargas, Y = Favorito
		if (justPressed(0)) {
			gamepadState.lastButton = 'A';
			triggerPrimaryAction();
		}
		if (justPressed(1)) {
			gamepadState.lastButton = 'B';
			triggerBack();
		}
		if (justPressed(2)) {
			gamepadState.lastButton = 'X';
			toggleDrawer();
		}
		if (justPressed(3)) {
			gamepadState.lastButton = 'Y';
			triggerFavoriteOnFocused();
		}
		if (justPressed(4)) {
			gamepadState.lastButton = 'LB';
			cycleRoute(-1);
		}
		if (justPressed(5)) {
			gamepadState.lastButton = 'RB';
			cycleRoute(1);
		}

		prevButtons = pad.buttons.map((b) => b.pressed);
	} else {
		if (gamepadState.connected) {
			gamepadState.connected = false;
			gamepadState.name = '';
			prevButtons = [];
		}
		// Detener el bucle RAF cuando no hay mando conectado (0% CPU en reposo)
		rafId = null;
		return;
	}

	rafId = requestAnimationFrame(pollGamepad);
}

function ensurePollingStarted() {
	if (rafId === null) {
		rafId = requestAnimationFrame(pollGamepad);
	}
}

function handleKeydown(e: KeyboardEvent) {
	// Mientras se juega en /play/[id], no interceptar teclas de juego ni atajos de navegación
	if (isPlayingRoute()) return;

	const tag = (e.target as HTMLElement | null)?.tagName?.toLowerCase();
	const typing = tag === 'input' || tag === 'textarea' || tag === 'select';

	if (e.key === 'Escape') {
		triggerBack();
		return;
	}
	if (typing) return;

	if (e.key === 'ArrowRight') {
		e.preventDefault();
		moveSpatial('right');
	} else if (e.key === 'ArrowLeft') {
		e.preventDefault();
		moveSpatial('left');
	} else if (e.key === 'ArrowDown') {
		e.preventDefault();
		moveSpatial('down');
	} else if (e.key === 'ArrowUp') {
		e.preventDefault();
		moveSpatial('up');
	} else if (e.key === 'Enter' || e.key === ' ') {
		const cur = document.querySelector('.bp-focused');
		if (cur) {
			e.preventDefault();
			triggerPrimaryAction();
		}
	} else if (e.key.toLowerCase() === 'm' || e.key.toLowerCase() === 'x') {
		toggleDrawer();
	} else if (e.key.toLowerCase() === 'f' || e.key.toLowerCase() === 'y') {
		triggerFavoriteOnFocused();
	} else if (e.key === 'q') {
		cycleRoute(-1);
	} else if (e.key === 'e') {
		cycleRoute(1);
	}
}

export function startGamepadEngine(): () => void {
	const onConnect = (ev: GamepadEvent) => {
		gamepadState.connected = true;
		gamepadState.name = ev.gamepad.id;
		ensurePollingStarted();
	};
	const onDisconnect = () => {
		const pads = navigator.getGamepads ? navigator.getGamepads() : [];
		const stillConnected = Array.from(pads).some((p) => p && p.connected);
		if (!stillConnected) {
			gamepadState.connected = false;
			gamepadState.name = '';
			prevButtons = [];
			if (rafId !== null) {
				cancelAnimationFrame(rafId);
				rafId = null;
			}
		}
	};

	window.addEventListener('gamepadconnected', onConnect);
	window.addEventListener('gamepaddisconnected', onDisconnect);
	window.addEventListener('keydown', handleKeydown);

	// Iniciar sondeo solo si ya existe un mando conectado
	const existingPads = navigator.getGamepads ? navigator.getGamepads() : [];
	if (Array.from(existingPads).some((p) => p && p.connected)) {
		ensurePollingStarted();
	}

	return () => {
		window.removeEventListener('gamepadconnected', onConnect);
		window.removeEventListener('gamepaddisconnected', onDisconnect);
		window.removeEventListener('keydown', handleKeydown);
		if (rafId !== null) {
			cancelAnimationFrame(rafId);
			rafId = null;
		}
	};
}
