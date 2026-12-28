//! Motor Libretro nativo embebido dentro de ROMVault (sin apps externas ni Flatpaks).
//!
//! Carga dinámicamente:
//! - El núcleo oficial Libretro (`~/.local/share/romvault/cores/<core>_libretro.so`)
//! - `libSDL2-2.0.so.0` (ventana nativa Wayland/X11, OpenGL 3.3/4.3 Core/Compat, audio PipeWire/PulseAudio, teclado, mando y ratón/táctil 3DS)
//! - `libGL.so.1` + `SDL_GL_GetProcAddress` (FBO hardware-rendered con `glBlitFramebuffer` y fallback software)
//!
//! Se ejecuta mediante auto-invocación del propio binario de ROMVault (`romvault --internal-player ...`)
//! para aislar fallos de núcleos C++ y ejecutar SDL2/Wayland en el hilo principal sin conflictos con GTK3.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::io::{BufRead, Read, Write};
use std::net::{TcpListener as StdTcpListener, TcpStream as StdTcpStream};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use libloading::{Library, Symbol};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::config::{AppConfig, EmulationConfig};
use crate::player::cores::{prepare_bios_layout_for_core, prepare_rom_for_native_core};
use crate::player::presets::build_native_options;

// ============================================================================
// Constantes y tipos C ABI de Libretro (libretro.h)
// ============================================================================

const RETRO_HW_FRAME_BUFFER_VALID: *const c_void = (-1isize) as *const c_void;

const RETRO_PIXEL_FORMAT_XRGB8888: u32 = 1;
const RETRO_PIXEL_FORMAT_RGB565: u32 = 2;

const RETRO_MEMORY_SAVE_RAM: c_uint = 0;

const RETRO_DEVICE_JOYPAD: c_uint = 1;
const RETRO_DEVICE_MOUSE: c_uint = 2;
const RETRO_DEVICE_ANALOG: c_uint = 5;
const RETRO_DEVICE_POINTER: c_uint = 6;

const RETRO_DEVICE_ID_JOYPAD_B: c_uint = 0;
const RETRO_DEVICE_ID_JOYPAD_Y: c_uint = 1;
const RETRO_DEVICE_ID_JOYPAD_SELECT: c_uint = 2;
const RETRO_DEVICE_ID_JOYPAD_START: c_uint = 3;
const RETRO_DEVICE_ID_JOYPAD_UP: c_uint = 4;
const RETRO_DEVICE_ID_JOYPAD_DOWN: c_uint = 5;
const RETRO_DEVICE_ID_JOYPAD_LEFT: c_uint = 6;
const RETRO_DEVICE_ID_JOYPAD_RIGHT: c_uint = 7;
const RETRO_DEVICE_ID_JOYPAD_A: c_uint = 8;
const RETRO_DEVICE_ID_JOYPAD_X: c_uint = 9;
const RETRO_DEVICE_ID_JOYPAD_L: c_uint = 10;
const RETRO_DEVICE_ID_JOYPAD_R: c_uint = 11;
const RETRO_DEVICE_ID_JOYPAD_L2: c_uint = 12;
const RETRO_DEVICE_ID_JOYPAD_R2: c_uint = 13;
const RETRO_DEVICE_ID_JOYPAD_L3: c_uint = 14;
const RETRO_DEVICE_ID_JOYPAD_R3: c_uint = 15;
const RETRO_DEVICE_ID_JOYPAD_MASK: c_uint = 256;

const RETRO_DEVICE_INDEX_ANALOG_LEFT: c_uint = 0;
const RETRO_DEVICE_INDEX_ANALOG_RIGHT: c_uint = 1;
const RETRO_DEVICE_INDEX_ANALOG_BUTTON: c_uint = 2;
const RETRO_DEVICE_ID_ANALOG_X: c_uint = 0;
const RETRO_DEVICE_ID_ANALOG_Y: c_uint = 1;

const RETRO_DEVICE_ID_POINTER_X: c_uint = 0;
const RETRO_DEVICE_ID_POINTER_Y: c_uint = 1;
const RETRO_DEVICE_ID_POINTER_PRESSED: c_uint = 2;

const RETRO_HW_CONTEXT_NONE: u32 = 0;
const RETRO_HW_CONTEXT_OPENGL: u32 = 1;
const RETRO_HW_CONTEXT_OPENGLES2: u32 = 2;
const RETRO_HW_CONTEXT_OPENGL_CORE: u32 = 3;
const RETRO_HW_CONTEXT_OPENGLES3: u32 = 4;
const RETRO_HW_CONTEXT_OPENGLES_VERSION: u32 = 5;

const RETRO_ENVIRONMENT_EXPERIMENTAL: u32 = 0x10000;
const RETRO_ENVIRONMENT_SET_ROTATION: u32 = 1;
const RETRO_ENVIRONMENT_GET_OVERSCAN: u32 = 2;
const RETRO_ENVIRONMENT_GET_CAN_DUPE: u32 = 3;
const RETRO_ENVIRONMENT_SET_MESSAGE: u32 = 6;
const RETRO_ENVIRONMENT_SHUTDOWN: u32 = 7;
const RETRO_ENVIRONMENT_SET_PERFORMANCE_LEVEL: u32 = 8;
const RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY: u32 = 9;
const RETRO_ENVIRONMENT_SET_PIXEL_FORMAT: u32 = 10;
const RETRO_ENVIRONMENT_SET_INPUT_DESCRIPTORS: u32 = 11;
const RETRO_ENVIRONMENT_SET_KEYBOARD_CALLBACK: u32 = 12;
const RETRO_ENVIRONMENT_SET_DISK_CONTROL_INTERFACE: u32 = 13;
const RETRO_ENVIRONMENT_SET_HW_RENDER: u32 = 14;
const RETRO_ENVIRONMENT_GET_VARIABLE: u32 = 15;
const RETRO_ENVIRONMENT_SET_VARIABLES: u32 = 16;
const RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE: u32 = 17;
const RETRO_ENVIRONMENT_SET_SUPPORT_NO_GAME: u32 = 18;
const RETRO_ENVIRONMENT_GET_LIBRETRO_PATH: u32 = 19;
const RETRO_ENVIRONMENT_SET_FRAME_TIME_CALLBACK: u32 = 21;
const RETRO_ENVIRONMENT_SET_AUDIO_CALLBACK: u32 = 22;
const RETRO_ENVIRONMENT_GET_RUMBLE_INTERFACE: u32 = 23;
const RETRO_ENVIRONMENT_GET_INPUT_DEVICE_CAPABILITIES: u32 = 24;
const RETRO_ENVIRONMENT_GET_LOG_INTERFACE: u32 = 27;
const RETRO_ENVIRONMENT_GET_CORE_ASSETS_DIRECTORY: u32 = 30;
const RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY: u32 = 31;
const RETRO_ENVIRONMENT_SET_SYSTEM_AV_INFO: u32 = 32;
const RETRO_ENVIRONMENT_SET_CONTROLLER_INFO: u32 = 35;
const RETRO_ENVIRONMENT_SET_MEMORY_MAPS: u32 = 36;
const RETRO_ENVIRONMENT_SET_GEOMETRY: u32 = 37;
const RETRO_ENVIRONMENT_GET_USERNAME: u32 = 38;
const RETRO_ENVIRONMENT_GET_LANGUAGE: u32 = 39;
const RETRO_ENVIRONMENT_SET_HW_SHARED_CONTEXT: u32 = 44;
const RETRO_ENVIRONMENT_GET_AUDIO_VIDEO_ENABLE: u32 = 47;
const RETRO_ENVIRONMENT_GET_INPUT_BITMASKS: u32 = 51;
const RETRO_ENVIRONMENT_GET_CORE_OPTIONS_VERSION: u32 = 52;
const RETRO_ENVIRONMENT_GET_PREFERRED_HW_RENDER: u32 = 56;
const RETRO_ENVIRONMENT_GET_DISK_CONTROL_INTERFACE_VERSION: u32 = 57;
const RETRO_ENVIRONMENT_SET_DISK_CONTROL_INTERFACE_EXT: u32 = 58;
const RETRO_ENVIRONMENT_SET_VARIABLE: u32 = 66;

const RETRO_LANGUAGE_SPANISH: u32 = 3;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RetroDiskControlCallback {
    set_eject_state: Option<unsafe extern "C" fn(bool) -> bool>,
    get_eject_state: Option<unsafe extern "C" fn() -> bool>,
    get_image_index: Option<unsafe extern "C" fn() -> c_uint>,
    set_image_index: Option<unsafe extern "C" fn(c_uint) -> bool>,
    get_num_images: Option<unsafe extern "C" fn() -> c_uint>,
    replace_image_index: Option<unsafe extern "C" fn(c_uint, *const RetroGameInfo) -> bool>,
    add_image_index: Option<unsafe extern "C" fn() -> bool>,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RetroDiskControlExtCallback {
    set_eject_state: Option<unsafe extern "C" fn(bool) -> bool>,
    get_eject_state: Option<unsafe extern "C" fn() -> bool>,
    get_image_index: Option<unsafe extern "C" fn() -> c_uint>,
    set_image_index: Option<unsafe extern "C" fn(c_uint) -> bool>,
    get_num_images: Option<unsafe extern "C" fn() -> c_uint>,
    replace_image_index: Option<unsafe extern "C" fn(c_uint, *const RetroGameInfo) -> bool>,
    add_image_index: Option<unsafe extern "C" fn() -> bool>,
    set_initial_image: Option<unsafe extern "C" fn(c_uint, *const c_char) -> bool>,
    get_image_path: Option<unsafe extern "C" fn(c_uint, *mut c_char, usize) -> bool>,
    get_image_label: Option<unsafe extern "C" fn(c_uint, *mut c_char, usize) -> bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiskCommand {
    Next,
    Prev,
    Set(u32),
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
struct RetroSystemInfo {
    library_name: *const c_char,
    library_version: *const c_char,
    valid_extensions: *const c_char,
    need_fullpath: bool,
    block_extract: bool,
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
struct RetroGameGeometry {
    base_width: c_uint,
    base_height: c_uint,
    max_width: c_uint,
    max_height: c_uint,
    aspect_ratio: f32,
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
struct RetroSystemTiming {
    fps: f64,
    sample_rate: f64,
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
struct RetroSystemAvInfo {
    geometry: RetroGameGeometry,
    timing: RetroSystemTiming,
}

#[repr(C)]
struct RetroGameInfo {
    path: *const c_char,
    data: *const c_void,
    size: usize,
    meta: *const c_char,
}

#[repr(C)]
struct RetroVariable {
    key: *const c_char,
    value: *const c_char,
}

#[repr(C)]
struct RetroMessage {
    msg: *const c_char,
    frames: c_uint,
}

#[repr(C)]
struct RetroRumbleInterface {
    set_rumble_state: Option<unsafe extern "C" fn(c_uint, c_uint, u16) -> bool>,
}

#[repr(C)]
struct RetroLogCallback {
    log: Option<unsafe extern "C" fn(c_uint, *const c_char)>,
}

type RetroProcAddress = Option<unsafe extern "C" fn()>;
type RetroHwContextResetFn = Option<unsafe extern "C" fn()>;
type RetroHwGetCurrentFramebufferFn = Option<unsafe extern "C" fn() -> usize>;
type RetroHwGetProcAddressFn = Option<unsafe extern "C" fn(*const c_char) -> RetroProcAddress>;

#[repr(C)]
#[derive(Clone, Copy)]
struct RetroHwRenderCallback {
    context_type: u32,
    context_reset: RetroHwContextResetFn,
    get_current_framebuffer: RetroHwGetCurrentFramebufferFn,
    get_proc_address: RetroHwGetProcAddressFn,
    depth: bool,
    stencil: bool,
    bottom_left_origin: bool,
    version_major: c_uint,
    version_minor: c_uint,
    cache_context: bool,
    context_destroy: RetroHwContextResetFn,
    debug_context: bool,
}

impl Default for RetroHwRenderCallback {
    fn default() -> Self {
        Self {
            context_type: RETRO_HW_CONTEXT_NONE,
            context_reset: None,
            get_current_framebuffer: None,
            get_proc_address: None,
            depth: true,
            stencil: false,
            bottom_left_origin: true,
            version_major: 0,
            version_minor: 0,
            cache_context: false,
            context_destroy: None,
            debug_context: false,
        }
    }
}

// ============================================================================
// Constantes y tipos C ABI de SDL2 (verificados en Linux x86_64)
// ============================================================================

const SDL_INIT_AUDIO: u32 = 0x10;
const SDL_INIT_VIDEO: u32 = 0x20;
const SDL_INIT_GAMECONTROLLER: u32 = 0x2000;

const SDL_WINDOWPOS_CENTERED: c_int = 0x2fff_0000;
const SDL_WINDOW_OPENGL: u32 = 0x2;
const SDL_WINDOW_SHOWN: u32 = 0x4;
const SDL_WINDOW_HIDDEN: u32 = 0x8;
const SDL_WINDOW_RESIZABLE: u32 = 0x20;
const SDL_WINDOW_FULLSCREEN_DESKTOP: u32 = 0x1001;

const SDL_GL_RED_SIZE: c_int = 0;
const SDL_GL_GREEN_SIZE: c_int = 1;
const SDL_GL_BLUE_SIZE: c_int = 2;
const SDL_GL_DOUBLEBUFFER: c_int = 5;
const SDL_GL_DEPTH_SIZE: c_int = 6;
const SDL_GL_STENCIL_SIZE: c_int = 7;
const SDL_GL_CONTEXT_MAJOR_VERSION: c_int = 17;
const SDL_GL_CONTEXT_MINOR_VERSION: c_int = 18;
const SDL_GL_CONTEXT_PROFILE_MASK: c_int = 21;
const SDL_GL_SHARE_WITH_CURRENT_CONTEXT: c_int = 22;

const SDL_GL_CONTEXT_PROFILE_CORE: c_int = 1;
const SDL_GL_CONTEXT_PROFILE_COMPATIBILITY: c_int = 2;
const SDL_GL_CONTEXT_PROFILE_ES: c_int = 4;

const AUDIO_S16SYS: u16 = 0x8010;

const SDL_QUIT: u32 = 0x100;
const SDL_KEYDOWN: u32 = 0x300;
const SDL_KEYUP: u32 = 0x301;
const SDL_MOUSEMOTION: u32 = 0x400;
const SDL_MOUSEBUTTONDOWN: u32 = 0x401;
const SDL_MOUSEBUTTONUP: u32 = 0x402;
const SDL_CONTROLLERDEVICEADDED: u32 = 0x653;
const SDL_CONTROLLERDEVICEREMOVED: u32 = 0x654;

const SDL_SCANCODE_A: u32 = 4;
const SDL_SCANCODE_D: u32 = 7;
const SDL_SCANCODE_E: u32 = 8;
const SDL_SCANCODE_I: u32 = 12;
const SDL_SCANCODE_J: u32 = 13;
const SDL_SCANCODE_K: u32 = 14;
const SDL_SCANCODE_P: u32 = 19;
const SDL_SCANCODE_Q: u32 = 20;
const SDL_SCANCODE_S: u32 = 22;
const SDL_SCANCODE_U: u32 = 24;
const SDL_SCANCODE_W: u32 = 26;
const SDL_SCANCODE_X: u32 = 27;
const SDL_SCANCODE_Z: u32 = 29;
const SDL_SCANCODE_1: u32 = 30;
const SDL_SCANCODE_3: u32 = 32;
const SDL_SCANCODE_RETURN: u32 = 40;
const SDL_SCANCODE_ESCAPE: u32 = 41;
const SDL_SCANCODE_BACKSPACE: u32 = 42;
const SDL_SCANCODE_F5: u32 = 62;
const SDL_SCANCODE_F7: u32 = 64;
const SDL_SCANCODE_F11: u32 = 68;
const SDL_SCANCODE_RIGHT: u32 = 79;
const SDL_SCANCODE_LEFT: u32 = 80;
const SDL_SCANCODE_DOWN: u32 = 81;
const SDL_SCANCODE_UP: u32 = 82;
const SDL_SCANCODE_RSHIFT: u32 = 229;

// SDL_GameControllerButton
const SDL_CONTROLLER_BUTTON_A: c_int = 0;
const SDL_CONTROLLER_BUTTON_B: c_int = 1;
const SDL_CONTROLLER_BUTTON_X: c_int = 2;
const SDL_CONTROLLER_BUTTON_Y: c_int = 3;
const SDL_CONTROLLER_BUTTON_BACK: c_int = 4;
const SDL_CONTROLLER_BUTTON_START: c_int = 6;
const SDL_CONTROLLER_BUTTON_LEFTSTICK: c_int = 7;
const SDL_CONTROLLER_BUTTON_RIGHTSTICK: c_int = 8;
const SDL_CONTROLLER_BUTTON_LEFTSHOULDER: c_int = 9;
const SDL_CONTROLLER_BUTTON_RIGHTSHOULDER: c_int = 10;
const SDL_CONTROLLER_BUTTON_DPAD_UP: c_int = 11;
const SDL_CONTROLLER_BUTTON_DPAD_DOWN: c_int = 12;
const SDL_CONTROLLER_BUTTON_DPAD_LEFT: c_int = 13;
const SDL_CONTROLLER_BUTTON_DPAD_RIGHT: c_int = 14;

// SDL_GameControllerAxis
const SDL_CONTROLLER_AXIS_LEFTX: c_int = 0;
const SDL_CONTROLLER_AXIS_LEFTY: c_int = 1;
const SDL_CONTROLLER_AXIS_RIGHTX: c_int = 2;
const SDL_CONTROLLER_AXIS_RIGHTY: c_int = 3;
const SDL_CONTROLLER_AXIS_TRIGGERLEFT: c_int = 4;
const SDL_CONTROLLER_AXIS_TRIGGERRIGHT: c_int = 5;

#[repr(C)]
#[derive(Clone, Copy)]
struct SdlEvent {
    ev_type: u32,
    padding: [u8; 52],
}

impl Default for SdlEvent {
    fn default() -> Self {
        Self {
            ev_type: 0,
            padding: [0; 52],
        }
    }
}

impl SdlEvent {
    fn read_u32(&self, offset: usize) -> u32 {
        let base = offset.saturating_sub(4);
        u32::from_ne_bytes([
            self.padding[base],
            self.padding[base + 1],
            self.padding[base + 2],
            self.padding[base + 3],
        ])
    }
    fn read_i32(&self, offset: usize) -> i32 {
        self.read_u32(offset) as i32
    }
    fn read_u16(&self, offset: usize) -> u16 {
        let base = offset.saturating_sub(4);
        u16::from_ne_bytes([self.padding[base], self.padding[base + 1]])
    }
    fn read_u8(&self, offset: usize) -> u8 {
        self.padding[offset.saturating_sub(4)]
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SdlAudioSpec {
    freq: c_int,
    format: u16,
    channels: u8,
    silence: u8,
    samples: u16,
    padding: u16,
    size: u32,
    callback: *const c_void,
    userdata: *mut c_void,
}

// ============================================================================
// Constantes OpenGL
// ============================================================================

const GL_COLOR_BUFFER_BIT: u32 = 0x0000_4000;
const GL_TEXTURE_2D: u32 = 0x0DE1;
const GL_RGBA: u32 = 0x1908;
const GL_BGRA: u32 = 0x80E1;
const GL_RGB: u32 = 0x1907;
const GL_RGBA8: u32 = 0x8058;
const GL_UNSIGNED_BYTE: u32 = 0x1401;
const GL_UNSIGNED_SHORT_5_6_5: u32 = 0x8363;
const GL_UNSIGNED_SHORT_1_5_5_5_REV: u32 = 0x8366;
const GL_UNSIGNED_INT_8_8_8_8_REV: u32 = 0x8367;
const GL_TEXTURE_MIN_FILTER: u32 = 0x2801;
const GL_TEXTURE_MAG_FILTER: u32 = 0x2800;
const GL_LINEAR: u32 = 0x2601;
const GL_FRAMEBUFFER: u32 = 0x8D40;
const GL_READ_FRAMEBUFFER: u32 = 0x8CA8;
const GL_DRAW_FRAMEBUFFER: u32 = 0x8CA9;
const GL_RENDERBUFFER: u32 = 0x8D41;
const GL_COLOR_ATTACHMENT0: u32 = 0x8CE0;
const GL_DEPTH_STENCIL_ATTACHMENT: u32 = 0x821A;
const GL_DEPTH24_STENCIL8: u32 = 0x88F0;
const GL_SCISSOR_TEST: u32 = 0x0C11;
const GL_UNPACK_ROW_LENGTH: u32 = 0x0CF2;
const GL_UNPACK_ALIGNMENT: u32 = 0x0CF5;
const GL_PACK_ALIGNMENT: u32 = 0x0D05;
const GL_FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
const GL_PIXEL_PACK_BUFFER: u32 = 0x88EB;
const GL_STREAM_READ: u32 = 0x88E1;
const GL_MAP_READ_BIT: u32 = 0x0001;

// ============================================================================
// Wrappers dinámicos de SDL2 y OpenGL
// ============================================================================

struct SdlApi {
    _lib: Library,
    init: unsafe extern "C" fn(u32) -> c_int,
    quit: unsafe extern "C" fn(),
    get_error: unsafe extern "C" fn() -> *const c_char,
    create_window: unsafe extern "C" fn(*const c_char, c_int, c_int, c_int, c_int, u32) -> *mut c_void,
    destroy_window: unsafe extern "C" fn(*mut c_void),
    set_window_fullscreen: unsafe extern "C" fn(*mut c_void, u32) -> c_int,
    gl_set_attribute: unsafe extern "C" fn(c_int, c_int) -> c_int,
    gl_create_context: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    gl_delete_context: unsafe extern "C" fn(*mut c_void),
    gl_make_current: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    gl_set_swap_interval: unsafe extern "C" fn(c_int) -> c_int,
    gl_swap_window: unsafe extern "C" fn(*mut c_void),
    gl_get_proc_address: unsafe extern "C" fn(*const c_char) -> *const c_void,
    gl_get_drawable_size: unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int),
    poll_event: unsafe extern "C" fn(*mut SdlEvent) -> c_int,
    open_audio_device: unsafe extern "C" fn(*const c_char, c_int, *const SdlAudioSpec, *mut SdlAudioSpec, c_int) -> u32,
    close_audio_device: unsafe extern "C" fn(u32),
    pause_audio_device: unsafe extern "C" fn(u32, c_int),
    queue_audio: unsafe extern "C" fn(u32, *const c_void, u32) -> c_int,
    get_queued_audio_size: unsafe extern "C" fn(u32) -> u32,
    clear_queued_audio: unsafe extern "C" fn(u32),
    num_joysticks: unsafe extern "C" fn() -> c_int,
    is_game_controller: unsafe extern "C" fn(c_int) -> c_int,
    game_controller_open: unsafe extern "C" fn(c_int) -> *mut c_void,
    game_controller_close: unsafe extern "C" fn(*mut c_void),
    game_controller_get_button: unsafe extern "C" fn(*mut c_void, c_int) -> u8,
    game_controller_get_axis: unsafe extern "C" fn(*mut c_void, c_int) -> i16,
}

impl SdlApi {
    unsafe fn load() -> Result<Self> {
        let lib = Library::new("libSDL2-2.0.so.0")
            .or_else(|_| Library::new("libSDL2.so"))
            .map_err(|e| anyhow!("No se pudo cargar libSDL2-2.0.so.0: {e}"))?;

        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                let s: Symbol<$ty> = lib
                    .get($name)
                    .map_err(|e| anyhow!("Símbolo SDL2 faltante {:?}: {e}", $name))?;
                *s
            }};
        }

        Ok(Self {
            init: sym!(b"SDL_Init\0", unsafe extern "C" fn(u32) -> c_int),
            quit: sym!(b"SDL_Quit\0", unsafe extern "C" fn()),
            get_error: sym!(b"SDL_GetError\0", unsafe extern "C" fn() -> *const c_char),
            create_window: sym!(b"SDL_CreateWindow\0", unsafe extern "C" fn(*const c_char, c_int, c_int, c_int, c_int, u32) -> *mut c_void),
            destroy_window: sym!(b"SDL_DestroyWindow\0", unsafe extern "C" fn(*mut c_void)),
            set_window_fullscreen: sym!(b"SDL_SetWindowFullscreen\0", unsafe extern "C" fn(*mut c_void, u32) -> c_int),
            gl_set_attribute: sym!(b"SDL_GL_SetAttribute\0", unsafe extern "C" fn(c_int, c_int) -> c_int),
            gl_create_context: sym!(b"SDL_GL_CreateContext\0", unsafe extern "C" fn(*mut c_void) -> *mut c_void),
            gl_delete_context: sym!(b"SDL_GL_DeleteContext\0", unsafe extern "C" fn(*mut c_void)),
            gl_make_current: sym!(b"SDL_GL_MakeCurrent\0", unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int),
            gl_set_swap_interval: sym!(b"SDL_GL_SetSwapInterval\0", unsafe extern "C" fn(c_int) -> c_int),
            gl_swap_window: sym!(b"SDL_GL_SwapWindow\0", unsafe extern "C" fn(*mut c_void)),
            gl_get_proc_address: sym!(b"SDL_GL_GetProcAddress\0", unsafe extern "C" fn(*const c_char) -> *const c_void),
            gl_get_drawable_size: sym!(b"SDL_GL_GetDrawableSize\0", unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int)),
            poll_event: sym!(b"SDL_PollEvent\0", unsafe extern "C" fn(*mut SdlEvent) -> c_int),
            open_audio_device: sym!(b"SDL_OpenAudioDevice\0", unsafe extern "C" fn(*const c_char, c_int, *const SdlAudioSpec, *mut SdlAudioSpec, c_int) -> u32),
            close_audio_device: sym!(b"SDL_CloseAudioDevice\0", unsafe extern "C" fn(u32)),
            pause_audio_device: sym!(b"SDL_PauseAudioDevice\0", unsafe extern "C" fn(u32, c_int)),
            queue_audio: sym!(b"SDL_QueueAudio\0", unsafe extern "C" fn(u32, *const c_void, u32) -> c_int),
            get_queued_audio_size: sym!(b"SDL_GetQueuedAudioSize\0", unsafe extern "C" fn(u32) -> u32),
            clear_queued_audio: sym!(b"SDL_ClearQueuedAudio\0", unsafe extern "C" fn(u32)),
            num_joysticks: sym!(b"SDL_NumJoysticks\0", unsafe extern "C" fn() -> c_int),
            is_game_controller: sym!(b"SDL_IsGameController\0", unsafe extern "C" fn(c_int) -> c_int),
            game_controller_open: sym!(b"SDL_GameControllerOpen\0", unsafe extern "C" fn(c_int) -> *mut c_void),
            game_controller_close: sym!(b"SDL_GameControllerClose\0", unsafe extern "C" fn(*mut c_void)),
            game_controller_get_button: sym!(b"SDL_GameControllerGetButton\0", unsafe extern "C" fn(*mut c_void, c_int) -> u8),
            game_controller_get_axis: sym!(b"SDL_GameControllerGetAxis\0", unsafe extern "C" fn(*mut c_void, c_int) -> i16),
            _lib: lib,
        })
    }

    unsafe fn last_error(&self) -> String {
        let p = (self.get_error)();
        if p.is_null() {
            "error SDL desconocido".to_string()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }
}

struct GlApi {
    gen_framebuffers: unsafe extern "C" fn(c_int, *mut u32),
    delete_framebuffers: unsafe extern "C" fn(c_int, *const u32),
    bind_framebuffer: unsafe extern "C" fn(u32, u32),
    framebuffer_texture_2d: unsafe extern "C" fn(u32, u32, u32, u32, c_int),
    gen_renderbuffers: unsafe extern "C" fn(c_int, *mut u32),
    delete_renderbuffers: unsafe extern "C" fn(c_int, *const u32),
    bind_renderbuffer: unsafe extern "C" fn(u32, u32),
    renderbuffer_storage: unsafe extern "C" fn(u32, u32, c_int, c_int),
    framebuffer_renderbuffer: unsafe extern "C" fn(u32, u32, u32, u32),
    check_framebuffer_status: unsafe extern "C" fn(u32) -> u32,
    blit_framebuffer: unsafe extern "C" fn(c_int, c_int, c_int, c_int, c_int, c_int, c_int, c_int, u32, u32),
    gen_textures: unsafe extern "C" fn(c_int, *mut u32),
    delete_textures: unsafe extern "C" fn(c_int, *const u32),
    bind_texture: unsafe extern "C" fn(u32, u32),
    tex_image_2d: unsafe extern "C" fn(u32, c_int, c_int, c_int, c_int, c_int, u32, u32, *const c_void),
    tex_sub_image_2d: unsafe extern "C" fn(u32, c_int, c_int, c_int, c_int, c_int, u32, u32, *const c_void),
    tex_parameter_i: unsafe extern "C" fn(u32, u32, c_int),
    viewport: unsafe extern "C" fn(c_int, c_int, c_int, c_int),
    clear_color: unsafe extern "C" fn(f32, f32, f32, f32),
    clear: unsafe extern "C" fn(u32),
    disable: unsafe extern "C" fn(u32),
    pixel_store_i: unsafe extern "C" fn(u32, c_int),
    read_pixels: unsafe extern "C" fn(c_int, c_int, c_int, c_int, u32, u32, *mut c_void),
    finish: unsafe extern "C" fn(),
    // Opcionales para PBO asíncrono (evitan stall GPU en glReadPixels cada frame)
    gen_buffers: Option<unsafe extern "C" fn(c_int, *mut u32)>,
    delete_buffers: Option<unsafe extern "C" fn(c_int, *const u32)>,
    bind_buffer: Option<unsafe extern "C" fn(u32, u32)>,
    buffer_data: Option<unsafe extern "C" fn(u32, isize, *const c_void, u32)>,
    map_buffer_range: Option<unsafe extern "C" fn(u32, isize, isize, u32) -> *mut c_void>,
    unmap_buffer: Option<unsafe extern "C" fn(u32) -> u8>,
}

impl GlApi {
    unsafe fn load(sdl: &SdlApi) -> Result<Self> {
        let load_fn = |name: &[u8]| -> Result<*const c_void> {
            let p = (sdl.gl_get_proc_address)(name.as_ptr() as *const c_char);
            if p.is_null() {
                Err(anyhow!(
                    "Símbolo OpenGL no disponible: {}",
                    String::from_utf8_lossy(name)
                ))
            } else {
                Ok(p)
            }
        };
        let load_opt = |name: &[u8]| -> Option<*const c_void> {
            let p = (sdl.gl_get_proc_address)(name.as_ptr() as *const c_char);
            if p.is_null() { None } else { Some(p) }
        };

        Ok(Self {
            gen_framebuffers: std::mem::transmute(load_fn(b"glGenFramebuffers\0")?),
            delete_framebuffers: std::mem::transmute(load_fn(b"glDeleteFramebuffers\0")?),
            bind_framebuffer: std::mem::transmute(load_fn(b"glBindFramebuffer\0")?),
            framebuffer_texture_2d: std::mem::transmute(load_fn(b"glFramebufferTexture2D\0")?),
            gen_renderbuffers: std::mem::transmute(load_fn(b"glGenRenderbuffers\0")?),
            delete_renderbuffers: std::mem::transmute(load_fn(b"glDeleteRenderbuffers\0")?),
            bind_renderbuffer: std::mem::transmute(load_fn(b"glBindRenderbuffer\0")?),
            renderbuffer_storage: std::mem::transmute(load_fn(b"glRenderbufferStorage\0")?),
            framebuffer_renderbuffer: std::mem::transmute(load_fn(b"glFramebufferRenderbuffer\0")?),
            check_framebuffer_status: std::mem::transmute(load_fn(b"glCheckFramebufferStatus\0")?),
            blit_framebuffer: std::mem::transmute(load_fn(b"glBlitFramebuffer\0")?),
            gen_textures: std::mem::transmute(load_fn(b"glGenTextures\0")?),
            delete_textures: std::mem::transmute(load_fn(b"glDeleteTextures\0")?),
            bind_texture: std::mem::transmute(load_fn(b"glBindTexture\0")?),
            tex_image_2d: std::mem::transmute(load_fn(b"glTexImage2D\0")?),
            tex_sub_image_2d: std::mem::transmute(load_fn(b"glTexSubImage2D\0")?),
            tex_parameter_i: std::mem::transmute(load_fn(b"glTexParameteri\0")?),
            viewport: std::mem::transmute(load_fn(b"glViewport\0")?),
            clear_color: std::mem::transmute(load_fn(b"glClearColor\0")?),
            clear: std::mem::transmute(load_fn(b"glClear\0")?),
            disable: std::mem::transmute(load_fn(b"glDisable\0")?),
            pixel_store_i: std::mem::transmute(load_fn(b"glPixelStorei\0")?),
            read_pixels: std::mem::transmute(load_fn(b"glReadPixels\0")?),
            finish: std::mem::transmute(load_fn(b"glFinish\0")?),
            gen_buffers: load_opt(b"glGenBuffers\0").map(|p| std::mem::transmute(p)),
            delete_buffers: load_opt(b"glDeleteBuffers\0").map(|p| std::mem::transmute(p)),
            bind_buffer: load_opt(b"glBindBuffer\0").map(|p| std::mem::transmute(p)),
            buffer_data: load_opt(b"glBufferData\0").map(|p| std::mem::transmute(p)),
            map_buffer_range: load_opt(b"glMapBufferRange\0").map(|p| std::mem::transmute(p)),
            unmap_buffer: load_opt(b"glUnmapBuffer\0").map(|p| std::mem::transmute(p)),
        })
    }

    fn supports_pbo(&self) -> bool {
        self.gen_buffers.is_some()
            && self.delete_buffers.is_some()
            && self.bind_buffer.is_some()
            && self.buffer_data.is_some()
            && self.map_buffer_range.is_some()
            && self.unmap_buffer.is_some()
    }
}

/// Doble buffer PBO (GL_PIXEL_PACK_BUFFER) para lectura DMA asíncrona sin frenar la GPU.
#[derive(Default)]
struct PboReadback {
    pbos: [u32; 2],
    byte_len: usize,
    meta: [(u32, u32, u32, u32); 2],
    ready: [bool; 2],
    write_idx: usize,
}

impl PboReadback {
    unsafe fn ensure_allocated(&mut self, gl: &GlApi, byte_len: usize) -> bool {
        if !gl.supports_pbo() || byte_len == 0 {
            return false;
        }
        let gen = gl.gen_buffers.unwrap();
        let bind = gl.bind_buffer.unwrap();
        let data = gl.buffer_data.unwrap();
        if self.pbos[0] == 0 {
            gen(2, self.pbos.as_mut_ptr());
        }
        if self.byte_len != byte_len {
            for &id in &self.pbos {
                bind(GL_PIXEL_PACK_BUFFER, id);
                data(GL_PIXEL_PACK_BUFFER, byte_len as isize, ptr::null(), GL_STREAM_READ);
            }
            bind(GL_PIXEL_PACK_BUFFER, 0);
            self.byte_len = byte_len;
            self.ready = [false; 2];
            self.write_idx = 0;
        }
        self.pbos[0] != 0 && self.pbos[1] != 0
    }

    unsafe fn destroy(&mut self, gl: &GlApi) {
        if self.pbos[0] != 0 {
            if let Some(del) = gl.delete_buffers {
                del(2, self.pbos.as_ptr());
            }
            self.pbos = [0, 0];
            self.byte_len = 0;
            self.ready = [false; 2];
        }
    }
}

// ============================================================================
// Estado global del runner Libretro (accedido desde callbacks extern "C")
// ============================================================================

struct Framebuffer {
    fbo: u32,
    tex: u32,
    rbo: u32,
    width: u32,
    height: u32,
    has_depth_stencil: bool,
}

impl Framebuffer {
    unsafe fn create(gl: &GlApi, width: u32, height: u32, depth_stencil: bool) -> Result<Self> {
        let w = width.max(64);
        let h = height.max(64);
        let mut fbo = 0u32;
        let mut tex = 0u32;
        let mut rbo = 0u32;

        (gl.gen_framebuffers)(1, &mut fbo);
        (gl.bind_framebuffer)(GL_FRAMEBUFFER, fbo);

        (gl.gen_textures)(1, &mut tex);
        (gl.bind_texture)(GL_TEXTURE_2D, tex);
        (gl.tex_image_2d)(
            GL_TEXTURE_2D,
            0,
            GL_RGBA8 as c_int,
            w as c_int,
            h as c_int,
            0,
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            ptr::null(),
        );
        (gl.tex_parameter_i)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR as c_int);
        (gl.tex_parameter_i)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR as c_int);
        (gl.framebuffer_texture_2d)(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, tex, 0);

        if depth_stencil {
            (gl.gen_renderbuffers)(1, &mut rbo);
            (gl.bind_renderbuffer)(GL_RENDERBUFFER, rbo);
            (gl.renderbuffer_storage)(GL_RENDERBUFFER, GL_DEPTH24_STENCIL8, w as c_int, h as c_int);
            (gl.framebuffer_renderbuffer)(GL_FRAMEBUFFER, GL_DEPTH_STENCIL_ATTACHMENT, GL_RENDERBUFFER, rbo);
        }

        let status = (gl.check_framebuffer_status)(GL_FRAMEBUFFER);
        (gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
        if status != GL_FRAMEBUFFER_COMPLETE {
            return Err(anyhow!("FBO OpenGL incompleto: 0x{status:x}"));
        }

        Ok(Self {
            fbo,
            tex,
            rbo,
            width: w,
            height: h,
            has_depth_stencil: depth_stencil,
        })
    }

    unsafe fn ensure_size(&mut self, gl: &GlApi, width: u32, height: u32) {
        if width <= self.width && height <= self.height {
            return;
        }
        let new_w = width.max(self.width);
        let new_h = height.max(self.height);
        (gl.bind_texture)(GL_TEXTURE_2D, self.tex);
        (gl.tex_image_2d)(
            GL_TEXTURE_2D,
            0,
            GL_RGBA8 as c_int,
            new_w as c_int,
            new_h as c_int,
            0,
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            ptr::null(),
        );
        if self.has_depth_stencil && self.rbo != 0 {
            (gl.bind_renderbuffer)(GL_RENDERBUFFER, self.rbo);
            (gl.renderbuffer_storage)(GL_RENDERBUFFER, GL_DEPTH24_STENCIL8, new_w as c_int, new_h as c_int);
        }
        self.width = new_w;
        self.height = new_h;
    }

    unsafe fn destroy(&mut self, gl: &GlApi) {
        if self.rbo != 0 {
            (gl.delete_renderbuffers)(1, &self.rbo);
            self.rbo = 0;
        }
        if self.tex != 0 {
            (gl.delete_textures)(1, &self.tex);
            self.tex = 0;
        }
        if self.fbo != 0 {
            (gl.delete_framebuffers)(1, &self.fbo);
            self.fbo = 0;
        }
    }
}

struct InputState {
    keys: [bool; 512],
    mouse_x: i32,
    mouse_y: i32,
    mouse_down: bool,
    viewport: (i32, i32, i32, i32), // x0, y0, x1, y1 in window coords
    remote_ptr_active: bool,
    remote_ptr_x: i16,
    remote_ptr_y: i16,
    remote_ptr_down: bool,
    joypad_mask: u16,
    analog_lx: i16,
    analog_ly: i16,
    analog_rx: i16,
    analog_ry: i16,
    trigger_l2: i16,
    trigger_r2: i16,
}

impl Default for InputState {
    fn default() -> Self {
        Self {
            keys: [false; 512],
            mouse_x: 0,
            mouse_y: 0,
            mouse_down: false,
            viewport: (0, 0, 1280, 720),
            remote_ptr_active: false,
            remote_ptr_x: 0,
            remote_ptr_y: 0,
            remote_ptr_down: false,
            joypad_mask: 0,
            analog_lx: 0,
            analog_ly: 0,
            analog_rx: 0,
            analog_ry: 0,
            trigger_l2: 0,
            trigger_r2: 0,
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct RemoteInputState {
    joypad_mask: u16,
    analog_lx: i16,
    analog_ly: i16,
    analog_rx: i16,
    analog_ry: i16,
    trigger_l2: i16,
    trigger_r2: i16,
    ptr_x: i16,
    ptr_y: i16,
    ptr_down: bool,
    has_ptr: bool,
}

/// Frame RGBA enviado desde el motor Libretro GL oculto hacia el `<canvas>` de ROMVault.
/// Almacena en `wire` el paquete contiguo `[16-byte header | RGBA]` para enviarlo en 1 sola escritura TCP.
#[derive(Debug, Clone, Default)]
pub struct NativeFramePacket {
    pub seq: u64,
    pub width: u32,
    pub height: u32,
    pub aspect_x1000: u32,
    /// bit 0 = flip_y (origen OpenGL bottom-left)
    pub flags: u32,
    /// `[width:4, height:4, aspect:4, flags:4, rgba:width*height*4]`
    pub wire: Vec<u8>,
}

impl NativeFramePacket {
    pub fn rgba(&self) -> &[u8] {
        if self.wire.len() > 16 {
            &self.wire[16..]
        } else {
            &[]
        }
    }
}

/// Hub compartido entre el proceso hijo `--internal-player` y el `PlayerServer` HTTP (`/native/stream`).
pub struct NativeFrameHub {
    tx: watch::Sender<Arc<NativeFramePacket>>,
}

impl NativeFrameHub {
    fn new() -> Self {
        let (tx, _) = watch::channel(Arc::new(NativeFramePacket::default()));
        Self { tx }
    }

    pub fn subscribe(&self) -> watch::Receiver<Arc<NativeFramePacket>> {
        self.tx.subscribe()
    }

    pub fn reset(&self) {
        let _ = self.tx.send(Arc::new(NativeFramePacket::default()));
    }

    /// Abre un socket local temporal en `127.0.0.1:0` para recibir frames RGBA del proceso hijo.
    /// Incluye timeout de aceptación (15 s) para no filtrar hilos huérfanos si el hijo falla al arrancar.
    pub fn start_ingest_listener(self: &Arc<Self>) -> Result<u16> {
        let listener = StdTcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let _ = listener.set_nonblocking(true);
        let hub = Arc::clone(self);
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(15);
            let mut stream = loop {
                match listener.accept() {
                    Ok((s, _)) => break s,
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        if Instant::now() >= deadline {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => return,
                }
            };
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_nodelay(true);
            let mut hdr = [0u8; 16];
            let mut seq = 0u64;
            loop {
                if stream.read_exact(&mut hdr).is_err() {
                    break;
                }
                let width = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
                let height = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
                let aspect_x1000 = u32::from_le_bytes([hdr[8], hdr[9], hdr[10], hdr[11]]);
                let flags = u32::from_le_bytes([hdr[12], hdr[13], hdr[14], hdr[15]]);
                let bpp: usize = if (flags & 2) != 0 { 2 } else { 4 };
                let byte_len = (width as usize)
                    .saturating_mul(height as usize)
                    .saturating_mul(bpp);
                if byte_len == 0 || byte_len > 16 * 1024 * 1024 {
                    break;
                }
                let total_len = 16 + byte_len;
                let mut wire = Vec::with_capacity(total_len);
                wire.extend_from_slice(&hdr);
                // Redimensionar para lectura directa sobre el buffer contiguo
                wire.resize(total_len, 0);
                if stream.read_exact(&mut wire[16..]).is_err() {
                    break;
                }
                seq += 1;
                let _ = hub.tx.send(Arc::new(NativeFramePacket {
                    seq,
                    width,
                    height,
                    aspect_x1000,
                    flags,
                    wire,
                }));
            }
        });
        Ok(port)
    }
}

static NATIVE_FRAME_HUB: OnceLock<Arc<NativeFrameHub>> = OnceLock::new();

pub fn native_frame_hub() -> Arc<NativeFrameHub> {
    Arc::clone(NATIVE_FRAME_HUB.get_or_init(|| Arc::new(NativeFrameHub::new())))
}

struct RunnerGlobals {
    system_dir: CString,
    save_dir: CString,
    core_path_c: CString,
    username_c: CString,
    options: HashMap<String, CString>,
    pixel_format: u32,
    hw_render: RetroHwRenderCallback,
    hw_enabled: bool,
    embedded: bool,
    frame_tx: Option<mpsc::SyncSender<Vec<u8>>>,
    frame_recycle_rx: Option<mpsc::Receiver<Vec<u8>>>,
    frame_writer_busy: Arc<AtomicBool>,
    pbo: PboReadback,
    av_info: RetroSystemAvInfo,
    shutdown_requested: bool,
    sdl: *const SdlApi,
    gl: *const GlApi,
    window: *mut c_void,
    audio_dev: u32,
    audio_sample_rate: u32,
    audio_volume: Arc<AtomicU8>,
    audio_scratch: Vec<i16>,
    force_widescreen: bool,
    hw_fb: Option<Framebuffer>,
    sw_fb: Option<Framebuffer>,
    stream_fb: Option<Framebuffer>,
    input: InputState,
    video_frames: u64,
    audio_frames: u64,
    last_frame_w: u32,
    last_frame_h: u32,
    disk_control: Option<RetroDiskControlCallback>,
}

static mut GLOBAL: *mut RunnerGlobals = ptr::null_mut();

unsafe extern "C" fn cb_rumble(_port: c_uint, _effect: c_uint, _strength: u16) -> bool {
    true
}

unsafe extern "C" fn cb_log(level: c_uint, fmt: *const c_char) {
    if fmt.is_null() {
        return;
    }
    // En x86_64 SysV ABI el llamador limpia la pila; leer solo la cadena de formato evita UB de varargs
    if level >= 2 {
        let s = CStr::from_ptr(fmt).to_string_lossy();
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            eprintln!("[Libretro L{level}] {trimmed}");
        }
    }
}

unsafe extern "C" fn cb_hw_get_current_framebuffer() -> usize {
    if GLOBAL.is_null() {
        return 0;
    }
    let g = &*GLOBAL;
    g.hw_fb.as_ref().map(|f| f.fbo as usize).unwrap_or(0)
}

unsafe extern "C" fn cb_hw_get_proc_address(sym: *const c_char) -> RetroProcAddress {
    if GLOBAL.is_null() || sym.is_null() {
        return None;
    }
    let g = &*GLOBAL;
    if g.sdl.is_null() {
        return None;
    }
    let ptr = ((*g.sdl).gl_get_proc_address)(sym);
    if ptr.is_null() {
        None
    } else {
        Some(std::mem::transmute::<*const c_void, unsafe extern "C" fn()>(ptr))
    }
}

unsafe extern "C" fn cb_environment(cmd: c_uint, data: *mut c_void) -> bool {
    if GLOBAL.is_null() {
        return false;
    }
    let g = &mut *GLOBAL;
    let base_cmd = cmd & !RETRO_ENVIRONMENT_EXPERIMENTAL;

    match base_cmd {
        RETRO_ENVIRONMENT_SET_ROTATION => true,
        RETRO_ENVIRONMENT_GET_OVERSCAN => {
            if !data.is_null() {
                *(data as *mut bool) = false;
            }
            true
        }
        RETRO_ENVIRONMENT_GET_CAN_DUPE => {
            if !data.is_null() {
                *(data as *mut bool) = true;
            }
            true
        }
        RETRO_ENVIRONMENT_SET_MESSAGE => {
            if !data.is_null() {
                let m = &*(data as *const RetroMessage);
                if !m.msg.is_null() {
                    let s = CStr::from_ptr(m.msg).to_string_lossy();
                    emit_json_event("core_msg", &s);
                }
            }
            true
        }
        RETRO_ENVIRONMENT_SHUTDOWN => {
            g.shutdown_requested = true;
            true
        }
        RETRO_ENVIRONMENT_SET_PERFORMANCE_LEVEL => true,
        RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY | RETRO_ENVIRONMENT_GET_CORE_ASSETS_DIRECTORY => {
            if !data.is_null() {
                *(data as *mut *const c_char) = g.system_dir.as_ptr();
            }
            true
        }
        RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY => {
            if !data.is_null() {
                *(data as *mut *const c_char) = g.save_dir.as_ptr();
            }
            true
        }
        RETRO_ENVIRONMENT_GET_LIBRETRO_PATH => {
            if !data.is_null() {
                *(data as *mut *const c_char) = g.core_path_c.as_ptr();
            }
            true
        }
        RETRO_ENVIRONMENT_GET_USERNAME => {
            if !data.is_null() {
                *(data as *mut *const c_char) = g.username_c.as_ptr();
            }
            true
        }
        RETRO_ENVIRONMENT_GET_LANGUAGE => {
            if !data.is_null() {
                *(data as *mut u32) = RETRO_LANGUAGE_SPANISH;
            }
            true
        }
        RETRO_ENVIRONMENT_SET_PIXEL_FORMAT => {
            if !data.is_null() {
                let fmt = *(data as *const u32);
                if fmt <= RETRO_PIXEL_FORMAT_RGB565 {
                    g.pixel_format = fmt;
                    return true;
                }
            }
            false
        }
        RETRO_ENVIRONMENT_SET_INPUT_DESCRIPTORS
        | RETRO_ENVIRONMENT_SET_KEYBOARD_CALLBACK
        | RETRO_ENVIRONMENT_SET_SUPPORT_NO_GAME
        | RETRO_ENVIRONMENT_SET_CONTROLLER_INFO
        | RETRO_ENVIRONMENT_SET_MEMORY_MAPS
        | RETRO_ENVIRONMENT_SET_FRAME_TIME_CALLBACK
        | RETRO_ENVIRONMENT_SET_AUDIO_CALLBACK => true,
        RETRO_ENVIRONMENT_GET_DISK_CONTROL_INTERFACE_VERSION => {
            if !data.is_null() {
                *(data as *mut c_uint) = 1;
            }
            true
        }
        RETRO_ENVIRONMENT_SET_DISK_CONTROL_INTERFACE => {
            if data.is_null() {
                g.disk_control = None;
            } else {
                g.disk_control = Some(*(data as *const RetroDiskControlCallback));
            }
            true
        }
        RETRO_ENVIRONMENT_SET_DISK_CONTROL_INTERFACE_EXT => {
            if data.is_null() {
                g.disk_control = None;
            } else {
                let ext = *(data as *const RetroDiskControlExtCallback);
                g.disk_control = Some(RetroDiskControlCallback {
                    set_eject_state: ext.set_eject_state,
                    get_eject_state: ext.get_eject_state,
                    get_image_index: ext.get_image_index,
                    set_image_index: ext.set_image_index,
                    get_num_images: ext.get_num_images,
                    replace_image_index: ext.replace_image_index,
                    add_image_index: ext.add_image_index,
                });
            }
            true
        }
        RETRO_ENVIRONMENT_GET_RUMBLE_INTERFACE => {
            if !data.is_null() {
                let iface = &mut *(data as *mut RetroRumbleInterface);
                iface.set_rumble_state = Some(cb_rumble);
            }
            true
        }
        RETRO_ENVIRONMENT_GET_INPUT_DEVICE_CAPABILITIES => {
            if !data.is_null() {
                *(data as *mut u64) = (1 << RETRO_DEVICE_JOYPAD)
                    | (1 << RETRO_DEVICE_ANALOG)
                    | (1 << RETRO_DEVICE_POINTER)
                    | (1 << RETRO_DEVICE_MOUSE);
            }
            true
        }
        RETRO_ENVIRONMENT_GET_INPUT_BITMASKS => true,
        RETRO_ENVIRONMENT_GET_AUDIO_VIDEO_ENABLE => {
            if !data.is_null() {
                *(data as *mut c_int) = 3; // video | audio
            }
            true
        }
        RETRO_ENVIRONMENT_GET_LOG_INTERFACE => {
            if !data.is_null() {
                let iface = &mut *(data as *mut RetroLogCallback);
                iface.log = Some(cb_log);
            }
            true
        }
        RETRO_ENVIRONMENT_GET_CORE_OPTIONS_VERSION => {
            if !data.is_null() {
                *(data as *mut u32) = 0; // fuerza el API v0 SET_VARIABLES/GET_VARIABLE universal
            }
            true
        }
        RETRO_ENVIRONMENT_SET_VARIABLES => {
            if !data.is_null() {
                let mut ptr_var = data as *const RetroVariable;
                while !(*ptr_var).key.is_null() {
                    let key = CStr::from_ptr((*ptr_var).key).to_string_lossy().into_owned();
                    if !g.options.contains_key(&key) && !(*ptr_var).value.is_null() {
                        let desc = CStr::from_ptr((*ptr_var).value).to_string_lossy();
                        // Formato Libretro: "Descripción; opcion_defecto|opcion2|opcion3"
                        if let Some((_, rhs)) = desc.split_once(';') {
                            let default_val = rhs
                                .trim()
                                .split('|')
                                .next()
                                .unwrap_or("")
                                .trim();
                            if let Ok(cs) = CString::new(default_val) {
                                g.options.insert(key, cs);
                            }
                        }
                    }
                    ptr_var = ptr_var.add(1);
                }
            }
            true
        }
        RETRO_ENVIRONMENT_GET_VARIABLE => {
            if !data.is_null() {
                let var = &mut *(data as *mut RetroVariable);
                if !var.key.is_null() {
                    let key = CStr::from_ptr(var.key).to_string_lossy();
                    if let Some(val) = g.options.get(key.as_ref()) {
                        var.value = val.as_ptr();
                        return true;
                    }
                }
                var.value = ptr::null();
            }
            false
        }
        RETRO_ENVIRONMENT_SET_VARIABLE => {
            if !data.is_null() {
                let var = &*(data as *const RetroVariable);
                if !var.key.is_null() && !var.value.is_null() {
                    let key = CStr::from_ptr(var.key).to_string_lossy().into_owned();
                    let val = CStr::from_ptr(var.value).to_owned();
                    g.options.insert(key, val);
                }
            }
            true
        }
        RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE => {
            if !data.is_null() {
                *(data as *mut bool) = false;
            }
            true
        }
        RETRO_ENVIRONMENT_GET_PREFERRED_HW_RENDER => {
            if !data.is_null() {
                *(data as *mut u32) = RETRO_HW_CONTEXT_OPENGL_CORE;
            }
            true
        }
        RETRO_ENVIRONMENT_SET_HW_SHARED_CONTEXT => true,
        RETRO_ENVIRONMENT_SET_HW_RENDER => {
            if data.is_null() {
                return false;
            }
            let cb = &mut *(data as *mut RetroHwRenderCallback);
            match cb.context_type {
                RETRO_HW_CONTEXT_OPENGL
                | RETRO_HW_CONTEXT_OPENGL_CORE
                | RETRO_HW_CONTEXT_OPENGLES2
                | RETRO_HW_CONTEXT_OPENGLES3
                | RETRO_HW_CONTEXT_OPENGLES_VERSION => {
                    cb.get_current_framebuffer = Some(cb_hw_get_current_framebuffer);
                    cb.get_proc_address = Some(cb_hw_get_proc_address);
                    g.hw_render = *cb;
                    g.hw_enabled = true;
                    true
                }
                _ => false,
            }
        }
        RETRO_ENVIRONMENT_SET_GEOMETRY => {
            if !data.is_null() {
                g.av_info.geometry = *(data as *const RetroGameGeometry);
            }
            true
        }
        RETRO_ENVIRONMENT_SET_SYSTEM_AV_INFO => {
            if !data.is_null() {
                g.av_info = *(data as *const RetroSystemAvInfo);
            }
            true
        }
        _ => false,
    }
}

unsafe extern "C" fn cb_video_refresh(
    data: *const c_void,
    width: c_uint,
    height: c_uint,
    pitch: usize,
) {
    if GLOBAL.is_null() || width == 0 || height == 0 {
        return;
    }
    let g = &mut *GLOBAL;
    if g.gl.is_null() || g.sdl.is_null() || g.window.is_null() {
        return;
    }
    let gl = &*g.gl;
    let sdl = &*g.sdl;

    // Frame duplicado (data == NULL): conservar último backbuffer
    if data.is_null() {
        return;
    }

    let aspect = if g.force_widescreen {
        16.0 / 9.0
    } else if g.av_info.geometry.aspect_ratio > 0.1 {
        g.av_info.geometry.aspect_ratio as f64
    } else {
        (width as f64) / (height as f64).max(1.0)
    };

    // Modo embebido en la misma ventana de ROMVault (0 ventanas externas):
    // usa doble PBO asíncrono + reciclaje de buffers y omite lectura si el hilo TCP sigue ocupado
    if g.embedded {
        let should_capture = g.frame_tx.is_some() && !g.frame_writer_busy.load(Ordering::Acquire);
        let need_sw_upload_for_smoke = g.frame_tx.is_none() && data != RETRO_HW_FRAME_BUFFER_VALID;
        if should_capture || need_sw_upload_for_smoke {
            let (read_fbo, src_w, src_h, flip_y) = if data == RETRO_HW_FRAME_BUFFER_VALID {
                if let Some(ref fb) = g.hw_fb {
                    let sw = width.min(fb.width);
                    let sh = height.min(fb.height);
                    (fb.fbo, sw, sh, g.hw_render.bottom_left_origin)
                } else {
                    return;
                }
            } else {
                if g.sw_fb.is_none() {
                    if let Ok(fb) = Framebuffer::create(gl, width.max(640), height.max(480), false) {
                        g.sw_fb = Some(fb);
                    }
                }
                if let Some(ref mut fb) = g.sw_fb {
                    fb.ensure_size(gl, width, height);
                    let (bpp, fmt, ty) = match g.pixel_format {
                        RETRO_PIXEL_FORMAT_XRGB8888 => (4usize, GL_BGRA, GL_UNSIGNED_INT_8_8_8_8_REV),
                        RETRO_PIXEL_FORMAT_RGB565 => (2usize, GL_RGB, GL_UNSIGNED_SHORT_5_6_5),
                        _ => (2usize, GL_BGRA, GL_UNSIGNED_SHORT_1_5_5_5_REV),
                    };
                    let row_pixels = if pitch >= (width as usize) * bpp {
                        (pitch / bpp) as c_int
                    } else {
                        width as c_int
                    };
                    (gl.bind_texture)(GL_TEXTURE_2D, fb.tex);
                    (gl.pixel_store_i)(GL_UNPACK_ALIGNMENT, if bpp == 4 { 4 } else { 2 });
                    (gl.pixel_store_i)(GL_UNPACK_ROW_LENGTH, row_pixels);
                    (gl.tex_sub_image_2d)(
                        GL_TEXTURE_2D,
                        0,
                        0,
                        0,
                        width as c_int,
                        height as c_int,
                        fmt,
                        ty,
                        data,
                    );
                    (gl.pixel_store_i)(GL_UNPACK_ROW_LENGTH, 0);
                    (fb.fbo, width, height, false)
                } else {
                    return;
                }
            };

            if let Some(ref tx) = g.frame_tx {
                // Acotar captura a 1280x960 max para mantener 60 FPS fluidos en perfiles 2x/3x
                let max_w: u32 = 1280;
                let max_h: u32 = 960;
                let (out_w, out_h, final_fbo) = if src_w > max_w || src_h > max_h {
                    let scale = (max_w as f64 / src_w as f64).min(max_h as f64 / src_h as f64);
                    let ow = ((src_w as f64 * scale).round() as u32).max(64);
                    let oh = ((src_h as f64 * scale).round() as u32).max(64);
                    if g.stream_fb.is_none() {
                        if let Ok(sfb) = Framebuffer::create(gl, max_w, max_h, false) {
                            g.stream_fb = Some(sfb);
                        }
                    }
                    if let Some(ref mut sfb) = g.stream_fb {
                        sfb.ensure_size(gl, ow, oh);
                        (gl.disable)(GL_SCISSOR_TEST);
                        (gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, read_fbo);
                        (gl.bind_framebuffer)(GL_DRAW_FRAMEBUFFER, sfb.fbo);
                        (gl.blit_framebuffer)(
                            0,
                            0,
                            src_w as c_int,
                            src_h as c_int,
                            0,
                            0,
                            ow as c_int,
                            oh as c_int,
                            GL_COLOR_BUFFER_BIT,
                            GL_LINEAR,
                        );
                        (gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
                        (ow, oh, sfb.fbo)
                    } else {
                        (src_w, src_h, read_fbo)
                    }
                } else {
                    (src_w, src_h, read_fbo)
                };

                // Formato adaptativo: RGB565 (16 bpp, bit 1 en flags) para frames HD (>300k px)
                // reduce a la MITAD el ancho de banda GPU DMA + TCP + JS + WebGL2 en APUs de 15W
                let pixels = (out_w as usize) * (out_h as usize);
                let use_rgb565 = pixels > 300_000;
                let (bpp, gl_fmt, gl_ty, pack_align) = if use_rgb565 {
                    (2usize, GL_RGB, GL_UNSIGNED_SHORT_5_6_5, 2)
                } else {
                    (4usize, GL_RGBA, GL_UNSIGNED_BYTE, 4)
                };
                let byte_len = pixels * bpp;
                let aspect_x1000 = (aspect * 1000.0).round().clamp(500.0, 4000.0) as u32;
                let flags: u32 = (if flip_y { 1 } else { 0 }) | (if use_rgb565 { 2 } else { 0 });

                // Obtener buffer reciclado (evita malloc/memset de 2-5 MB en cada frame)
                let acquire_pkt = |len: usize| -> Vec<u8> {
                    let mut v = g
                        .frame_recycle_rx
                        .as_ref()
                        .and_then(|rx| rx.try_recv().ok())
                        .unwrap_or_else(|| Vec::with_capacity(len));
                    if v.len() != len {
                        v.resize(len, 0);
                    }
                    v
                };

                if g.pbo.ensure_allocated(gl, byte_len) {
                    let bind_buf = gl.bind_buffer.unwrap();
                    let map_range = gl.map_buffer_range.unwrap();
                    let unmap = gl.unmap_buffer.unwrap();
                    let widx = g.pbo.write_idx;
                    let ridx = 1 - widx;

                    // 1. Encolar DMA asíncrono GPU -> PBO[widx] (<0.05 ms, sin bloquear pipeline GL)
                    (gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, final_fbo);
                    (gl.pixel_store_i)(GL_PACK_ALIGNMENT, pack_align);
                    bind_buf(GL_PIXEL_PACK_BUFFER, g.pbo.pbos[widx]);
                    (gl.read_pixels)(
                        0,
                        0,
                        out_w as c_int,
                        out_h as c_int,
                        gl_fmt,
                        gl_ty,
                        ptr::null_mut(),
                    );
                    g.pbo.meta[widx] = (out_w, out_h, aspect_x1000, flags);
                    g.pbo.ready[widx] = true;

                    // 2. Leer PBO[ridx] del frame anterior (ya transferido por DMA)
                    if g.pbo.ready[ridx] {
                        bind_buf(GL_PIXEL_PACK_BUFFER, g.pbo.pbos[ridx]);
                        let mapped = map_range(
                            GL_PIXEL_PACK_BUFFER,
                            0,
                            byte_len as isize,
                            GL_MAP_READ_BIT,
                        );
                        if !mapped.is_null() {
                            let (mw, mh, masp, mflg) = g.pbo.meta[ridx];
                            let mut pkt = acquire_pkt(16 + byte_len);
                            pkt[0..4].copy_from_slice(&mw.to_le_bytes());
                            pkt[4..8].copy_from_slice(&mh.to_le_bytes());
                            pkt[8..12].copy_from_slice(&masp.to_le_bytes());
                            pkt[12..16].copy_from_slice(&mflg.to_le_bytes());
                            ptr::copy_nonoverlapping(
                                mapped as *const u8,
                                pkt[16..].as_mut_ptr(),
                                byte_len,
                            );
                            unmap(GL_PIXEL_PACK_BUFFER);
                            g.frame_writer_busy.store(true, Ordering::Release);
                            if tx.try_send(pkt).is_err() {
                                g.frame_writer_busy.store(false, Ordering::Release);
                            }
                        }
                    }
                    bind_buf(GL_PIXEL_PACK_BUFFER, 0);
                    (gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
                    g.pbo.write_idx = ridx;
                } else {
                    // Fallback síncrono con buffer reciclado si el driver no soporta PBO
                    let mut pkt = acquire_pkt(16 + byte_len);
                    pkt[0..4].copy_from_slice(&out_w.to_le_bytes());
                    pkt[4..8].copy_from_slice(&out_h.to_le_bytes());
                    pkt[8..12].copy_from_slice(&aspect_x1000.to_le_bytes());
                    pkt[12..16].copy_from_slice(&flags.to_le_bytes());

                    (gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, final_fbo);
                    (gl.pixel_store_i)(GL_PACK_ALIGNMENT, pack_align);
                    (gl.read_pixels)(
                        0,
                        0,
                        out_w as c_int,
                        out_h as c_int,
                        gl_fmt,
                        gl_ty,
                        pkt[16..].as_mut_ptr() as *mut c_void,
                    );
                    (gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
                    g.frame_writer_busy.store(true, Ordering::Release);
                    if tx.try_send(pkt).is_err() {
                        g.frame_writer_busy.store(false, Ordering::Release);
                    }
                }
            }
        }

        if data == RETRO_HW_FRAME_BUFFER_VALID {
            if let Some(ref mut fb) = g.hw_fb {
                if width > fb.width || height > fb.height {
                    fb.ensure_size(gl, width, height);
                }
            }
        }

        g.video_frames += 1;
        g.last_frame_w = width;
        g.last_frame_h = height;
        return;
    }

    let mut win_w: c_int = 1280;
    let mut win_h: c_int = 720;
    (sdl.gl_get_drawable_size)(g.window, &mut win_w, &mut win_h);
    let win_w = win_w.max(1);
    let win_h = win_h.max(1);

    let win_aspect = (win_w as f64) / (win_h as f64);
    let (dst_w, dst_h) = if win_aspect > aspect {
        ((win_h as f64 * aspect).round() as c_int, win_h)
    } else {
        (win_w, (win_w as f64 / aspect).round() as c_int)
    };
    let dx0 = (win_w - dst_w) / 2;
    let dy0 = (win_h - dst_h) / 2;
    let dx1 = dx0 + dst_w;
    let dy1 = dy0 + dst_h;
    g.input.viewport = (dx0, dy0, dx1, dy1);

    (gl.disable)(GL_SCISSOR_TEST);

    if data == RETRO_HW_FRAME_BUFFER_VALID {
        if let Some(ref mut fb) = g.hw_fb {
            let src_w = (width as c_int).min(fb.width as c_int);
            let src_h = (height as c_int).min(fb.height as c_int);

            (gl.bind_framebuffer)(GL_DRAW_FRAMEBUFFER, 0);
            (gl.viewport)(0, 0, win_w, win_h);
            (gl.clear_color)(0.0, 0.0, 0.0, 1.0);
            (gl.clear)(GL_COLOR_BUFFER_BIT);

            (gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, fb.fbo);
            if g.hw_render.bottom_left_origin {
                (gl.blit_framebuffer)(0, 0, src_w, src_h, dx0, dy0, dx1, dy1, GL_COLOR_BUFFER_BIT, GL_LINEAR);
            } else {
                (gl.blit_framebuffer)(0, 0, src_w, src_h, dx0, dy1, dx1, dy0, GL_COLOR_BUFFER_BIT, GL_LINEAR);
            }
            (gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);

            // Si el núcleo creció su resolución interna respecto al FBO actual, agrandar para el siguiente frame
            if width > fb.width || height > fb.height {
                fb.ensure_size(gl, width, height);
            }
        }
    } else {
        // Software framebuffer -> subir a textura SW y hacer blit con inversión vertical
        if g.sw_fb.is_none() {
            if let Ok(fb) = Framebuffer::create(gl, width.max(640), height.max(480), false) {
                g.sw_fb = Some(fb);
            }
        }
        if let Some(ref mut fb) = g.sw_fb {
            fb.ensure_size(gl, width, height);
            let (bpp, fmt, ty) = match g.pixel_format {
                RETRO_PIXEL_FORMAT_XRGB8888 => (4usize, GL_BGRA, GL_UNSIGNED_INT_8_8_8_8_REV),
                RETRO_PIXEL_FORMAT_RGB565 => (2usize, GL_RGB, GL_UNSIGNED_SHORT_5_6_5),
                _ => (2usize, GL_BGRA, GL_UNSIGNED_SHORT_1_5_5_5_REV),
            };
            let row_pixels = if pitch >= (width as usize) * bpp {
                (pitch / bpp) as c_int
            } else {
                width as c_int
            };
            (gl.bind_texture)(GL_TEXTURE_2D, fb.tex);
            (gl.pixel_store_i)(GL_UNPACK_ALIGNMENT, if bpp == 4 { 4 } else { 2 });
            (gl.pixel_store_i)(GL_UNPACK_ROW_LENGTH, row_pixels);
            (gl.tex_sub_image_2d)(
                GL_TEXTURE_2D,
                0,
                0,
                0,
                width as c_int,
                height as c_int,
                fmt,
                ty,
                data,
            );
            (gl.pixel_store_i)(GL_UNPACK_ROW_LENGTH, 0);

            (gl.bind_framebuffer)(GL_DRAW_FRAMEBUFFER, 0);
            (gl.viewport)(0, 0, win_w, win_h);
            (gl.clear_color)(0.0, 0.0, 0.0, 1.0);
            (gl.clear)(GL_COLOR_BUFFER_BIT);
            (gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, fb.fbo);
            (gl.blit_framebuffer)(
                0,
                0,
                width as c_int,
                height as c_int,
                dx0,
                dy1,
                dx1,
                dy0,
                GL_COLOR_BUFFER_BIT,
                GL_LINEAR,
            );
            (gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
        }
    }

    g.video_frames += 1;
    g.last_frame_w = width;
    g.last_frame_h = height;
    (sdl.gl_swap_window)(g.window);
}

unsafe extern "C" fn cb_audio_sample(left: i16, right: i16) {
    let pair = [left, right];
    cb_audio_sample_batch(pair.as_ptr(), 1);
}

unsafe extern "C" fn cb_audio_sample_batch(data: *const i16, frames: usize) -> usize {
    if GLOBAL.is_null() || data.is_null() || frames == 0 {
        return frames;
    }
    let g = &mut *GLOBAL;
    g.audio_frames += frames as u64;
    if g.audio_dev == 0 || g.sdl.is_null() {
        return frames;
    }
    let sdl = &*g.sdl;
    let vol = g.audio_volume.load(Ordering::Relaxed).min(100);
    if vol == 0 {
        return frames;
    }
    let samples = frames * 2;
    let bytes = (samples * 2) as u32;
    // Límite de latencia ~180ms para evitar acumulación de audio sin cortes bruscos
    let max_queued = (g.audio_sample_rate.max(22050) * 4 * 180) / 1000;
    let queued = (sdl.get_queued_audio_size)(g.audio_dev);
    if queued > max_queued {
        (sdl.clear_queued_audio)(g.audio_dev);
    }
    if vol >= 100 {
        (sdl.queue_audio)(g.audio_dev, data as *const c_void, bytes);
    } else {
        let src = std::slice::from_raw_parts(data, samples);
        if g.audio_scratch.len() < samples {
            g.audio_scratch.resize(samples, 0);
        }
        let gain = vol as i32;
        for (dst, &s) in g.audio_scratch[..samples].iter_mut().zip(src.iter()) {
            *dst = ((s as i32 * gain) / 100) as i16;
        }
        (sdl.queue_audio)(g.audio_dev, g.audio_scratch.as_ptr() as *const c_void, bytes);
    }
    frames
}

unsafe extern "C" fn cb_input_poll() {}

unsafe extern "C" fn cb_input_state(
    port: c_uint,
    device: c_uint,
    index: c_uint,
    id: c_uint,
) -> i16 {
    if GLOBAL.is_null() || port != 0 {
        return 0;
    }
    let g = &*GLOBAL;
    let base_dev = device & 0xFF;

    match base_dev {
        RETRO_DEVICE_JOYPAD => {
            if id == RETRO_DEVICE_ID_JOYPAD_MASK {
                return g.input.joypad_mask as i16;
            }
            if id < 16 && ((g.input.joypad_mask >> id) & 1) != 0 {
                1
            } else {
                0
            }
        }
        RETRO_DEVICE_ANALOG => match (index, id) {
            (RETRO_DEVICE_INDEX_ANALOG_LEFT, RETRO_DEVICE_ID_ANALOG_X) => g.input.analog_lx,
            (RETRO_DEVICE_INDEX_ANALOG_LEFT, RETRO_DEVICE_ID_ANALOG_Y) => g.input.analog_ly,
            (RETRO_DEVICE_INDEX_ANALOG_RIGHT, RETRO_DEVICE_ID_ANALOG_X) => g.input.analog_rx,
            (RETRO_DEVICE_INDEX_ANALOG_RIGHT, RETRO_DEVICE_ID_ANALOG_Y) => g.input.analog_ry,
            (RETRO_DEVICE_INDEX_ANALOG_BUTTON, RETRO_DEVICE_ID_JOYPAD_L2) => g.input.trigger_l2,
            (RETRO_DEVICE_INDEX_ANALOG_BUTTON, RETRO_DEVICE_ID_JOYPAD_R2) => g.input.trigger_r2,
            _ => 0,
        },
        RETRO_DEVICE_POINTER => {
            if g.input.remote_ptr_active {
                return match id {
                    RETRO_DEVICE_ID_POINTER_X => g.input.remote_ptr_x,
                    RETRO_DEVICE_ID_POINTER_Y => g.input.remote_ptr_y,
                    RETRO_DEVICE_ID_POINTER_PRESSED => i16::from(g.input.remote_ptr_down),
                    _ => 0,
                };
            }
            let (vx0, vy0, vx1, vy1) = g.input.viewport;
            let vw = (vx1 - vx0).max(1) as f64;
            let vh = (vy1 - vy0).max(1) as f64;
            let nx = ((g.input.mouse_x - vx0) as f64 / vw) * 2.0 - 1.0;
            let ny = ((g.input.mouse_y - vy0) as f64 / vh) * 2.0 - 1.0;
            match id {
                RETRO_DEVICE_ID_POINTER_X => (nx.clamp(-1.0, 1.0) * 32767.0) as i16,
                RETRO_DEVICE_ID_POINTER_Y => (ny.clamp(-1.0, 1.0) * 32767.0) as i16,
                RETRO_DEVICE_ID_POINTER_PRESSED => {
                    if g.input.mouse_down && (-1.0..=1.0).contains(&nx) && (-1.0..=1.0).contains(&ny) {
                        1
                    } else {
                        0
                    }
                }
                _ => 0,
            }
        }
        _ => 0,
    }
}

// ============================================================================
// Opciones óptimas por núcleo nativo (perfil general + ajustes individuales)
// ============================================================================

fn build_core_options(
    console: &str,
    core_id: &str,
    bios_dir: &Path,
    emulation: &EmulationConfig,
) -> HashMap<String, CString> {
    let mut map = HashMap::new();
    for (k, v) in build_native_options(console, core_id, bios_dir, emulation) {
        if let Ok(cs) = CString::new(v) {
            map.insert(k, cs);
        }
    }
    map
}

// ============================================================================
// Telemetría JSON y control IPC por stdin/stdout
// ============================================================================

fn emit_json_event(event: &str, message: &str) {
    let line = serde_json::json!({
        "event": event,
        "message": message,
    });
    println!("RV_NATIVE:{line}");
    let _ = std::io::stdout().flush();
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeRunArgs {
    pub console: String,
    pub core_id: String,
    pub core_path: PathBuf,
    pub rom_path: PathBuf,
    pub rom_id: String,
    pub title: String,
    pub bios_dir: PathBuf,
    pub saves_dir: PathBuf,
    pub states_dir: PathBuf,
    pub load_state: Option<PathBuf>,
    pub fullscreen: bool,
    pub embedded: bool,
    pub frame_port: Option<u16>,
    pub volume: u8,
    pub smoke_frames: Option<u64>,
    pub dump_frame: Option<PathBuf>,
}

/// Parsea los argumentos CLI cuando ROMVault se auto-invoca con `--internal-player`.
pub fn parse_internal_player_args(args: &[String]) -> Option<NativeRunArgs> {
    if !args.iter().any(|a| a == "--internal-player") {
        return None;
    }
    let get_val = |flag: &str| -> Option<String> {
        args.windows(2)
            .find(|w| w[0] == flag)
            .map(|w| w[1].clone())
    };
    Some(NativeRunArgs {
        console: get_val("--console").unwrap_or_default(),
        core_id: get_val("--core-id").unwrap_or_default(),
        core_path: PathBuf::from(get_val("--core")?),
        rom_path: PathBuf::from(get_val("--rom")?),
        rom_id: get_val("--rom-id").unwrap_or_else(|| "unknown".into()),
        title: get_val("--title").unwrap_or_else(|| "ROMVault".into()),
        bios_dir: PathBuf::from(get_val("--bios-dir").unwrap_or_else(|| "/tmp".into())),
        saves_dir: PathBuf::from(get_val("--saves-dir").unwrap_or_else(|| "/tmp".into())),
        states_dir: PathBuf::from(get_val("--states-dir").unwrap_or_else(|| "/tmp".into())),
        load_state: get_val("--load-state").map(PathBuf::from),
        fullscreen: args.iter().any(|a| a == "--fullscreen"),
        embedded: args.iter().any(|a| a == "--embedded"),
        frame_port: get_val("--frame-port").and_then(|s| s.parse().ok()),
        volume: get_val("--volume")
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(85)
            .min(100),
        smoke_frames: get_val("--smoke-frames").and_then(|s| s.parse().ok()),
        dump_frame: get_val("--dump-frame").map(PathBuf::from),
    })
}

/// Punto de entrada del proceso hijo `--internal-player` (ejecutado en el hilo principal).
pub fn run_native_player_cli(args: NativeRunArgs) -> Result<()> {
    // Asegurar directorios de BIOS, Saves y States
    let console_save_dir = args.saves_dir.join(&args.console);
    std::fs::create_dir_all(&console_save_dir)?;
    std::fs::create_dir_all(&args.states_dir)?;
    prepare_bios_layout_for_core(&args.bios_dir, &args.console);

    // Extraer .zip/.7z de discos (p. ej. Dreamcast .gdi + pistas .bin) si corresponde
    let effective_rom = prepare_rom_for_native_core(&args.console, &args.rom_path)?;
    emit_json_event(
        "loading",
        &format!("Cargando {} con {}", effective_rom.display(), args.core_id),
    );

    let safe_id: String = args
        .rom_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let state_file = args.states_dir.join(format!("{safe_id}.state"));
    let sram_file = console_save_dir.join(format!("{safe_id}.srm"));

    // Hilo lector de comandos IPC por stdin (SAVE_STATE, LOAD_STATE, FULLSCREEN, VOLUME <0..100>, DISK_NEXT/PREV/SET, QUIT, IN ...)
    let ipc_quit = Arc::new(AtomicBool::new(false));
    let ipc_save = Arc::new(AtomicBool::new(false));
    let ipc_load = Arc::new(AtomicBool::new(false));
    let ipc_fs = Arc::new(AtomicBool::new(false));
    let ipc_volume = Arc::new(AtomicU8::new(args.volume.min(100)));
    let ipc_disk = Arc::new(Mutex::new(None::<DiskCommand>));
    let ipc_input = Arc::new(Mutex::new(RemoteInputState::default()));
    if args.smoke_frames.is_none() {
        let q = ipc_quit.clone();
        let sv = ipc_save.clone();
        let ld = ipc_load.clone();
        let fs = ipc_fs.clone();
        let vol = ipc_volume.clone();
        let dsk = ipc_disk.clone();
        let inp = ipc_input.clone();
        std::thread::spawn(move || {
            let stdin = std::io::stdin();
            for line in stdin.lock().lines().map_while(Result::ok) {
                let trimmed = line.trim();
                if let Some(rest) = trimmed.strip_prefix("VOLUME ") {
                    if let Ok(v) = rest.trim().parse::<u8>() {
                        vol.store(v.min(100), Ordering::Relaxed);
                    }
                    continue;
                }
                if let Some(rest) = trimmed.strip_prefix("DISK_SET ") {
                    if let Ok(idx) = rest.trim().parse::<u32>() {
                        if let Ok(mut slot) = dsk.lock() {
                            *slot = Some(DiskCommand::Set(idx));
                        }
                    }
                    continue;
                }
                if trimmed == "DISK_NEXT" {
                    if let Ok(mut slot) = dsk.lock() {
                        *slot = Some(DiskCommand::Next);
                    }
                    continue;
                }
                if trimmed == "DISK_PREV" {
                    if let Ok(mut slot) = dsk.lock() {
                        *slot = Some(DiskCommand::Prev);
                    }
                    continue;
                }
                if let Some(rest) = trimmed.strip_prefix("IN ") {
                    let mut p = rest.split_whitespace();
                    let mask = p.next().and_then(|s| s.parse::<u16>().ok()).unwrap_or(0);
                    let lx = p.next().and_then(|s| s.parse::<i16>().ok()).unwrap_or(0);
                    let ly = p.next().and_then(|s| s.parse::<i16>().ok()).unwrap_or(0);
                    let rx = p.next().and_then(|s| s.parse::<i16>().ok()).unwrap_or(0);
                    let ry = p.next().and_then(|s| s.parse::<i16>().ok()).unwrap_or(0);
                    let l2 = p.next().and_then(|s| s.parse::<i16>().ok()).unwrap_or(0);
                    let r2 = p.next().and_then(|s| s.parse::<i16>().ok()).unwrap_or(0);
                    let px = p.next().and_then(|s| s.parse::<i16>().ok()).unwrap_or(0);
                    let py = p.next().and_then(|s| s.parse::<i16>().ok()).unwrap_or(0);
                    let pdown = p.next().and_then(|s| s.parse::<u8>().ok()).unwrap_or(0) != 0;
                    if let Ok(mut st) = inp.lock() {
                        st.joypad_mask = mask;
                        st.analog_lx = lx;
                        st.analog_ly = ly;
                        st.analog_rx = rx;
                        st.analog_ry = ry;
                        st.trigger_l2 = l2;
                        st.trigger_r2 = r2;
                        st.ptr_x = px;
                        st.ptr_y = py;
                        st.ptr_down = pdown;
                        st.has_ptr = true;
                    }
                    continue;
                }
                match trimmed {
                    "QUIT" => {
                        q.store(true, Ordering::Relaxed);
                        break;
                    }
                    "SAVE_STATE" => sv.store(true, Ordering::Relaxed),
                    "LOAD_STATE" => ld.store(true, Ordering::Relaxed),
                    "TOGGLE_FULLSCREEN" => fs.store(true, Ordering::Relaxed),
                    _ => {}
                }
            }
        });
    }

    // Hilo escritor de frames hacia el proceso padre ROMVault con reciclaje de buffers (0 alloc/frame)
    let frame_writer_busy = Arc::new(AtomicBool::new(false));
    let (frame_tx, frame_recycle_rx) = if args.embedded {
        if let Some(fport) = args.frame_port {
            let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(1);
            let (rec_tx, rec_rx) = mpsc::sync_channel::<Vec<u8>>(2);
            let busy_flag = Arc::clone(&frame_writer_busy);
            std::thread::spawn(move || {
                let Ok(mut stream) = StdTcpStream::connect(("127.0.0.1", fport)) else {
                    busy_flag.store(false, Ordering::Release);
                    return;
                };
                let _ = stream.set_nodelay(true);
                while let Ok(pkt) = rx.recv() {
                    let res = stream.write_all(&pkt);
                    busy_flag.store(false, Ordering::Release);
                    let _ = rec_tx.try_send(pkt);
                    if res.is_err() {
                        break;
                    }
                }
                busy_flag.store(false, Ordering::Release);
            });
            (Some(tx), Some(rec_rx))
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    unsafe {
        let sdl = SdlApi::load()?;
        if (sdl.init)(SDL_INIT_VIDEO | SDL_INIT_AUDIO | SDL_INIT_GAMECONTROLLER) != 0 {
            return Err(anyhow!("SDL_Init falló: {}", sdl.last_error()));
        }

        // Cargar núcleo Libretro .so
        let core_lib = Library::new(&args.core_path)
            .map_err(|e| anyhow!("No se pudo cargar núcleo {}: {e}", args.core_path.display()))?;

        macro_rules! csym {
            ($name:literal, $ty:ty) => {{
                let s: Symbol<$ty> = core_lib
                    .get($name)
                    .map_err(|e| anyhow!("Símbolo Libretro faltante {:?}: {e}", $name))?;
                *s
            }};
        }

        let retro_init: unsafe extern "C" fn() = csym!(b"retro_init\0", unsafe extern "C" fn());
        let retro_deinit: unsafe extern "C" fn() = csym!(b"retro_deinit\0", unsafe extern "C" fn());
        let retro_set_environment: unsafe extern "C" fn(unsafe extern "C" fn(c_uint, *mut c_void) -> bool) =
            csym!(b"retro_set_environment\0", unsafe extern "C" fn(unsafe extern "C" fn(c_uint, *mut c_void) -> bool));
        let retro_set_video_refresh: unsafe extern "C" fn(unsafe extern "C" fn(*const c_void, c_uint, c_uint, usize)) =
            csym!(b"retro_set_video_refresh\0", unsafe extern "C" fn(unsafe extern "C" fn(*const c_void, c_uint, c_uint, usize)));
        let retro_set_audio_sample: unsafe extern "C" fn(unsafe extern "C" fn(i16, i16)) =
            csym!(b"retro_set_audio_sample\0", unsafe extern "C" fn(unsafe extern "C" fn(i16, i16)));
        let retro_set_audio_sample_batch: unsafe extern "C" fn(unsafe extern "C" fn(*const i16, usize) -> usize) =
            csym!(b"retro_set_audio_sample_batch\0", unsafe extern "C" fn(unsafe extern "C" fn(*const i16, usize) -> usize));
        let retro_set_input_poll: unsafe extern "C" fn(unsafe extern "C" fn()) =
            csym!(b"retro_set_input_poll\0", unsafe extern "C" fn(unsafe extern "C" fn()));
        let retro_set_input_state: unsafe extern "C" fn(unsafe extern "C" fn(c_uint, c_uint, c_uint, c_uint) -> i16) =
            csym!(b"retro_set_input_state\0", unsafe extern "C" fn(unsafe extern "C" fn(c_uint, c_uint, c_uint, c_uint) -> i16));
        let retro_get_system_info: unsafe extern "C" fn(*mut RetroSystemInfo) =
            csym!(b"retro_get_system_info\0", unsafe extern "C" fn(*mut RetroSystemInfo));
        let retro_get_system_av_info: unsafe extern "C" fn(*mut RetroSystemAvInfo) =
            csym!(b"retro_get_system_av_info\0", unsafe extern "C" fn(*mut RetroSystemAvInfo));
        let retro_load_game: unsafe extern "C" fn(*const RetroGameInfo) -> bool =
            csym!(b"retro_load_game\0", unsafe extern "C" fn(*const RetroGameInfo) -> bool);
        let retro_unload_game: unsafe extern "C" fn() =
            csym!(b"retro_unload_game\0", unsafe extern "C" fn());
        let retro_set_controller_port_device: unsafe extern "C" fn(c_uint, c_uint) =
            csym!(b"retro_set_controller_port_device\0", unsafe extern "C" fn(c_uint, c_uint));
        let retro_run: unsafe extern "C" fn() = csym!(b"retro_run\0", unsafe extern "C" fn());
        let retro_serialize_size: unsafe extern "C" fn() -> usize =
            csym!(b"retro_serialize_size\0", unsafe extern "C" fn() -> usize);
        let retro_serialize: unsafe extern "C" fn(*mut c_void, usize) -> bool =
            csym!(b"retro_serialize\0", unsafe extern "C" fn(*mut c_void, usize) -> bool);
        let retro_unserialize: unsafe extern "C" fn(*const c_void, usize) -> bool =
            csym!(b"retro_unserialize\0", unsafe extern "C" fn(*const c_void, usize) -> bool);
        let retro_get_memory_data: unsafe extern "C" fn(c_uint) -> *mut c_void =
            csym!(b"retro_get_memory_data\0", unsafe extern "C" fn(c_uint) -> *mut c_void);
        let retro_get_memory_size: unsafe extern "C" fn(c_uint) -> usize =
            csym!(b"retro_get_memory_size\0", unsafe extern "C" fn(c_uint) -> usize);

        let emulation_cfg = AppConfig::load_or_create()
            .map(|c| c.emulation)
            .unwrap_or_default();
        let force_widescreen = emulation_cfg
            .per_console
            .get(&args.console)
            .and_then(|o| o.aspect_ratio.as_deref())
            == Some("16:9");

        let mut globals = Box::new(RunnerGlobals {
            system_dir: CString::new(args.bios_dir.to_string_lossy().as_ref())?,
            save_dir: CString::new(console_save_dir.to_string_lossy().as_ref())?,
            core_path_c: CString::new(args.core_path.to_string_lossy().as_ref())?,
            username_c: CString::new("ROMVault")?,
            options: build_core_options(&args.console, &args.core_id, &args.bios_dir, &emulation_cfg),
            pixel_format: RETRO_PIXEL_FORMAT_XRGB8888,
            hw_render: RetroHwRenderCallback::default(),
            hw_enabled: false,
            embedded: args.embedded,
            frame_tx,
            frame_recycle_rx,
            frame_writer_busy,
            pbo: PboReadback::default(),
            av_info: RetroSystemAvInfo::default(),
            shutdown_requested: false,
            sdl: &sdl as *const SdlApi,
            gl: ptr::null(),
            window: ptr::null_mut(),
            audio_dev: 0,
            audio_sample_rate: 44100,
            audio_volume: ipc_volume.clone(),
            audio_scratch: Vec::new(),
            force_widescreen,
            hw_fb: None,
            sw_fb: None,
            stream_fb: None,
            input: InputState::default(),
            video_frames: 0,
            audio_frames: 0,
            last_frame_w: 0,
            last_frame_h: 0,
            disk_control: None,
        });
        GLOBAL = &mut *globals as *mut RunnerGlobals;

        retro_set_environment(cb_environment);
        retro_set_video_refresh(cb_video_refresh);
        retro_set_audio_sample(cb_audio_sample);
        retro_set_audio_sample_batch(cb_audio_sample_batch);
        retro_set_input_poll(cb_input_poll);
        retro_set_input_state(cb_input_state);

        let mut sys_info = RetroSystemInfo::default();
        retro_get_system_info(&mut sys_info);
        retro_init();

        // Conectar mandos virtuales ANTES de retro_load_game (requerido por Flycast para inicializar VMU A1)
        retro_set_controller_port_device(0, RETRO_DEVICE_JOYPAD);
        retro_set_controller_port_device(1, RETRO_DEVICE_JOYPAD);

        // Cargar ROM (por ruta completa o en memoria según sys_info.need_fullpath)
        let rom_path_c = CString::new(effective_rom.to_string_lossy().as_ref())?;
        let rom_bytes = if !sys_info.need_fullpath {
            Some(std::fs::read(&effective_rom)?)
        } else {
            None
        };
        let game_info = RetroGameInfo {
            path: rom_path_c.as_ptr(),
            data: rom_bytes
                .as_ref()
                .map(|b| b.as_ptr() as *const c_void)
                .unwrap_or(ptr::null()),
            size: rom_bytes.as_ref().map(|b| b.len()).unwrap_or(0),
            meta: ptr::null(),
        };

        if !retro_load_game(&game_info) {
            retro_deinit();
            (sdl.quit)();
            GLOBAL = ptr::null_mut();
            return Err(anyhow!(
                "El núcleo {} no pudo cargar la ROM {}",
                args.core_id,
                effective_rom.display()
            ));
        }

        // Conectar mando virtual en puerto 0 (y puerto 1) para que Dreamcast/PS2/PS1 detecten el controlador
        retro_set_controller_port_device(0, RETRO_DEVICE_JOYPAD);
        retro_set_controller_port_device(1, RETRO_DEVICE_JOYPAD);

        // Consultar AV info después de retro_load_game
        retro_get_system_av_info(&mut globals.av_info);
        let target_fps = if globals.av_info.timing.fps > 10.0 {
            globals.av_info.timing.fps
        } else {
            60.0
        };
        let sample_rate = if globals.av_info.timing.sample_rate > 8000.0 {
            globals.av_info.timing.sample_rate.round() as u32
        } else {
            44100
        };
        globals.audio_sample_rate = sample_rate;

        // Configurar atributos OpenGL exactamente según lo pedido por SET_HW_RENDER
        let (gl_profile, gl_major, gl_minor) = if globals.hw_enabled {
            match globals.hw_render.context_type {
                RETRO_HW_CONTEXT_OPENGL_CORE => (
                    SDL_GL_CONTEXT_PROFILE_CORE,
                    globals.hw_render.version_major.max(3) as c_int,
                    if globals.hw_render.version_major >= 3 {
                        globals.hw_render.version_minor as c_int
                    } else {
                        3
                    },
                ),
                RETRO_HW_CONTEXT_OPENGLES2 | RETRO_HW_CONTEXT_OPENGLES3 | RETRO_HW_CONTEXT_OPENGLES_VERSION => (
                    SDL_GL_CONTEXT_PROFILE_ES,
                    globals.hw_render.version_major.max(3) as c_int,
                    globals.hw_render.version_minor as c_int,
                ),
                _ => (SDL_GL_CONTEXT_PROFILE_COMPATIBILITY, 3, 3),
            }
        } else {
            (SDL_GL_CONTEXT_PROFILE_CORE, 3, 3)
        };

        (sdl.gl_set_attribute)(SDL_GL_RED_SIZE, 8);
        (sdl.gl_set_attribute)(SDL_GL_GREEN_SIZE, 8);
        (sdl.gl_set_attribute)(SDL_GL_BLUE_SIZE, 8);
        (sdl.gl_set_attribute)(SDL_GL_DOUBLEBUFFER, 1);
        (sdl.gl_set_attribute)(SDL_GL_DEPTH_SIZE, 24);
        (sdl.gl_set_attribute)(SDL_GL_STENCIL_SIZE, 8);
        (sdl.gl_set_attribute)(SDL_GL_CONTEXT_PROFILE_MASK, gl_profile);
        (sdl.gl_set_attribute)(SDL_GL_CONTEXT_MAJOR_VERSION, gl_major);
        (sdl.gl_set_attribute)(SDL_GL_CONTEXT_MINOR_VERSION, gl_minor);
        (sdl.gl_set_attribute)(SDL_GL_SHARE_WITH_CURRENT_CONTEXT, 1);

        let win_title = CString::new(format!("{} — ROMVault ({})", args.title, args.core_id))?;
        let win_flags = if args.embedded {
            // Ventana oculta: 0 ventanas externas en Wayland/X11; todo se renderiza dentro de ROMVault
            SDL_WINDOW_OPENGL | SDL_WINDOW_HIDDEN
        } else {
            let mut f = SDL_WINDOW_OPENGL | SDL_WINDOW_SHOWN | SDL_WINDOW_RESIZABLE;
            if args.fullscreen {
                f |= SDL_WINDOW_FULLSCREEN_DESKTOP;
            }
            f
        };
        let init_w = globals.av_info.geometry.base_width.clamp(640, 1280) as c_int;
        let init_h = globals.av_info.geometry.base_height.clamp(480, 720) as c_int;
        let window = (sdl.create_window)(
            win_title.as_ptr(),
            SDL_WINDOWPOS_CENTERED,
            SDL_WINDOWPOS_CENTERED,
            init_w.max(960),
            init_h.max(600),
            win_flags,
        );
        if window.is_null() {
            retro_unload_game();
            retro_deinit();
            (sdl.quit)();
            GLOBAL = ptr::null_mut();
            return Err(anyhow!("SDL_CreateWindow falló: {}", sdl.last_error()));
        }
        globals.window = window;

        let gl_ctx = (sdl.gl_create_context)(window);
        if gl_ctx.is_null() {
            (sdl.destroy_window)(window);
            retro_unload_game();
            retro_deinit();
            (sdl.quit)();
            GLOBAL = ptr::null_mut();
            return Err(anyhow!("SDL_GL_CreateContext ({gl_major}.{gl_minor}) falló: {}", sdl.last_error()));
        }
        (sdl.gl_make_current)(window, gl_ctx);
        (sdl.gl_set_swap_interval)(if args.embedded { 0 } else { 1 });

        let gl = GlApi::load(&sdl)?;
        globals.gl = &gl as *const GlApi;

        // Crear FBO principal si el núcleo usa HW rendering y llamar a context_reset()
        if globals.hw_enabled {
            let fbo_w = globals
                .av_info
                .geometry
                .max_width
                .max(globals.av_info.geometry.base_width)
                .max(1280);
            let fbo_h = globals
                .av_info
                .geometry
                .max_height
                .max(globals.av_info.geometry.base_height)
                .max(960);
            let fb = Framebuffer::create(
                &gl,
                fbo_w,
                fbo_h,
                globals.hw_render.depth || globals.hw_render.stencil,
            )?;
            globals.hw_fb = Some(fb);

            if let Some(reset_fn) = globals.hw_render.context_reset {
                (sdl.gl_make_current)(window, gl_ctx);
                reset_fn();
            }
        }

        // Reconectar mandos virtuales tras context_reset() (Flycast inicializa el bus Maple/VMU aquí)
        retro_set_controller_port_device(0, RETRO_DEVICE_JOYPAD);
        retro_set_controller_port_device(1, RETRO_DEVICE_JOYPAD);

        // Abrir dispositivo de audio SDL2 (enruta automáticamente a PipeWire / PulseAudio)
        let desired = SdlAudioSpec {
            freq: sample_rate as c_int,
            format: AUDIO_S16SYS,
            channels: 2,
            samples: 1024,
            ..Default::default()
        };
        let mut obtained = SdlAudioSpec::default();
        let audio_dev = (sdl.open_audio_device)(ptr::null(), 0, &desired, &mut obtained, 0);
        if audio_dev != 0 {
            globals.audio_dev = audio_dev;
            (sdl.pause_audio_device)(audio_dev, 0);
        }

        // Restaurar SRAM si existe
        if sram_file.exists() {
            let sram_ptr = retro_get_memory_data(RETRO_MEMORY_SAVE_RAM);
            let sram_len = retro_get_memory_size(RETRO_MEMORY_SAVE_RAM);
            if !sram_ptr.is_null() && sram_len > 0 {
                if let Ok(saved) = std::fs::read(&sram_file) {
                    let copy_len = saved.len().min(sram_len);
                    ptr::copy_nonoverlapping(saved.as_ptr(), sram_ptr as *mut u8, copy_len);
                }
            }
        }

        // Abrir mandos conectados
        let mut controllers: Vec<*mut c_void> = Vec::new();
        let n_joy = (sdl.num_joysticks)();
        for i in 0..n_joy {
            if (sdl.is_game_controller)(i) != 0 {
                let c = (sdl.game_controller_open)(i);
                if !c.is_null() {
                    controllers.push(c);
                }
            }
        }

        // Cargar save state inicial si se especificó
        if let Some(ref st_path) = args.load_state {
            if let Ok(bytes) = std::fs::read(st_path) {
                let _ = retro_unserialize(bytes.as_ptr() as *const c_void, bytes.len());
            }
        }

        emit_json_event(
            "started",
            &format!(
                "Motor {} activo (GL {}.{}, audio {} Hz, {} mandos)",
                args.core_id,
                gl_major,
                gl_minor,
                sample_rate,
                controllers.len()
            ),
        );

        // Informar si el núcleo ha cargado un set multidisco (.m3u)
        if let Some(dc) = globals.disk_control {
            if let Some(get_num) = dc.get_num_images {
                let total = get_num();
                if total > 1 {
                    let cur = dc.get_image_index.map(|f| f()).unwrap_or(0);
                    let line = serde_json::json!({
                        "event": "disk_info",
                        "index": cur,
                        "total": total,
                        "message": format!("Disco {} / {}", cur + 1, total)
                    });
                    println!("RV_NATIVE:{line}");
                    let _ = std::io::stdout().flush();
                }
            }
        }

        let mut is_fullscreen = args.fullscreen;
        let mut paused = false;
        let frame_dur = Duration::from_secs_f64(1.0 / target_fps.clamp(30.0, 120.0));
        let mut ev = SdlEvent::default();
        let mut total_loops: u64 = 0;

        let save_state_now = |retro_serialize_size: unsafe extern "C" fn() -> usize,
                              retro_serialize: unsafe extern "C" fn(*mut c_void, usize) -> bool,
                              path: &Path|
         -> Option<usize> {
            let sz = retro_serialize_size();
            if sz == 0 {
                return None;
            }
            let mut buf = vec![0u8; sz];
            if retro_serialize(buf.as_mut_ptr() as *mut c_void, sz) {
                if std::fs::write(path, &buf).is_ok() {
                    return Some(sz);
                }
            }
            None
        };

        let load_state_now = |retro_unserialize: unsafe extern "C" fn(*const c_void, usize) -> bool,
                              path: &Path|
         -> bool {
            if let Ok(buf) = std::fs::read(path) {
                if !buf.is_empty() {
                    return retro_unserialize(buf.as_ptr() as *const c_void, buf.len());
                }
            }
            false
        };

        let mut prev_combo_save = false;
        let mut prev_combo_load = false;
        let mut next_deadline = Instant::now() + frame_dur;

        'main_loop: loop {

            // Procesar eventos SDL2
            while (sdl.poll_event)(&mut ev) != 0 {
                match ev.ev_type {
                    SDL_QUIT => break 'main_loop,
                    SDL_KEYDOWN | SDL_KEYUP => {
                        let down = ev.ev_type == SDL_KEYDOWN;
                        let sc = ev.read_u32(16) as usize;
                        if sc < globals.input.keys.len() {
                            globals.input.keys[sc] = down;
                        }
                        if down {
                            match sc as u32 {
                                SDL_SCANCODE_ESCAPE => break 'main_loop,
                                SDL_SCANCODE_F11 => {
                                    is_fullscreen = !is_fullscreen;
                                    (sdl.set_window_fullscreen)(
                                        window,
                                        if is_fullscreen { SDL_WINDOW_FULLSCREEN_DESKTOP } else { 0 },
                                    );
                                }
                                SDL_SCANCODE_RETURN if (ev.read_u16(24) & 0x0300) != 0 => {
                                    is_fullscreen = !is_fullscreen;
                                    (sdl.set_window_fullscreen)(
                                        window,
                                        if is_fullscreen { SDL_WINDOW_FULLSCREEN_DESKTOP } else { 0 },
                                    );
                                }
                                SDL_SCANCODE_F5 => {
                                    if let Some(sz) = save_state_now(retro_serialize_size, retro_serialize, &state_file) {
                                        emit_json_event("state_saved", &format!("{sz} bytes"));
                                    }
                                }
                                SDL_SCANCODE_F7 => {
                                    if load_state_now(retro_unserialize, &state_file) {
                                        emit_json_event("state_loaded", "ok");
                                    }
                                }
                                SDL_SCANCODE_P => {
                                    paused = !paused;
                                    if audio_dev != 0 {
                                        (sdl.pause_audio_device)(audio_dev, if paused { 1 } else { 0 });
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    SDL_MOUSEMOTION => {
                        globals.input.mouse_x = ev.read_i32(20);
                        globals.input.mouse_y = ev.read_i32(24);
                    }
                    SDL_MOUSEBUTTONDOWN | SDL_MOUSEBUTTONUP => {
                        let btn = ev.read_u8(16);
                        if btn == 1 {
                            globals.input.mouse_down = ev.ev_type == SDL_MOUSEBUTTONDOWN;
                            globals.input.mouse_x = ev.read_i32(20);
                            globals.input.mouse_y = ev.read_i32(24);
                        }
                    }
                    SDL_CONTROLLERDEVICEADDED => {
                        let idx = ev.read_i32(8);
                        if (sdl.is_game_controller)(idx) != 0 {
                            let c = (sdl.game_controller_open)(idx);
                            if !c.is_null() {
                                controllers.push(c);
                            }
                        }
                    }
                    SDL_CONTROLLERDEVICEREMOVED => {
                        // Re-escanear mandos de forma segura
                        for c in controllers.drain(..) {
                            (sdl.game_controller_close)(c);
                        }
                        let n = (sdl.num_joysticks)();
                        for i in 0..n {
                            if (sdl.is_game_controller)(i) != 0 {
                                let c = (sdl.game_controller_open)(i);
                                if !c.is_null() {
                                    controllers.push(c);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }

            // Comandos IPC desde ROMVault UI
            if ipc_quit.load(Ordering::Relaxed) || globals.shutdown_requested {
                break 'main_loop;
            }
            if ipc_save.swap(false, Ordering::Relaxed) {
                if let Some(sz) = save_state_now(retro_serialize_size, retro_serialize, &state_file) {
                    emit_json_event("state_saved", &format!("{sz} bytes"));
                } else {
                    emit_json_event("state_error", "Este núcleo no soporta save states en este momento");
                }
            }
            if ipc_load.swap(false, Ordering::Relaxed) {
                if load_state_now(retro_unserialize, &state_file) {
                    emit_json_event("state_loaded", "ok");
                } else {
                    emit_json_event("state_error", "No hay estado guardado para cargar");
                }
            }
            if ipc_fs.swap(false, Ordering::Relaxed) {
                is_fullscreen = !is_fullscreen;
                (sdl.set_window_fullscreen)(
                    window,
                    if is_fullscreen { SDL_WINDOW_FULLSCREEN_DESKTOP } else { 0 },
                );
            }
            if let Some(dcmd) = ipc_disk.lock().ok().and_then(|mut slot| slot.take()) {
                if let Some(dc) = globals.disk_control {
                    let total = dc.get_num_images.map(|f| f()).unwrap_or(0);
                    if total > 1 {
                        let cur = dc.get_image_index.map(|f| f()).unwrap_or(0);
                        let target_idx = match dcmd {
                            DiskCommand::Next => (cur + 1) % total,
                            DiskCommand::Prev => (cur + total - 1) % total,
                            DiskCommand::Set(i) => i.min(total - 1),
                        };
                        let eject_ok = dc.set_eject_state.map(|f| f(true)).unwrap_or(false);
                        let set_ok = dc.set_image_index.map(|f| f(target_idx)).unwrap_or(false);
                        let insert_ok = dc.set_eject_state.map(|f| f(false)).unwrap_or(false);
                        if eject_ok || set_ok || insert_ok {
                            let actual = dc.get_image_index.map(|f| f()).unwrap_or(target_idx);
                            let line = serde_json::json!({
                                "event": "disk_changed",
                                "index": actual,
                                "total": total,
                                "message": format!("Disco {} / {}", actual + 1, total)
                            });
                            println!("RV_NATIVE:{line}");
                            let _ = std::io::stdout().flush();
                        } else {
                            emit_json_event("disk_error", "No se pudo cambiar de disco en este núcleo");
                        }
                    } else {
                        emit_json_event("disk_error", "Solo hay 1 disco cargado en esta sesión");
                    }
                } else {
                    emit_json_event("disk_error", "Este núcleo no expone interfaz de cambio de disco");
                }
            }

            // Actualizar estado unificado de teclado + mando
            let mut mask: u16 = 0;
            let k = &globals.input.keys;
            let set_b = |m: &mut u16, id: c_uint, pressed: bool| {
                if pressed {
                    *m |= 1u16 << id;
                }
            };
            set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_UP, k[SDL_SCANCODE_UP as usize]);
            set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_DOWN, k[SDL_SCANCODE_DOWN as usize]);
            set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_LEFT, k[SDL_SCANCODE_LEFT as usize]);
            set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_RIGHT, k[SDL_SCANCODE_RIGHT as usize]);
            set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_B, k[SDL_SCANCODE_Z as usize] || k[SDL_SCANCODE_J as usize]);
            set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_A, k[SDL_SCANCODE_X as usize] || k[SDL_SCANCODE_K as usize]);
            set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_Y, k[SDL_SCANCODE_U as usize]);
            set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_X, k[SDL_SCANCODE_I as usize]);
            set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_L, k[SDL_SCANCODE_Q as usize]);
            set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_R, k[SDL_SCANCODE_E as usize]);
            set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_L2, k[SDL_SCANCODE_1 as usize]);
            set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_R2, k[SDL_SCANCODE_3 as usize]);
            set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_START, k[SDL_SCANCODE_RETURN as usize]);
            set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_SELECT, k[SDL_SCANCODE_RSHIFT as usize] || k[SDL_SCANCODE_BACKSPACE as usize]);

            let mut lx: i16 = 0;
            let mut ly: i16 = 0;
            if k[SDL_SCANCODE_A as usize] { lx = -32767; }
            if k[SDL_SCANCODE_D as usize] { lx = 32767; }
            if k[SDL_SCANCODE_W as usize] { ly = -32767; }
            if k[SDL_SCANCODE_S as usize] { ly = 32767; }
            let mut rx: i16 = 0;
            let mut ry: i16 = 0;
            let mut l2: i16 = if k[SDL_SCANCODE_1 as usize] { 32767 } else { 0 };
            let mut r2: i16 = if k[SDL_SCANCODE_3 as usize] { 32767 } else { 0 };

            if let Some(&ctrl) = controllers.first() {
                let btn = |b: c_int| (sdl.game_controller_get_button)(ctrl, b) != 0;
                let back_held = btn(SDL_CONTROLLER_BUTTON_BACK);
                let start_held = btn(SDL_CONTROLLER_BUTTON_START);
                let r1_held = btn(SDL_CONTROLLER_BUTTON_RIGHTSHOULDER);
                let l1_held = btn(SDL_CONTROLLER_BUTTON_LEFTSHOULDER);

                // Hotkeys estilo EmuDeck con mando: Select+Start = Salir, Select+R1 = Guardar, Select+L1 = Cargar
                if back_held && start_held {
                    break 'main_loop;
                }
                if back_held && r1_held && !prev_combo_save {
                    if let Some(sz) = save_state_now(retro_serialize_size, retro_serialize, &state_file) {
                        emit_json_event("state_saved", &format!("{sz} bytes"));
                    }
                }
                if back_held && l1_held && !prev_combo_load {
                    if load_state_now(retro_unserialize, &state_file) {
                        emit_json_event("state_loaded", "ok");
                    }
                }
                prev_combo_save = back_held && r1_held;
                prev_combo_load = back_held && l1_held;

                set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_B, btn(SDL_CONTROLLER_BUTTON_A));
                set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_A, btn(SDL_CONTROLLER_BUTTON_B));
                set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_Y, btn(SDL_CONTROLLER_BUTTON_X));
                set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_X, btn(SDL_CONTROLLER_BUTTON_Y));
                set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_SELECT, back_held);
                set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_START, start_held);
                set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_L, l1_held);
                set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_R, r1_held);
                set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_L3, btn(SDL_CONTROLLER_BUTTON_LEFTSTICK));
                set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_R3, btn(SDL_CONTROLLER_BUTTON_RIGHTSTICK));
                set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_UP, btn(SDL_CONTROLLER_BUTTON_DPAD_UP));
                set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_DOWN, btn(SDL_CONTROLLER_BUTTON_DPAD_DOWN));
                set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_LEFT, btn(SDL_CONTROLLER_BUTTON_DPAD_LEFT));
                set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_RIGHT, btn(SDL_CONTROLLER_BUTTON_DPAD_RIGHT));

                let glx = (sdl.game_controller_get_axis)(ctrl, SDL_CONTROLLER_AXIS_LEFTX);
                let gly = (sdl.game_controller_get_axis)(ctrl, SDL_CONTROLLER_AXIS_LEFTY);
                let grx = (sdl.game_controller_get_axis)(ctrl, SDL_CONTROLLER_AXIS_RIGHTX);
                let gry = (sdl.game_controller_get_axis)(ctrl, SDL_CONTROLLER_AXIS_RIGHTY);
                let gl2 = (sdl.game_controller_get_axis)(ctrl, SDL_CONTROLLER_AXIS_TRIGGERLEFT);
                let gr2 = (sdl.game_controller_get_axis)(ctrl, SDL_CONTROLLER_AXIS_TRIGGERRIGHT);
                if glx.abs() > 3000 { lx = glx; }
                if gly.abs() > 3000 { ly = gly; }
                if grx.abs() > 3000 { rx = grx; }
                if gry.abs() > 3000 { ry = gry; }
                if gl2 > 4000 {
                    l2 = gl2;
                    set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_L2, true);
                }
                if gr2 > 4000 {
                    r2 = gr2;
                    set_b(&mut mask, RETRO_DEVICE_ID_JOYPAD_R2, true);
                }
            }

            // Fusionar entrada remota desde la ventana principal de ROMVault (teclado + táctil 3DS + mando web)
            if let Ok(rem) = ipc_input.lock() {
                mask |= rem.joypad_mask;
                if rem.analog_lx.abs() > lx.abs() { lx = rem.analog_lx; }
                if rem.analog_ly.abs() > ly.abs() { ly = rem.analog_ly; }
                if rem.analog_rx.abs() > rx.abs() { rx = rem.analog_rx; }
                if rem.analog_ry.abs() > ry.abs() { ry = rem.analog_ry; }
                if rem.trigger_l2 > l2 { l2 = rem.trigger_l2; }
                if rem.trigger_r2 > r2 { r2 = rem.trigger_r2; }
                if rem.has_ptr {
                    globals.input.remote_ptr_active = true;
                    globals.input.remote_ptr_x = rem.ptr_x;
                    globals.input.remote_ptr_y = rem.ptr_y;
                    globals.input.remote_ptr_down = rem.ptr_down;
                }
            }

            globals.input.joypad_mask = mask;
            globals.input.analog_lx = lx;
            globals.input.analog_ly = ly;
            globals.input.analog_rx = rx;
            globals.input.analog_ry = ry;
            globals.input.trigger_l2 = l2;
            globals.input.trigger_r2 = r2;

            if !paused {
                retro_run();
                total_loops += 1;
            }

            // Modo smoke test automático para verificación real de vídeo/audio/save-state
            if let Some(target_frames) = args.smoke_frames {
                if total_loops >= target_frames {
                    (gl.finish)();
                    let (non_black_pct, distinct_colors) =
                        inspect_and_dump_frame(&gl, &globals, args.dump_frame.as_deref());
                    let st_size = save_state_now(retro_serialize_size, retro_serialize, &state_file);
                    let st_loaded = if st_size.is_some() {
                        load_state_now(retro_unserialize, &state_file)
                    } else {
                        false
                    };
                    let summary = serde_json::json!({
                        "event": "smoke_summary",
                        "console": args.console,
                        "core_id": args.core_id,
                        "loops": total_loops,
                        "video_frames": globals.video_frames,
                        "audio_frames": globals.audio_frames,
                        "last_width": globals.last_frame_w,
                        "last_height": globals.last_frame_h,
                        "non_black_pct": non_black_pct,
                        "distinct_colors": distinct_colors,
                        "save_state_bytes": st_size.unwrap_or(0),
                        "save_state_loaded": st_loaded,
                    });
                    println!("RV_NATIVE:{summary}");
                    let _ = std::io::stdout().flush();
                    break 'main_loop;
                }
            }

            // Frame pacing preciso por deadline acumulado (evita deriva a 52-55 FPS por overshoot de sleep)
            let now = Instant::now();
            if now < next_deadline {
                let rem = next_deadline - now;
                if rem > Duration::from_micros(1800) {
                    std::thread::sleep(rem - Duration::from_micros(1500));
                }
                while Instant::now() < next_deadline {
                    std::thread::yield_now();
                }
                next_deadline += frame_dur;
            } else if now.duration_since(next_deadline) > frame_dur * 3 {
                // Si hubo pausa o lag grande (>3 frames), resincronizar sin acelerar de golpe
                next_deadline = now + frame_dur;
            } else {
                next_deadline += frame_dur;
            }
        }

        // Guardar SRAM antes de cerrar
        let sram_ptr = retro_get_memory_data(RETRO_MEMORY_SAVE_RAM);
        let sram_len = retro_get_memory_size(RETRO_MEMORY_SAVE_RAM);
        if !sram_ptr.is_null() && sram_len > 0 {
            let slice = std::slice::from_raw_parts(sram_ptr as *const u8, sram_len);
            if slice.iter().any(|&b| b != 0) {
                let _ = std::fs::write(&sram_file, slice);
            }
        }

        // Limpieza ordenada (evita procesos zombi y crashes al salir)
        for c in controllers {
            (sdl.game_controller_close)(c);
        }
        if audio_dev != 0 {
            (sdl.close_audio_device)(audio_dev);
        }
        if let Some(destroy_fn) = globals.hw_render.context_destroy {
            destroy_fn();
        }
        globals.pbo.destroy(&gl);
        if let Some(ref mut fb) = globals.hw_fb {
            fb.destroy(&gl);
        }
        if let Some(ref mut fb) = globals.sw_fb {
            fb.destroy(&gl);
        }
        if let Some(ref mut fb) = globals.stream_fb {
            fb.destroy(&gl);
        }
        globals.frame_tx = None;
        retro_unload_game();
        retro_deinit();
        (sdl.gl_delete_context)(gl_ctx);
        (sdl.destroy_window)(window);
        (sdl.quit)();
        GLOBAL = ptr::null_mut();
    }

    emit_json_event("exited", "Sesión finalizada limpiamente");
    Ok(())
}

unsafe fn inspect_and_dump_frame(
    gl: &GlApi,
    globals: &RunnerGlobals,
    dump_path: Option<&Path>,
) -> (f64, usize) {
    let (read_fbo, w, h, flip_y) = if let Some(ref fb) = globals.hw_fb {
        (
            fb.fbo,
            globals.last_frame_w.min(fb.width).max(1),
            globals.last_frame_h.min(fb.height).max(1),
            globals.hw_render.bottom_left_origin,
        )
    } else if let Some(ref fb) = globals.sw_fb {
        (
            fb.fbo,
            globals.last_frame_w.min(fb.width).max(1),
            globals.last_frame_h.min(fb.height).max(1),
            false,
        )
    } else {
        return (0.0, 0);
    };

    let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
    (gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, read_fbo);
    (gl.pixel_store_i)(GL_PACK_ALIGNMENT, 1);
    (gl.read_pixels)(
        0,
        0,
        w as c_int,
        h as c_int,
        GL_RGBA,
        GL_UNSIGNED_BYTE,
        pixels.as_mut_ptr() as *mut c_void,
    );
    (gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, 0);

    let mut non_black = 0usize;
    let mut distinct = std::collections::HashSet::new();
    let total = (w as usize) * (h as usize);
    for px in pixels.chunks_exact(4) {
        let (r, g, b) = (px[0], px[1], px[2]);
        if r > 12 || g > 12 || b > 12 {
            non_black += 1;
        }
        if distinct.len() < 1000 {
            distinct.insert(((r >> 3) as u16) << 10 | ((g >> 3) as u16) << 5 | ((b >> 3) as u16));
        }
    }

    if let Some(p) = dump_path {
        if let Ok(mut f) = std::fs::File::create(p) {
            let _ = write!(f, "P6\n{w} {h}\n255\n");
            let mut rgb_row = Vec::with_capacity((w as usize) * 3);
            for row in 0..(h as usize) {
                let src_row = if flip_y { (h as usize) - 1 - row } else { row };
                let row_start = src_row * (w as usize) * 4;
                rgb_row.clear();
                for col in 0..(w as usize) {
                    let off = row_start + col * 4;
                    rgb_row.push(pixels[off]);
                    rgb_row.push(pixels[off + 1]);
                    rgb_row.push(pixels[off + 2]);
                }
                let _ = f.write_all(&rgb_row);
            }
        }
    }

    let pct = ((non_black as f64) * 10000.0 / (total.max(1) as f64)).round() / 100.0;
    (pct, distinct.len())
}

// ============================================================================
// Gestor de sesión del proceso padre (Tauri AppState)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeSessionStatus {
    pub running: bool,
    pub rom_id: Option<String>,
    pub console: Option<String>,
    pub core_id: Option<String>,
    pub message: String,
}

struct ActiveChild {
    rom_id: String,
    console: String,
    core_id: String,
    stdin: std::process::ChildStdin,
    child: std::process::Child,
}

static ACTIVE_NATIVE: OnceLock<Mutex<Option<ActiveChild>>> = OnceLock::new();

fn active_slot() -> &'static Mutex<Option<ActiveChild>> {
    ACTIVE_NATIVE.get_or_init(|| Mutex::new(None))
}

/// Lanza una sesión del motor Libretro nativo integrado auto-invocando el propio ejecutable de ROMVault.
pub fn spawn_embedded_native_session(
    app: Option<tauri::AppHandle>,
    args: &NativeRunArgs,
) -> Result<NativeSessionStatus> {
    use tauri::Emitter;

    // Cerrar cualquier sesión anterior limpiamente
    let _ = stop_native_session();

    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--internal-player")
        .arg("--console")
        .arg(&args.console)
        .arg("--core-id")
        .arg(&args.core_id)
        .arg("--core")
        .arg(&args.core_path)
        .arg("--rom")
        .arg(&args.rom_path)
        .arg("--rom-id")
        .arg(&args.rom_id)
        .arg("--title")
        .arg(&args.title)
        .arg("--bios-dir")
        .arg(&args.bios_dir)
        .arg("--saves-dir")
        .arg(&args.saves_dir)
        .arg("--states-dir")
        .arg(&args.states_dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    if let Some(ref st) = args.load_state {
        cmd.arg("--load-state").arg(st);
    }
    if args.fullscreen {
        cmd.arg("--fullscreen");
    }
    cmd.arg("--volume").arg(args.volume.min(100).to_string());
    if args.embedded {
        let hub = native_frame_hub();
        hub.reset();
        let fport = hub.start_ingest_listener()?;
        cmd.arg("--embedded")
            .arg("--frame-port")
            .arg(fport.to_string());
    }

    let mut child = cmd.spawn()?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("No se pudo abrir canal de control stdin"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let rom_id_clone = args.rom_id.clone();
    let console_clone = args.console.clone();
    let core_id_clone = args.core_id.clone();

    if let Some(out) = stdout {
        let app_ev = app.clone();
        let rid = rom_id_clone.clone();
        std::thread::spawn(move || {
            let reader = std::io::BufReader::new(out);
            for line in reader.lines().map_while(Result::ok) {
                if let Some(json_str) = line.strip_prefix("RV_NATIVE:") {
                    if let Ok(mut val) = serde_json::from_str::<serde_json::Value>(json_str) {
                        if let Some(obj) = val.as_object_mut() {
                            obj.insert("rom_id".into(), serde_json::Value::String(rid.clone()));
                        }
                        if let Some(ref ah) = app_ev {
                            let _ = ah.emit("native-player-event", &val);
                        }
                    }
                }
            }
            if let Some(ref ah) = app_ev {
                let _ = ah.emit(
                    "native-player-event",
                    serde_json::json!({ "rom_id": rid, "event": "exited", "message": "Sesión finalizada" }),
                );
            }
        });
    }

    if let Some(err) = stderr {
        std::thread::spawn(move || {
            let reader = std::io::BufReader::new(err);
            for line in reader.lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    tracing::debug!("[NativeCore stderr] {line}");
                }
            }
        });
    }

    if let Ok(mut slot) = active_slot().lock() {
        *slot = Some(ActiveChild {
            rom_id: rom_id_clone.clone(),
            console: console_clone.clone(),
            core_id: core_id_clone.clone(),
            stdin,
            child,
        });
    }

    Ok(NativeSessionStatus {
        running: true,
        rom_id: Some(rom_id_clone),
        console: Some(console_clone),
        core_id: Some(core_id_clone),
        message: format!("Motor integrado {} iniciado", args.core_id),
    })
}

/// Envía un comando de control (`SAVE_STATE`, `LOAD_STATE`, `TOGGLE_FULLSCREEN`, `QUIT`) a la sesión nativa activa.
pub fn send_native_command(cmd: &str) -> Result<String> {
    let mut slot = active_slot()
        .lock()
        .map_err(|_| anyhow!("Error de sincronización de sesión nativa"))?;
    let Some(ref mut active) = *slot else {
        return Err(anyhow!("No hay ninguna sesión nativa activa"));
    };
    if let Ok(Some(_)) = active.child.try_wait() {
        *slot = None;
        return Err(anyhow!("La sesión nativa ya terminó"));
    }
    writeln!(active.stdin, "{cmd}")?;
    active.stdin.flush()?;
    Ok(format!("Comando {cmd} enviado al motor integrado"))
}

/// Detiene limpiamente la sesión nativa activa (sin dejar procesos zombi).
pub fn stop_native_session() -> Result<String> {
    let mut slot = active_slot()
        .lock()
        .map_err(|_| anyhow!("Error de sincronización de sesión nativa"))?;
    if let Some(mut active) = slot.take() {
        native_frame_hub().reset();
        let _ = writeln!(active.stdin, "QUIT");
        let _ = active.stdin.flush();
        for _ in 0..25 {
            if let Ok(Some(_)) = active.child.try_wait() {
                return Ok("Motor integrado detenido limpiamente".to_string());
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        let _ = active.child.kill();
        let _ = active.child.wait();
        return Ok("Motor integrado detenido".to_string());
    }
    Ok("Sin sesión activa".to_string())
}

/// Consulta el estado actual de la sesión nativa embebida.
pub fn get_native_session_status() -> NativeSessionStatus {
    let Ok(mut slot) = active_slot().lock() else {
        return NativeSessionStatus {
            running: false,
            rom_id: None,
            console: None,
            core_id: None,
            message: "Inactivo".into(),
        };
    };
    if let Some(ref mut active) = *slot {
        if let Ok(Some(_)) = active.child.try_wait() {
            *slot = None;
        } else {
            return NativeSessionStatus {
                running: true,
                rom_id: Some(active.rom_id.clone()),
                console: Some(active.console.clone()),
                core_id: Some(active.core_id.clone()),
                message: format!("En ejecución ({})", active.core_id),
            };
        }
    }
    NativeSessionStatus {
        running: false,
        rom_id: None,
        console: None,
        core_id: None,
        message: "Inactivo".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_argumentos_internal_player() {
        let args: Vec<String> = vec![
            "romvault",
            "--internal-player",
            "--console",
            "dreamcast",
            "--core-id",
            "flycast",
            "--core",
            "/tmp/flycast_libretro.so",
            "--rom",
            "/tmp/game.gdi",
            "--rom-id",
            "rom_1",
            "--title",
            "Sonic Adventure",
            "--bios-dir",
            "/tmp/bios",
            "--saves-dir",
            "/tmp/saves",
            "--states-dir",
            "/tmp/states",
            "--embedded",
            "--frame-port",
            "45678",
            "--volume",
            "70",
            "--smoke-frames",
            "30",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let parsed = parse_internal_player_args(&args).unwrap();
        assert_eq!(parsed.console, "dreamcast");
        assert_eq!(parsed.core_id, "flycast");
        assert_eq!(parsed.smoke_frames, Some(30));
        assert!(parsed.embedded);
        assert_eq!(parsed.frame_port, Some(45678));
        assert_eq!(parsed.volume, 70);
        assert!(!parsed.fullscreen);
    }

    #[test]
    fn frame_hub_recibe_y_distribuye_frames_rgba_por_tcp_loopback() {
        let hub = Arc::new(NativeFrameHub::new());
        let port = hub.start_ingest_listener().unwrap();
        let rx = hub.subscribe();

        let mut client = StdTcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut pkt = Vec::with_capacity(16 + 16);
        pkt.extend_from_slice(&2u32.to_le_bytes());
        pkt.extend_from_slice(&2u32.to_le_bytes());
        pkt.extend_from_slice(&1333u32.to_le_bytes());
        pkt.extend_from_slice(&1u32.to_le_bytes());
        pkt.extend_from_slice(&[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255]);
        client.write_all(&pkt).unwrap();
        client.flush().unwrap();

        let start = Instant::now();
        while rx.borrow().seq == 0 && start.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let received = rx.borrow().clone();
        assert_eq!(received.seq, 1);
        assert_eq!(received.width, 2);
        assert_eq!(received.height, 2);
        assert_eq!(received.aspect_x1000, 1333);
        assert_eq!(received.flags, 1);
        assert_eq!(received.rgba().len(), 16);
        assert_eq!(&received.rgba()[0..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn opciones_por_defecto_flycast_usan_hle_sin_bios() {
        let dir = tempfile::tempdir().unwrap();
        let opts = build_core_options("dreamcast", "flycast", dir.path(), &EmulationConfig::default());
        assert_eq!(opts.get("reicast_hle_bios").unwrap().to_str().unwrap(), "enabled");
        assert_eq!(opts.get("reicast_internal_resolution").unwrap().to_str().unwrap(), "1280x960");
    }
}
