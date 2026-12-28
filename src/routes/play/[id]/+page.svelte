<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { getCurrentWindow } from '@tauri-apps/api/window';
	import Icon from '$lib/components/Icon.svelte';
	import {
		api,
		formatBytes,
		formatEta,
		formatSpeed,
		resolveMediaSrc,
		type DiscOption,
		type DisplayMode,
		type PlayerInfo,
		type RomEntry,
		type VideoFilter
	} from '$lib/stores/api';
	import { downloadsState, refreshDownloads } from '$lib/stores/downloads.svelte';
	import { t } from '$lib/stores/i18n.svelte';
	import { addToast, libraryState } from '$lib/stores/library.svelte';

	let rom = $state<RomEntry | null>(null);
	let info = $state<PlayerInfo | null>(null);
	let loading = $state(true);
	let error = $state<string | null>(null);
	let hudVisible = $state(true);
	let hudTimer: ReturnType<typeof setTimeout> | null = null;
	let iframeEl: HTMLIFrameElement | undefined = $state();
	let nativeViewportEl: HTMLDivElement | undefined = $state();
	let nativeCanvasEl: HTMLCanvasElement | undefined = $state();
	let autoDownloadStarted = $state(false);
	let currentRomId = $state('');
	let iframeSlow = $state(false);
	let iframeTimer: ReturnType<typeof setTimeout> | null = null;
	let playerStatusText = $state<string | null>(null);
	let playerError = $state<string | null>(null);
	let gameStarted = $state(false);
	let iframeKey = $state(0);
	let nativeRunning = $state(false);
	let nativeStarting = $state(false);
	let nativeAutoStarted = $state(false);
	let nativeHasVideo = $state(false);
	let nativeAspect = $state(4 / 3);
	let nativeFrameW = $state(640);
	let nativeFrameH = $state(480);
	let viewportW = $state(typeof window !== 'undefined' ? window.innerWidth : 1280);
	let viewportH = $state(typeof window !== 'undefined' ? window.innerHeight : 720);
	let nativeStatusMsg = $state<string>('');
	let romDiscs = $state<DiscOption[]>([]);
	let nativeDiskIndex = $state(0);
	let nativeDiskTotal = $state(0);

	let downloadedDiscs = $derived(romDiscs.filter((d) => !d.is_bonus && d.is_downloaded));
	let currentWasmDiscIndex = $derived(
		Math.max(0, downloadedDiscs.findIndex((d) => d.rom_id === currentRomId))
	);
	let hasMultiDiscHud = $derived(
		(info?.engine_type === 'native' && nativeDiskTotal > 1) ||
			(info?.engine_type === 'wasm' && downloadedDiscs.length > 1)
	);

	// Ajustes estandarizados en vivo (unificados para WASM y Nativo GL)
	let displayMode = $state<DisplayMode>('fit');
	let videoFilter = $state<VideoFilter>('smooth');
	let volume = $state<number>(85);
	let muted = $state<boolean>(false);

	let canvasBox = $derived.by(() => {
		const vw = Math.max(1, viewportW);
		const vh = Math.max(1, viewportH);
		if (displayMode === 'fill') {
			return { width: vw, height: vh };
		}
		const aspect = Math.max(0.5, Math.min(4.0, nativeAspect || 4 / 3));
		if (displayMode === 'integer' && nativeFrameW > 0 && nativeFrameH > 0) {
			const scale = Math.floor(Math.min(vw / nativeFrameW, vh / nativeFrameH));
			if (scale >= 1) {
				return {
					width: Math.round(nativeFrameW * scale),
					height: Math.round(nativeFrameH * scale)
				};
			}
		}
		// Modo 'fit': llena el 100% de la altura o anchura sin quedar nunca pequeño/centrado
		if (vw / vh > aspect) {
			return { width: Math.round(vh * aspect), height: vh };
		}
		return { width: vw, height: Math.round(vw / aspect) };
	});

	let displayModeLabel = $derived(
		displayMode === 'fill'
			? t('player.modeFill')
			: displayMode === 'integer'
				? t('player.modeInteger')
				: t('player.modeFit')
	);
	let videoFilterLabel = $derived(
		videoFilter === 'sharp'
			? t('player.filterSharp')
			: videoFilter === 'crt'
				? t('player.filterCrt')
				: t('player.filterSmooth')
	);

	let streamAbort: AbortController | null = null;
	let inputRafId: number | null = null;
	let pressedKeys = new Set<string>();
	let ptrX = 0;
	let ptrY = 0;
	let ptrDown = false;
	let lastInputLine = '';
	let inputInFlight = false;
	let pendingInputLine: string | null = null;

	const NATIVE_GAME_CODES = new Set([
		'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight',
		'KeyW', 'KeyA', 'KeyS', 'KeyD',
		'KeyZ', 'KeyX', 'KeyJ', 'KeyK', 'KeyU', 'KeyI',
		'KeyQ', 'KeyE', 'Digit1', 'Digit3',
		'Enter', 'ShiftRight', 'Backspace'
	]);

	let dlTask = $derived(
		rom ? downloadsState.items.find((d) => d.rom_id === rom!.id) : undefined
	);
	let coverSrc = $derived(rom ? resolveMediaSrc(rom.boxart_local, rom.boxart_url) : null);

	async function syncDownloadedState(id: string) {
		const p = await api.getPlayerInfo(id).catch(() => null);
		if (p?.is_downloaded) {
			info = p;
			rom = await api.getRomDetail(id).catch(() => rom);
		}
	}

	// Reaccionar al instante cuando el evento push de Tauri marque la descarga como completada
	$effect(() => {
		if (currentRomId && info && !info.is_downloaded && dlTask?.status === 'completed') {
			void syncDownloadedState(currentRomId);
		}
	});

	// Si el iframe del motor WASM tarda en cargar, ofrecer aviso de recarga
	$effect(() => {
		if (info?.is_downloaded && info?.supported_in_app && info.engine_type === 'wasm') {
			iframeSlow = false;
			if (iframeTimer) clearTimeout(iframeTimer);
			iframeTimer = setTimeout(() => {
				iframeSlow = true;
			}, 12000);
		}
		return () => {
			if (iframeTimer) {
				clearTimeout(iframeTimer);
				iframeTimer = null;
			}
		};
	});

	// Auto-iniciar el motor Libretro GL embebido cuando la ROM de Dreamcast/PS2/3DS/PS1(.7z) esté lista
	$effect(() => {
		if (
			info?.is_downloaded &&
			info?.supported_in_app &&
			info.engine_type === 'native' &&
			!nativeAutoStarted &&
			!nativeRunning &&
			!nativeStarting
		) {
			nativeAutoStarted = true;
			void startEmbeddedNative();
		}
	});

	// Iniciar WebGL2 stream reader en cuanto el canvas y la URL estén listos
	$effect(() => {
		if (
			info?.is_downloaded &&
			info?.engine_type === 'native' &&
			info.player_url &&
			nativeCanvasEl &&
			(nativeRunning || nativeStarting)
		) {
			startNativeVideoStream(info.player_url, nativeCanvasEl);
			return () => {
				stopNativeVideoStream();
			};
		}
	});

	// Observar el tamaño real del contenedor del reproductor para escalar a pantalla completa sin recortes
	$effect(() => {
		const el = nativeViewportEl;
		if (!el) return;
		const sync = () => {
			const r = el.getBoundingClientRect();
			if (r.width > 0 && r.height > 0) {
				viewportW = Math.round(r.width);
				viewportH = Math.round(r.height);
			}
		};
		sync();
		const ro = new ResizeObserver(sync);
		ro.observe(el);
		return () => ro.disconnect();
	});

	function syncDisplayConfigToEngine() {
		const effVol = muted ? 0 : volume;
		if (info?.engine_type === 'wasm') {
			iframeEl?.contentWindow?.postMessage(
				{
					type: 'romvault:display-config',
					displayMode,
					videoFilter,
					volume: effVol
				},
				'*'
			);
		} else if (info?.engine_type === 'native' && nativeRunning && info.player_url) {
			fetch(`${info.player_url}/native/input`, {
				method: 'POST',
				body: `VOLUME ${effVol}`,
				keepalive: false
			}).catch(() => {});
		}
	}

	function cycleDisplayMode() {
		displayMode = displayMode === 'fit' ? 'fill' : displayMode === 'fill' ? 'integer' : 'fit';
		syncDisplayConfigToEngine();
	}

	function cycleVideoFilter() {
		videoFilter = videoFilter === 'smooth' ? 'sharp' : videoFilter === 'sharp' ? 'crt' : 'smooth';
		syncDisplayConfigToEngine();
	}

	function toggleMute() {
		muted = !muted;
		syncDisplayConfigToEngine();
	}

	function stopNativeVideoStream() {
		if (streamAbort) {
			streamAbort.abort();
			streamAbort = null;
		}
	}

	function setupWebGlRenderer(canvas: HTMLCanvasElement) {
		const gl =
			(canvas.getContext('webgl2', { alpha: false, antialias: false, preserveDrawingBuffer: false }) as
				| WebGL2RenderingContext
				| WebGLRenderingContext
				| null) ??
			canvas.getContext('webgl', { alpha: false, antialias: false, preserveDrawingBuffer: false });
		if (!gl) return null;

		const vsSrc = `
			attribute vec2 a_pos;
			varying vec2 v_uv;
			void main() {
				v_uv = a_pos * 0.5 + 0.5;
				gl_Position = vec4(a_pos, 0.0, 1.0);
			}
		`;
		const fsSrc = `
			precision mediump float;
			uniform sampler2D u_tex;
			uniform float u_flipY;
			uniform float u_crt;
			uniform vec2 u_res;
			varying vec2 v_uv;
			void main() {
				vec2 uv = vec2(v_uv.x, u_flipY > 0.5 ? v_uv.y : (1.0 - v_uv.y));
				vec3 col = texture2D(u_tex, uv).rgb;
				if (u_crt > 0.5) {
					float scan = sin(v_uv.y * u_res.y * 3.14159265);
					col *= 1.0 - 0.14 * (0.5 - 0.5 * scan);
					vec2 d = v_uv - 0.5;
					col *= clamp(1.05 - dot(d, d) * 0.65, 0.72, 1.0);
				}
				gl_FragColor = vec4(col, 1.0);
			}
		`;

		const compile = (type: number, src: string) => {
			const s = gl.createShader(type);
			if (!s) return null;
			gl.shaderSource(s, src);
			gl.compileShader(s);
			if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) {
				gl.deleteShader(s);
				return null;
			}
			return s;
		};

		const vs = compile(gl.VERTEX_SHADER, vsSrc);
		const fs = compile(gl.FRAGMENT_SHADER, fsSrc);
		if (!vs || !fs) return null;
		const prog = gl.createProgram();
		if (!prog) return null;
		gl.attachShader(prog, vs);
		gl.attachShader(prog, fs);
		gl.linkProgram(prog);
		if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) return null;
		gl.useProgram(prog);

		const buf = gl.createBuffer();
		gl.bindBuffer(gl.ARRAY_BUFFER, buf);
		gl.bufferData(
			gl.ARRAY_BUFFER,
			new Float32Array([-1, -1, 1, -1, -1, 1, -1, 1, 1, -1, 1, 1]),
			gl.STATIC_DRAW
		);
		const posLoc = gl.getAttribLocation(prog, 'a_pos');
		gl.enableVertexAttribArray(posLoc);
		gl.vertexAttribPointer(posLoc, 2, gl.FLOAT, false, 0, 0);

		const tex = gl.createTexture();
		gl.bindTexture(gl.TEXTURE_2D, tex);
		gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
		gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
		gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
		gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
		gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);

		const flipLoc = gl.getUniformLocation(prog, 'u_flipY');
		const crtLoc = gl.getUniformLocation(prog, 'u_crt');
		const resLoc = gl.getUniformLocation(prog, 'u_res');
		let texW = 0;
		let texH = 0;
		let texIs565 = false;
		let lastSharp = false;

		return {
			draw(w: number, h: number, flipY: boolean, isRgb565: boolean, filter: VideoFilter, pixels: Uint8Array) {
				if (canvas.width !== w || canvas.height !== h) {
					canvas.width = w;
					canvas.height = h;
					gl.viewport(0, 0, w, h);
				}
				gl.bindTexture(gl.TEXTURE_2D, tex);
				const wantSharp = filter === 'sharp';
				if (wantSharp !== lastSharp) {
					const mode = wantSharp ? gl.NEAREST : gl.LINEAR;
					gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, mode);
					gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, mode);
					lastSharp = wantSharp;
				}
				const realloc = texW !== w || texH !== h || texIs565 !== isRgb565;
				if (isRgb565) {
					const view16 =
						pixels.byteOffset % 2 === 0
							? new Uint16Array(pixels.buffer, pixels.byteOffset, w * h)
							: new Uint16Array(pixels.slice().buffer);
					if (realloc) {
						gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGB, w, h, 0, gl.RGB, gl.UNSIGNED_SHORT_5_6_5, view16);
						texW = w;
						texH = h;
						texIs565 = true;
					} else {
						gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, w, h, gl.RGB, gl.UNSIGNED_SHORT_5_6_5, view16);
					}
				} else {
					if (realloc) {
						gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
						texW = w;
						texH = h;
						texIs565 = false;
					} else {
						gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, w, h, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
					}
				}
				gl.uniform1f(flipLoc, flipY ? 1.0 : 0.0);
				gl.uniform1f(crtLoc, filter === 'crt' ? 1.0 : 0.0);
				gl.uniform2f(resLoc, w, h);
				gl.drawArrays(gl.TRIANGLES, 0, 6);
			}
		};
	}

	function startNativeVideoStream(baseUrl: string, canvas: HTMLCanvasElement) {
		stopNativeVideoStream();
		const ctrl = new AbortController();
		streamAbort = ctrl;
		const renderer = setupWebGlRenderer(canvas);
		const ctx2d = renderer ? null : canvas.getContext('2d');

		// Presentación desacoplada a VSync vía RAF (evita frenar el lector TCP y elimina renders redundantes)
		let presentBuf = new Uint8Array(0);
		let presentLen = 0;
		let presentW = 0;
		let presentH = 0;
		let presentFlipY = false;
		let present565 = false;
		let presentSeq = 0;
		let drawnSeq = 0;
		let presentRaf: number | null = null;

		const flushPresent = () => {
			presentRaf = null;
			if (ctrl.signal.aborted || presentSeq === drawnSeq || presentLen === 0) return;
			drawnSeq = presentSeq;
			const pixels = presentBuf.subarray(0, presentLen);
			if (renderer) {
				renderer.draw(presentW, presentH, presentFlipY, present565, videoFilter, pixels);
			} else if (ctx2d) {
				if (canvas.width !== presentW || canvas.height !== presentH) {
					canvas.width = presentW;
					canvas.height = presentH;
				}
				const copy = new Uint8ClampedArray(presentW * presentH * 4);
				if (present565) {
					const v16 =
						pixels.byteOffset % 2 === 0
							? new Uint16Array(pixels.buffer, pixels.byteOffset, presentW * presentH)
							: new Uint16Array(pixels.slice().buffer);
					for (let r = 0; r < presentH; r++) {
						const srcRow = presentFlipY ? presentH - 1 - r : r;
						let si = srcRow * presentW;
						let di = r * presentW * 4;
						for (let c = 0; c < presentW; c++, si++, di += 4) {
							const p = v16[si];
							copy[di] = ((p >> 11) & 0x1f) * 255 / 31;
							copy[di + 1] = ((p >> 5) & 0x3f) * 255 / 63;
							copy[di + 2] = (p & 0x1f) * 255 / 31;
							copy[di + 3] = 255;
						}
					}
				} else {
					const rowBytes = presentW * 4;
					if (presentFlipY) {
						for (let r = 0; r < presentH; r++) {
							const srcStart = (presentH - 1 - r) * rowBytes;
							copy.set(pixels.subarray(srcStart, srcStart + rowBytes), r * rowBytes);
						}
					} else {
						copy.set(pixels);
					}
				}
				ctx2d.putImageData(new ImageData(copy, presentW, presentH), 0, 0);
			}
		};

		ctrl.signal.addEventListener('abort', () => {
			if (presentRaf != null) {
				cancelAnimationFrame(presentRaf);
				presentRaf = null;
			}
		});

		void (async () => {
			try {
				const resp = await fetch(`${baseUrl}/native/stream`, {
					cache: 'no-store',
					signal: ctrl.signal
				});
				if (!resp.ok || !resp.body) return;
				const reader = resp.body.getReader();

				// Buffer reutilizable preasignado (soporta RGBA 32-bit y RGB565 16-bit con 0 GC)
				let staging = new Uint8Array(6 * 1024 * 1024);
				let writeLen = 0;
				let dv = new DataView(staging.buffer);

				const ensureCapacity = (needed: number) => {
					if (needed <= staging.length) return;
					let nextCap = staging.length;
					while (nextCap < needed) nextCap = Math.min(nextCap * 2, 24 * 1024 * 1024);
					if (nextCap < needed) nextCap = needed;
					const grown = new Uint8Array(nextCap);
					if (writeLen > 0) grown.set(staging.subarray(0, writeLen), 0);
					staging = grown;
					dv = new DataView(staging.buffer);
				};

				while (!ctrl.signal.aborted) {
					const { done, value } = await reader.read();
					if (done) break;
					if (value && value.length > 0) {
						ensureCapacity(writeLen + value.length);
						staging.set(value, writeLen);
						writeLen += value.length;
					}

					// Consumir todos los frames completos sin copiar y presentar solo el más reciente en VSync
					let offset = 0;
					let latestFrame: {
						w: number;
						h: number;
						aspect: number;
						flipY: boolean;
						isRgb565: boolean;
						pixels: Uint8Array;
					} | null = null;
					while (writeLen - offset >= 16) {
						const w = dv.getUint32(offset, true);
						const h = dv.getUint32(offset + 4, true);
						const aspectX1000 = dv.getUint32(offset + 8, true);
						const flags = dv.getUint32(offset + 12, true);
						const isRgb565 = (flags & 2) !== 0;
						const frameBytes = w * h * (isRgb565 ? 2 : 4);
						if (w === 0 || h === 0 || frameBytes > 16 * 1024 * 1024) {
							offset = writeLen;
							break;
						}
						if (writeLen - offset < 16 + frameBytes) {
							break;
						}
						const pixels = staging.subarray(offset + 16, offset + 16 + frameBytes);
						latestFrame = {
							w,
							h,
							aspect: aspectX1000 >= 500 ? aspectX1000 / 1000 : w / Math.max(1, h),
							flipY: (flags & 1) !== 0,
							isRgb565,
							pixels
						};
						offset += 16 + frameBytes;
					}

					if (latestFrame) {
						if (!nativeHasVideo) {
							nativeHasVideo = true;
							revealHud();
						}
						if (nativeFrameW !== latestFrame.w || nativeFrameH !== latestFrame.h) {
							nativeFrameW = latestFrame.w;
							nativeFrameH = latestFrame.h;
						}
						if (Math.abs(nativeAspect - latestFrame.aspect) > 0.01) {
							nativeAspect = latestFrame.aspect;
						}
						if (presentBuf.length < latestFrame.pixels.length) {
							presentBuf = new Uint8Array(latestFrame.pixels.length);
						}
						presentBuf.set(latestFrame.pixels, 0);
						presentLen = latestFrame.pixels.length;
						presentW = latestFrame.w;
						presentH = latestFrame.h;
						presentFlipY = latestFrame.flipY;
						present565 = latestFrame.isRgb565;
						presentSeq++;
						if (presentRaf == null) {
							presentRaf = requestAnimationFrame(flushPresent);
						}
					}

					if (offset > 0) {
						const rem = writeLen - offset;
						if (rem > 0) {
							staging.copyWithin(0, offset, writeLen);
						}
						writeLen = rem;
					}
				}
			} catch (err) {
				if (!ctrl.signal.aborted) {
					console.warn('Stream nativo cerrado:', err);
				}
			}
		})();
	}

	function pushNativeInputLine(line: string) {
		if (!info?.player_url || !nativeRunning) return;
		if (line === lastInputLine) return;
		lastInputLine = line;
		if (inputInFlight) {
			pendingInputLine = line;
			return;
		}
		const send = (payload: string) => {
			inputInFlight = true;
			fetch(`${info!.player_url}/native/input`, {
				method: 'POST',
				body: payload,
				keepalive: false
			})
				.catch(() => {})
				.finally(() => {
					inputInFlight = false;
					if (pendingInputLine) {
						const next = pendingInputLine;
						pendingInputLine = null;
						send(next);
					}
				});
		};
		send(line);
	}

	function computeAndSendNativeInput() {
		if (info?.engine_type !== 'native' || !nativeRunning) return;
		let mask = 0;
		const setBit = (bit: number, on: boolean) => {
			if (on) mask |= 1 << bit;
		};
		// Teclado
		setBit(4, pressedKeys.has('ArrowUp'));
		setBit(5, pressedKeys.has('ArrowDown'));
		setBit(6, pressedKeys.has('ArrowLeft'));
		setBit(7, pressedKeys.has('ArrowRight'));
		setBit(0, pressedKeys.has('KeyZ') || pressedKeys.has('KeyJ'));
		setBit(8, pressedKeys.has('KeyX') || pressedKeys.has('KeyK'));
		setBit(1, pressedKeys.has('KeyU'));
		setBit(9, pressedKeys.has('KeyI'));
		setBit(10, pressedKeys.has('KeyQ'));
		setBit(11, pressedKeys.has('KeyE'));
		setBit(12, pressedKeys.has('Digit1'));
		setBit(13, pressedKeys.has('Digit3'));
		setBit(3, pressedKeys.has('Enter'));
		setBit(2, pressedKeys.has('ShiftRight') || pressedKeys.has('Backspace'));

		let lx = 0;
		let ly = 0;
		if (pressedKeys.has('KeyA')) lx = -32767;
		if (pressedKeys.has('KeyD')) lx = 32767;
		if (pressedKeys.has('KeyW')) ly = -32767;
		if (pressedKeys.has('KeyS')) ly = 32767;
		let rx = 0;
		let ry = 0;
		let l2 = pressedKeys.has('Digit1') ? 32767 : 0;
		let r2 = pressedKeys.has('Digit3') ? 32767 : 0;

		// Mando Web Gamepad API (fusionado con teclado)
		try {
			const pads = navigator.getGamepads?.() ?? [];
			const gp = pads.find((p) => p && p.connected);
			if (gp) {
				const b = (i: number) => Boolean(gp.buttons[i]?.pressed);
				setBit(0, b(0)); // A -> B libretro
				setBit(8, b(1)); // B -> A libretro
				setBit(1, b(2)); // X -> Y libretro
				setBit(9, b(3)); // Y -> X libretro
				setBit(10, b(4)); // LB
				setBit(11, b(5)); // RB
				setBit(12, b(6)); // LT
				setBit(13, b(7)); // RT
				setBit(2, b(8)); // Select
				setBit(3, b(9)); // Start
				setBit(14, b(10)); // L3
				setBit(15, b(11)); // R3
				setBit(4, b(12)); // D-Pad Up
				setBit(5, b(13)); // D-Pad Down
				setBit(6, b(14)); // D-Pad Left
				setBit(7, b(15)); // D-Pad Right

				const ax = (i: number) => {
					const v = gp.axes[i] ?? 0;
					return Math.abs(v) > 0.12 ? Math.round(Math.max(-1, Math.min(1, v)) * 32767) : 0;
				};
				const glx = ax(0);
				const gly = ax(1);
				const grx = ax(2);
				const gry = ax(3);
				if (glx !== 0) lx = glx;
				if (gly !== 0) ly = gly;
				if (grx !== 0) rx = grx;
				if (gry !== 0) ry = gry;
				const ltVal = Math.round((gp.buttons[6]?.value ?? 0) * 32767);
				const rtVal = Math.round((gp.buttons[7]?.value ?? 0) * 32767);
				if (ltVal > l2) l2 = ltVal;
				if (rtVal > r2) r2 = rtVal;
			}
		} catch {
			// sin gamepad API
		}

		const line = `IN ${mask} ${lx} ${ly} ${rx} ${ry} ${l2} ${r2} ${ptrX} ${ptrY} ${ptrDown ? 1 : 0}`;
		pushNativeInputLine(line);
	}

	function updateCanvasPointer(ev: PointerEvent, down?: boolean) {
		if (!nativeCanvasEl) return;
		const rect = nativeCanvasEl.getBoundingClientRect();
		if (rect.width <= 0 || rect.height <= 0) return;
		const nx = ((ev.clientX - rect.left) / rect.width) * 2 - 1;
		const ny = ((ev.clientY - rect.top) / rect.height) * 2 - 1;
		ptrX = Math.round(Math.max(-1, Math.min(1, nx)) * 32767);
		ptrY = Math.round(Math.max(-1, Math.min(1, ny)) * 32767);
		if (down !== undefined) ptrDown = down;
		computeAndSendNativeInput();
	}

	async function toggleAppFullscreen() {
		try {
			const win = getCurrentWindow();
			const cur = await win.isFullscreen();
			await win.setFullscreen(!cur);
			libraryState.isFullscreen = !cur;
		} catch {
			if (document.fullscreenElement) {
				await document.exitFullscreen().catch(() => {});
				libraryState.isFullscreen = false;
			} else {
				await document.documentElement.requestFullscreen().catch(() => {});
				libraryState.isFullscreen = true;
			}
		}
	}

	async function startEmbeddedNative() {
		if (!rom || nativeStarting) return;
		nativeStarting = true;
		nativeHasVideo = false;
		playerError = null;
		nativeStatusMsg = info?.core_installed ? t('player.startingEngine') : t('player.dlInstant');
		try {
			const st = await api.startNativePlayer(rom.id);
			nativeRunning = st.running;
			nativeStatusMsg = st.message;
		} catch (e) {
			nativeRunning = false;
			playerError = String(e);
			addToast(String(e), 'error');
		} finally {
			nativeStarting = false;
		}
	}

	async function sendNativeCmd(cmd: 'SAVE_STATE' | 'LOAD_STATE' | 'TOGGLE_FULLSCREEN' | 'QUIT') {
		if (cmd === 'TOGGLE_FULLSCREEN') {
			await toggleAppFullscreen();
			return;
		}
		try {
			await api.nativePlayerCommand(cmd);
			if (cmd === 'QUIT') {
				nativeRunning = false;
				nativeHasVideo = false;
				stopNativeVideoStream();
				nativeStatusMsg = t('player.sessionStopped');
			}
		} catch (e) {
			addToast(String(e), 'error');
		}
	}

	async function exitPlayer() {
		stopNativeVideoStream();
		if (info?.engine_type === 'native' && nativeRunning) {
			await api.stopNativePlayer().catch(() => {});
			nativeRunning = false;
			nativeHasVideo = false;
		}
		if (window.history.length > 1) {
			window.history.back();
		} else {
			goto('/');
		}
	}

	async function switchDisc(dir: 'prev' | 'next') {
		if (info?.engine_type === 'native' && nativeDiskTotal > 1) {
			try {
				await api.nativePlayerCommand(dir === 'next' ? 'DISK_NEXT' : 'DISK_PREV');
			} catch (e) {
				addToast(String(e), 'error');
			}
			return;
		}
		if (info?.engine_type === 'wasm' && downloadedDiscs.length > 1) {
			const total = downloadedDiscs.length;
			const nextIdx =
				dir === 'next' ? (currentWasmDiscIndex + 1) % total : (currentWasmDiscIndex + total - 1) % total;
			const target = downloadedDiscs[nextIdx];
			if (target && target.rom_id !== currentRomId) {
				iframeEl?.contentWindow?.postMessage({ type: 'romvault:save-sram' }, '*');
				currentRomId = target.rom_id;
				await loadState(target.rom_id);
				iframeKey += 1;
				addToast(t('player.disc', { cur: target.disc_number, total }), 'info');
			}
		}
	}

	async function loadState(id: string) {
		try {
			const [r, p, discs] = await Promise.all([
				api.getRomDetail(id),
				api.getPlayerInfo(id),
				api.getRomDiscs(id).catch(() => [] as DiscOption[])
			]);
			rom = r;
			info = p;
			romDiscs = discs;
			if (p.display_mode) displayMode = p.display_mode;
			if (p.video_filter) videoFilter = p.video_filter;
			if (typeof p.volume === 'number') volume = p.volume;
			error = null;

			// Si no está descargada aún, auto-descargar para experiencia 1-clic
			if (!p.is_downloaded && !autoDownloadStarted && (r.download_url || r.torrent_path)) {
				autoDownloadStarted = true;
				await api.enqueueDownload(id);
				await refreshDownloads();
			}
		} catch (e) {
			error = String(e);
		} finally {
			loading = false;
		}
	}

	function revealHud() {
		hudVisible = true;
		if (hudTimer) clearTimeout(hudTimer);
		hudTimer = setTimeout(() => {
			if (
				info?.is_downloaded &&
				info?.supported_in_app &&
				(info.engine_type === 'wasm' || (info.engine_type === 'native' && nativeHasVideo))
			) {
				hudVisible = false;
			}
		}, 3200);
	}

	function sendSaveState() {
		if (info?.engine_type === 'native') {
			void sendNativeCmd('SAVE_STATE');
			return;
		}
		iframeEl?.contentWindow?.postMessage({ type: 'romvault:save-state' }, '*');
		addToast(t('player.savingState'), 'info');
	}

	function sendLoadState() {
		if (info?.engine_type === 'native') {
			void sendNativeCmd('LOAD_STATE');
			return;
		}
		iframeEl?.contentWindow?.postMessage({ type: 'romvault:load-state' }, '*');
		addToast(t('player.loadingState'), 'info');
	}

	function sendSaveSram() {
		iframeEl?.contentWindow?.postMessage({ type: 'romvault:save-sram' }, '*');
		addToast(t('player.savingSram'), 'info');
	}

	function reloadPlayer() {
		if (info?.engine_type === 'native') {
			void startEmbeddedNative();
			return;
		}
		playerError = null;
		gameStarted = false;
		playerStatusText = t('player.restartingCore');
		iframeSlow = false;
		iframeKey += 1;
	}

	async function retryCurrentDownload() {
		if (!rom) return;
		try {
			if (dlTask?.status === 'paused') {
				await api.resumeDownload(dlTask.id);
			} else if (dlTask?.status === 'error' || dlTask?.status === 'cancelled') {
				await api.retryDownload(dlTask.id);
			} else {
				await api.enqueueDownload(rom.id);
			}
			await refreshDownloads();
			addToast(t('player.retryingDl'), 'info');
		} catch (e) {
			addToast(String(e), 'error');
		}
	}

	async function launchNativeFallback() {
		if (!rom) return;
		try {
			const msg = await api.launchRom(rom.id);
			addToast(msg, 'success');
		} catch (e) {
			addToast(String(e), 'error');
		}
	}

	onMount(() => {
		const id = decodeURIComponent(page.params.id ?? '');
		currentRomId = id;
		loadState(id);

		const poll = setInterval(async () => {
			if (!info) return;
			if (info.is_downloaded) {
				clearInterval(poll);
				return;
			}
			const status = dlTask?.status;
			if (status === 'error' || status === 'paused' || status === 'cancelled') {
				return;
			}
			await refreshDownloads();
			await syncDownloadedState(id);
		}, 2500);

		const onKeyDown = (ev: KeyboardEvent) => {
			if (info?.engine_type !== 'native' || !nativeRunning) return;
			if (ev.code === 'Escape') {
				ev.preventDefault();
				ev.stopPropagation();
				void exitPlayer();
				return;
			}
			if (ev.code === 'F5') {
				ev.preventDefault();
				void sendNativeCmd('SAVE_STATE');
				return;
			}
			if (ev.code === 'F7') {
				ev.preventDefault();
				void sendNativeCmd('LOAD_STATE');
				return;
			}
			if (ev.code === 'F11') {
				ev.preventDefault();
				void toggleAppFullscreen();
				return;
			}
			if (NATIVE_GAME_CODES.has(ev.code)) {
				ev.preventDefault();
				ev.stopPropagation();
				if (!pressedKeys.has(ev.code)) {
					pressedKeys.add(ev.code);
					computeAndSendNativeInput();
				}
			}
		};

		const onKeyUp = (ev: KeyboardEvent) => {
			if (info?.engine_type !== 'native') return;
			if (pressedKeys.delete(ev.code)) {
				ev.preventDefault();
				ev.stopPropagation();
				computeAndSendNativeInput();
			}
		};

		const onBlur = () => {
			if (pressedKeys.size > 0 || ptrDown) {
				pressedKeys.clear();
				ptrDown = false;
				computeAndSendNativeInput();
			}
		};

		const hasConnectedGamepad = () => {
			try {
				const pads = navigator.getGamepads?.() ?? [];
				return Array.from(pads).some((p) => p && p.connected);
			} catch {
				return false;
			}
		};

		// Solo ejecutar RAF de mando si hay un mando conectado (0% CPU en teclado/WASM)
		const tickGamepad = () => {
			if (!hasConnectedGamepad()) {
				inputRafId = null;
				return;
			}
			if (info?.engine_type === 'native' && nativeRunning) {
				computeAndSendNativeInput();
			}
			inputRafId = requestAnimationFrame(tickGamepad);
		};
		const ensureGamepadRaf = () => {
			if (inputRafId == null && hasConnectedGamepad()) {
				inputRafId = requestAnimationFrame(tickGamepad);
			}
		};
		const onGamepadConnected = () => ensureGamepadRaf();
		const onGamepadDisconnected = () => {
			if (!hasConnectedGamepad() && inputRafId != null) {
				cancelAnimationFrame(inputRafId);
				inputRafId = null;
			}
		};
		ensureGamepadRaf();

		const onMsg = (ev: MessageEvent) => {
			const data = ev.data;
			if (!data?.type) return;
			if (data.type === 'romvault:state-saved') addToast(t('player.stateSaved'), 'success');
			if (data.type === 'romvault:state-loaded') addToast(t('player.stateLoaded'), 'success');
			if (data.type === 'romvault:sram-saved') addToast(t('player.sramSaved'), 'success');
			if (data.type === 'romvault:player-status') playerStatusText = data.status;
			if (data.type === 'romvault:game-started') {
				gameStarted = true;
				playerStatusText = null;
				playerError = null;
				iframeSlow = false;
				if (iframeTimer) clearTimeout(iframeTimer);
				syncDisplayConfigToEngine();
			}
			if (data.type === 'romvault:telemetry' && data.kind === 'error') {
				const msg = String(data.message || 'Error');
				if (/permission was denied|wake-lock|wakelock|feature-policy|notallowederror/i.test(msg)) {
					return;
				}
				if (!gameStarted) {
					playerError = msg;
				}
			}
		};

		let unlistenNative: (() => void) | null = null;
		api.onNativePlayerEvent((ev) => {
			if (ev.rom_id && ev.rom_id !== id) return;
			if (ev.event === 'downloading_core' || ev.event === 'loading') {
				nativeStatusMsg = t('player.preparing');
			} else if (ev.event === 'started') {
				nativeRunning = true;
				nativeStarting = false;
				playerError = null;
				nativeStatusMsg = '';
			} else if (ev.event === 'disk_info') {
				nativeDiskIndex = ev.index ?? 0;
				nativeDiskTotal = ev.total ?? 0;
			} else if (ev.event === 'disk_changed') {
				nativeDiskIndex = ev.index ?? 0;
				nativeDiskTotal = ev.total ?? nativeDiskTotal;
				addToast(ev.message, 'success');
			} else if (ev.event === 'disk_error') {
				addToast(ev.message, 'info');
			} else if (ev.event === 'state_saved') {
				addToast(t('player.stateSaved'), 'success');
			} else if (ev.event === 'state_loaded') {
				addToast(t('player.stateLoaded'), 'success');
			} else if (ev.event === 'state_error') {
				addToast(ev.message, 'info');
			} else if (ev.event === 'error') {
				nativeRunning = false;
				nativeStarting = false;
				nativeHasVideo = false;
				playerError = ev.message;
			} else if (ev.event === 'exited') {
				nativeRunning = false;
				nativeStarting = false;
				nativeHasVideo = false;
				stopNativeVideoStream();
				nativeStatusMsg = t('player.sessionEnded');
			}
		})
			.then((fn) => {
				unlistenNative = fn;
			})
			.catch(() => {});

		window.addEventListener('message', onMsg);
		window.addEventListener('keydown', onKeyDown, true);
		window.addEventListener('keyup', onKeyUp, true);
		window.addEventListener('blur', onBlur);
		window.addEventListener('gamepadconnected', onGamepadConnected);
		window.addEventListener('gamepaddisconnected', onGamepadDisconnected);
		revealHud();

		return () => {
			clearInterval(poll);
			if (hudTimer) clearTimeout(hudTimer);
			if (iframeTimer) clearTimeout(iframeTimer);
			if (inputRafId != null) cancelAnimationFrame(inputRafId);
			window.removeEventListener('message', onMsg);
			window.removeEventListener('keydown', onKeyDown, true);
			window.removeEventListener('keyup', onKeyUp, true);
			window.removeEventListener('blur', onBlur);
			window.removeEventListener('gamepadconnected', onGamepadConnected);
			window.removeEventListener('gamepaddisconnected', onGamepadDisconnected);
			unlistenNative?.();
			stopNativeVideoStream();
			if (info?.engine_type === 'native' && nativeRunning) {
				void api.stopNativePlayer().catch(() => {});
			}
		};
	});
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
	onmousemove={revealHud}
	class="fixed inset-0 z-50 flex flex-col bg-[#060608] text-white"
>
	<!-- HUD superior auto-ocultable (unificado para las 10 consolas dentro de ROMVault) -->
	<div
		class="pointer-events-none fixed inset-x-0 top-0 z-50 flex items-center justify-between gap-4 bg-gradient-to-b from-black/90 via-black/55 to-transparent px-6 py-4 transition-opacity duration-300 {hudVisible ? 'opacity-100' : 'opacity-0'}"
	>
		<div class="pointer-events-auto flex items-center gap-3">
			<button
				type="button"
				onclick={exitPlayer}
				class="flex items-center gap-2 rounded-md border border-white/15 bg-black/85 px-3.5 py-2 text-xs font-semibold text-white transition hover:bg-white hover:text-black"
			>
				<Icon name="chevron-left" size={18} />
				<span>{t('player.exit')}</span>
			</button>
			{#if rom}
				<div class="hidden sm:block">
					<div class="text-sm font-black leading-tight text-white">{rom.clean_title}</div>
				</div>
			{/if}
		</div>

		{#if info?.is_downloaded}
			<div class="pointer-events-auto flex flex-wrap items-center justify-end gap-2">
				{#if info.supported_in_app}
					{#if hasMultiDiscHud}
						<div class="flex items-center gap-1 rounded-full border border-[#00d4ff]/40 bg-black/85 px-2 py-1 text-xs font-bold text-white">
							<button
								type="button"
								onclick={() => switchDisc('prev')}
								title={t('player.prevDisc')}
								class="flex h-6 w-6 items-center justify-center rounded-full hover:bg-white/15"
							>
								<Icon name="chevron-left" size={14} />
							</button>
							<span class="px-1.5 text-[#00d4ff]">
								{#if info.engine_type === 'native'}
									{t('player.disc', { cur: nativeDiskIndex + 1, total: nativeDiskTotal })}
								{:else}
									{t('player.disc', { cur: downloadedDiscs[currentWasmDiscIndex]?.disc_number ?? 1, total: downloadedDiscs.length })}
								{/if}
							</span>
							<button
								type="button"
								onclick={() => switchDisc('next')}
								title={t('player.nextDisc')}
								class="flex h-6 w-6 items-center justify-center rounded-full hover:bg-white/15"
							>
								<Icon name="chevron-right" size={14} />
							</button>
						</div>
					{/if}
					<button
						type="button"
						onclick={sendSaveState}
						class="rounded-md border border-white/15 bg-black/85 px-3 py-1.5 text-xs font-semibold text-white transition hover:bg-white hover:text-black"
					>
						{t('player.saveState')}
					</button>
					{#if info.engine_type === 'wasm'}
						<button
							type="button"
							onclick={sendSaveSram}
							class="rounded-md border border-white/15 bg-black/70 px-3 py-1.5 text-xs font-semibold text-white transition hover:bg-white hover:text-black"
						>
							{t('player.saveSram')}
						</button>
					{/if}
					<button
						type="button"
						onclick={sendLoadState}
						class="rounded-md border border-white/15 bg-black/70 px-3 py-1.5 text-xs font-semibold text-white transition hover:bg-white hover:text-black"
					>
						{t('player.loadState')}
					</button>
					<button
						type="button"
						onclick={cycleDisplayMode}
						class="rounded-md border border-white/15 bg-black/70 px-3 py-1.5 text-xs font-semibold text-white transition hover:bg-white/20"
					>
						{displayModeLabel}
					</button>
					<button
						type="button"
						onclick={cycleVideoFilter}
						class="rounded-md border border-white/15 bg-black/70 px-3 py-1.5 text-xs font-semibold text-white transition hover:bg-white/20"
					>
						{videoFilterLabel}
					</button>
					<button
						type="button"
						onclick={toggleMute}
						title={muted ? t('player.unmute') : t('player.mute')}
						class="rounded-md border border-white/15 bg-black/70 px-3 py-1.5 text-xs font-semibold {muted ? 'text-rose-300' : 'text-white'} transition hover:bg-white/20"
					>
						{muted ? '🔇 0%' : `🔊 ${volume}%`}
					</button>
					<button
						type="button"
						onclick={toggleAppFullscreen}
						class="rounded-md border border-white/15 bg-black/70 px-3 py-1.5 text-xs font-semibold text-white transition hover:bg-white/20"
					>
						{t('player.fullscreenKey')}
					</button>
				{/if}
				<button
					type="button"
					onclick={reloadPlayer}
					class="rounded-md border border-white/15 bg-black/70 px-3 py-1.5 text-xs font-semibold text-white transition hover:bg-white/20"
				>
					{info.engine_type === 'native' ? t('player.restartEngine') : t('player.reload')}
				</button>
			</div>
		{/if}
	</div>

	{#if loading}
		<div class="flex flex-1 flex-col items-center justify-center gap-4">
			<div class="h-12 w-12 animate-spin rounded-full border-4 border-[#00d4ff]/20 border-t-[#00d4ff]"></div>
			<p class="text-sm font-semibold text-slate-300">{t('player.preparing')}</p>
		</div>
	{:else if error}
		<div class="flex flex-1 flex-col items-center justify-center gap-4 px-6 text-center">
			<p class="text-xl font-black text-rose-300">{t('player.cannotStart')}</p>
			<p class="max-w-md text-sm text-slate-400">{error}</p>
			<button onclick={() => goto('/')} class="rounded-xl bg-white px-6 py-3 text-sm font-black text-slate-950">{t('player.backHome')}</button>
		</div>
	{:else if info && !info.is_downloaded}
		<!-- Pantalla de descarga antes de arrancar -->
		<div class="relative flex flex-1 flex-col items-center justify-center overflow-hidden px-6 text-center">
			<div class="relative z-10 flex max-w-md flex-col items-center gap-5">
				{#if coverSrc}
					<img src={coverSrc} alt={rom?.clean_title} class="h-56 w-auto rounded-2xl shadow-2xl" />
				{/if}
				<div>
					<h1 class="text-2xl font-black text-white">{rom?.clean_title}</h1>
					<p class="mt-1 text-sm {dlTask?.status === 'error' ? 'text-rose-300' : 'text-slate-300'}">
						{#if dlTask?.status === 'error'}
							{t('player.dlError', { msg: dlTask.error_message ?? 'Error' })}
						{:else if dlTask?.status === 'paused'}
							{t('player.dlPaused', { msg: dlTask.error_message ?? '' })}
						{:else if dlTask?.status === 'verifying'}
							{t('player.dlVerifying')}
						{:else}
							{t('player.dlInstant')}
						{/if}
					</p>
				</div>

				<div class="h-2.5 w-full overflow-hidden rounded-full bg-white/10">
					<div
						class="h-full rounded-full transition-all duration-300 {dlTask?.status === 'error'
							? 'bg-rose-500'
							: 'bg-[#00d4ff]'}"
						style="width: {dlTask?.progress_pct ?? 4}%"
					></div>
				</div>

				{#if dlTask}
					<div class="flex w-full justify-between text-xs font-semibold tabular-nums text-slate-400">
						<span>{formatBytes(dlTask.downloaded_bytes)} / {formatBytes(dlTask.total_bytes)} ({dlTask.progress_pct.toFixed(0)}%)</span>
						<span>{formatSpeed(dlTask.speed_bps)} · ETA {formatEta(dlTask.eta_seconds)}</span>
					</div>
				{/if}

				{#if dlTask?.status === 'error' || dlTask?.status === 'paused'}
					<div class="flex items-center gap-3 pt-1">
						<button
							type="button"
							onclick={retryCurrentDownload}
							class="rounded-xl bg-[#00d4ff] px-5 py-2.5 text-sm font-extrabold text-slate-950 hover:bg-[#38bdf8]"
						>
							{dlTask.status === 'paused' ? t('player.resumeDl') : t('player.retryDl')}
						</button>
						<button
							type="button"
							onclick={() => (window.history.length > 1 ? window.history.back() : goto('/'))}
							class="rounded-xl border border-white/15 bg-white/10 px-5 py-2.5 text-sm font-bold text-white hover:bg-white/20"
						>
							{t('detail.back')}
						</button>
					</div>
				{/if}
			</div>
		</div>
	{:else if info && info.supported_in_app && info.engine_type === 'wasm'}
		<!-- Motor Libretro WASM integrado dentro de la misma ventana -->
		<div class="relative h-full w-full">
			{#if playerError}
				<div class="absolute inset-0 z-40 flex flex-col items-center justify-center gap-4 bg-[#060608]/95 px-6 text-center">
					<p class="text-xl font-bold text-rose-300">{t('player.startError')}</p>
					<p class="max-w-lg text-sm text-zinc-300">{playerError}</p>
					<div class="flex flex-wrap items-center justify-center gap-3">
						<button type="button" onclick={reloadPlayer} class="rounded-md bg-white px-5 py-2.5 text-sm font-bold text-black hover:bg-zinc-200">
							{t('downloads.retry')}
						</button>
						<button type="button" onclick={() => goto('/')} class="rounded-md border border-white/15 bg-white/10 px-5 py-2.5 text-sm font-semibold text-white hover:bg-white/20">
							{t('detail.back')}
						</button>
					</div>
				</div>
			{/if}

			{#key iframeKey}
				<iframe
					bind:this={iframeEl}
					src={info.player_url}
					title={rom?.clean_title ?? 'ROMVault Player'}
					allow="autoplay; fullscreen; gamepad; screen-wake-lock"
					onload={() => {
						iframeSlow = false;
						if (iframeTimer) clearTimeout(iframeTimer);
					}}
					class="h-full w-full border-0 bg-[#060608]"
				></iframe>
			{/key}

			{#if playerStatusText && !playerError}
				<div class="pointer-events-none absolute bottom-5 left-5 z-40 rounded-md border border-white/10 bg-[#111114]/95 px-3.5 py-2 text-xs font-medium text-zinc-200">
					{playerStatusText}
				</div>
			{/if}

			{#if iframeSlow && !playerError}
				<div class="absolute bottom-5 right-5 z-40 flex items-center gap-3 rounded-lg border border-amber-400/35 bg-[#111114] px-4 py-3 text-xs text-zinc-200 shadow-xl">
					<span>{t('player.slowCore')}</span>
					<button
						type="button"
						onclick={reloadPlayer}
						class="rounded-md bg-white px-3 py-1.5 font-bold text-black hover:bg-zinc-200"
					>
						{t('downloads.retry')}
					</button>
				</div>
			{/if}
		</div>
	{:else if info && info.supported_in_app && info.engine_type === 'native'}
		<!-- Motor Libretro GL renderizado a pantalla completa DIRECTAMENTE dentro de ROMVault (0 ventanas externas) -->
		<div
			bind:this={nativeViewportEl}
			class="relative flex h-full w-full items-center justify-center overflow-hidden bg-black"
		>
			<canvas
				bind:this={nativeCanvasEl}
				style="width: {canvasBox.width}px; height: {canvasBox.height}px; image-rendering: {videoFilter === 'sharp' ? 'pixelated' : 'auto'};"
				onpointerdown={(e) => {
					e.currentTarget.setPointerCapture(e.pointerId);
					updateCanvasPointer(e, true);
				}}
				onpointermove={(e) => updateCanvasPointer(e)}
				onpointerup={(e) => updateCanvasPointer(e, false)}
				onpointercancel={(e) => updateCanvasPointer(e, false)}
				class="block cursor-crosshair select-none bg-black {nativeHasVideo ? 'opacity-100' : 'opacity-0'}"
			></canvas>

			{#if !nativeHasVideo && !playerError}
				<div class="absolute inset-0 flex flex-col items-center justify-center gap-5 px-6 text-center">
					{#if coverSrc}
						<img src={coverSrc} alt={rom?.clean_title} class="h-52 w-auto rounded-2xl border border-white/10 shadow-2xl" />
					{/if}
					<h1 class="text-2xl font-black text-white">{rom?.clean_title}</h1>
					{#if nativeStarting || nativeRunning}
						<div class="flex items-center gap-3 text-sm font-semibold text-slate-300">
							<div class="h-5 w-5 animate-spin rounded-full border-2 border-[#00d4ff]/20 border-t-[#00d4ff]"></div>
							<span>{nativeStatusMsg || t('player.preparing')}</span>
						</div>
					{:else}
						<button
							type="button"
							onclick={startEmbeddedNative}
							class="flex items-center gap-2 rounded-2xl bg-white px-7 py-3.5 text-base font-black text-slate-950 hover:bg-[#00d4ff]"
						>
							<Icon name="play" size={20} />
							<span>{t('player.launchGame')}</span>
						</button>
					{/if}
				</div>
			{/if}

			{#if playerError}
				<div class="absolute inset-0 z-40 flex flex-col items-center justify-center gap-4 bg-[#060608]/95 px-6 text-center">
					<p class="text-xl font-bold text-rose-300">{t('player.startError')}</p>
					<p class="max-w-lg text-sm text-zinc-300">{playerError}</p>
					<div class="flex flex-wrap items-center justify-center gap-3">
						<button type="button" onclick={reloadPlayer} class="rounded-md bg-white px-5 py-2.5 text-sm font-bold text-black hover:bg-zinc-200">
							{t('downloads.retry')}
						</button>
						<button type="button" onclick={exitPlayer} class="rounded-md border border-white/15 bg-white/10 px-5 py-2.5 text-sm font-semibold text-white hover:bg-white/20">
							{t('detail.back')}
						</button>
					</div>
				</div>
			{/if}
		</div>
	{:else if info && !info.supported_in_app}
		<div class="flex flex-1 flex-col items-center justify-center gap-5 px-6 text-center">
			{#if coverSrc}
				<img src={coverSrc} alt={rom?.clean_title} class="h-60 w-auto rounded-2xl shadow-2xl" />
			{/if}
			<h1 class="text-3xl font-black text-white">{rom?.clean_title}</h1>
			<button
				type="button"
				onclick={launchNativeFallback}
				class="flex items-center gap-2 rounded-2xl bg-white px-7 py-3.5 text-base font-black text-slate-950 hover:bg-[#00d4ff]"
			>
				<Icon name="play" size={20} /> {t('downloads.retry')}
			</button>
		</div>
	{/if}
</div>
