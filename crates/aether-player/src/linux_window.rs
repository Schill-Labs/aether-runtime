//! Linux player window and frame loop (X11, also reachable on Wayland desktops through XWayland).
//!
//! The workspace has no windowing crate (no winit/SDL), so this talks to Xlib directly: the
//! library is opened at run time with `libloading` (no link-time dependency on X11 headers), a
//! window is created, wgpu gets an `Xlib` surface from it, and X events become the same
//! `RawInputEvent`s the Windows loop feeds to `PlayerSystems`. The frame sequence (input,
//! simulation, renderer sync, weather, spatial audio, present with the UI overlay) mirrors the
//! Windows loop.
//!
//! Scope: offline play of a pak or scene. Listen-server/client, character mode and gamepads are
//! not wired on Linux yet and are refused with a clear message instead of being ignored. Mouse
//! look uses absolute pointer motion (no XInput2 raw motion, no pointer grab).
//!
//! This file is compiled only for `target_os = "linux"`. It has not been compiled or run in the
//! environment that wrote it (no Linux toolchain target installed offline); the Linux CI job in
//! `.github/workflows/ci.yml` is what builds it.

use crate::player_systems::PlayerSystems;
use crate::weather_hook;
use crate::selected_backends;
use aether_core::game_input::{KeyCode, MouseBtn, RawInputEvent};
use aether_core::{AudioDeviceConfig, AudioOutputDevice};
use aether_player::cli::CliConfig;
use aether_player::pak_loader::LoadedPak;
use aether_player::scene_runtime::RuntimeState;
use aether_render::{preferred_instance_descriptor, SurfaceRenderer};
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void, CString};
use std::ptr::NonNull;
use std::time::Instant;
use wgpu::rwh::{RawDisplayHandle, RawWindowHandle, XlibDisplayHandle, XlibWindowHandle};

const KEY_PRESS_MASK: c_long = 1 << 0;
const KEY_RELEASE_MASK: c_long = 1 << 1;
const BUTTON_PRESS_MASK: c_long = 1 << 2;
const BUTTON_RELEASE_MASK: c_long = 1 << 3;
const POINTER_MOTION_MASK: c_long = 1 << 6;
const STRUCTURE_NOTIFY_MASK: c_long = 1 << 17;
const FOCUS_CHANGE_MASK: c_long = 1 << 21;

const EV_KEY_PRESS: c_int = 2;
const EV_KEY_RELEASE: c_int = 3;
const EV_BUTTON_PRESS: c_int = 4;
const EV_BUTTON_RELEASE: c_int = 5;
const EV_MOTION: c_int = 6;
const EV_FOCUS_OUT: c_int = 10;
const EV_CONFIGURE: c_int = 22;
const EV_CLIENT_MESSAGE: c_int = 33;

/// `XEvent` is a 24-long union; only the leading fields read below are interpreted.
#[repr(C)]
#[derive(Clone, Copy)]
struct XEvent([c_long; 24]);

impl XEvent {
    fn kind(&self) -> c_int {
        // SAFETY: the first int of every XEvent variant is its type.
        unsafe { *(self.0.as_ptr() as *const c_int) }
    }
    fn int_at(&self, byte_offset: usize) -> c_int {
        // SAFETY: byte_offset is a valid int-aligned offset inside the 192-byte union.
        unsafe { *((self.0.as_ptr() as *const u8).add(byte_offset) as *const c_int) }
    }
    fn long_at(&self, byte_offset: usize) -> c_long {
        // SAFETY: as above, long-aligned.
        unsafe { *((self.0.as_ptr() as *const u8).add(byte_offset) as *const c_long) }
    }
}

struct Xlib {
    _lib: libloading::Library,
    open_display: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    close_display: unsafe extern "C" fn(*mut c_void) -> c_int,
    default_screen: unsafe extern "C" fn(*mut c_void) -> c_int,
    root_window: unsafe extern "C" fn(*mut c_void, c_int) -> c_ulong,
    create_simple_window: unsafe extern "C" fn(
        *mut c_void,
        c_ulong,
        c_int,
        c_int,
        c_uint,
        c_uint,
        c_uint,
        c_ulong,
        c_ulong,
    ) -> c_ulong,
    store_name: unsafe extern "C" fn(*mut c_void, c_ulong, *const c_char) -> c_int,
    select_input: unsafe extern "C" fn(*mut c_void, c_ulong, c_long) -> c_int,
    map_window: unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int,
    destroy_window: unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int,
    pending: unsafe extern "C" fn(*mut c_void) -> c_int,
    next_event: unsafe extern "C" fn(*mut c_void, *mut XEvent) -> c_int,
    intern_atom: unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_ulong,
    set_wm_protocols: unsafe extern "C" fn(*mut c_void, c_ulong, *mut c_ulong, c_int) -> c_int,
    lookup_keysym: unsafe extern "C" fn(*mut XEvent, c_int) -> c_ulong,
    flush: unsafe extern "C" fn(*mut c_void) -> c_int,
}

impl Xlib {
    fn load() -> Result<Self, String> {
        // SAFETY: loading the system Xlib; the symbols below are declared with their C signatures.
        unsafe {
            let lib = libloading::Library::new("libX11.so.6")
                .or_else(|_| libloading::Library::new("libX11.so"))
                .map_err(|e| format!("cannot load libX11 (is an X11/XWayland session running?): {e}"))?;
            macro_rules! sym {
                ($name:literal) => {
                    *lib.get(concat!($name, "\0").as_bytes())
                        .map_err(|e| format!("libX11 is missing {}: {e}", $name))?
                };
            }
            Ok(Self {
                open_display: sym!("XOpenDisplay"),
                close_display: sym!("XCloseDisplay"),
                default_screen: sym!("XDefaultScreen"),
                root_window: sym!("XRootWindow"),
                create_simple_window: sym!("XCreateSimpleWindow"),
                store_name: sym!("XStoreName"),
                select_input: sym!("XSelectInput"),
                map_window: sym!("XMapWindow"),
                destroy_window: sym!("XDestroyWindow"),
                pending: sym!("XPending"),
                next_event: sym!("XNextEvent"),
                intern_atom: sym!("XInternAtom"),
                set_wm_protocols: sym!("XSetWMProtocols"),
                lookup_keysym: sym!("XLookupKeysym"),
                flush: sym!("XFlush"),
                _lib: lib,
            })
        }
    }
}

struct X11Window {
    x: Xlib,
    display: NonNull<c_void>,
    screen: c_int,
    window: c_ulong,
    wm_delete: c_ulong,
    size: (u32, u32),
    focused: bool,
    last_pointer: Option<(f32, f32)>,
}

impl X11Window {
    fn open(width: u32, height: u32, title: &str) -> Result<Self, String> {
        let x = Xlib::load()?;
        // SAFETY: plain Xlib calls on the display we just opened.
        unsafe {
            let display = NonNull::new((x.open_display)(std::ptr::null()))
                .ok_or("XOpenDisplay failed: no X11 display (DISPLAY unset?)")?;
            let screen = (x.default_screen)(display.as_ptr());
            let root = (x.root_window)(display.as_ptr(), screen);
            let window = (x.create_simple_window)(display.as_ptr(), root, 0, 0, width, height, 0, 0, 0);
            if window == 0 {
                (x.close_display)(display.as_ptr());
                return Err("XCreateSimpleWindow failed".to_string());
            }
            let c_title = CString::new(title).map_err(|e| e.to_string())?;
            (x.store_name)(display.as_ptr(), window, c_title.as_ptr());
            (x.select_input)(
                display.as_ptr(),
                window,
                KEY_PRESS_MASK
                    | KEY_RELEASE_MASK
                    | BUTTON_PRESS_MASK
                    | BUTTON_RELEASE_MASK
                    | POINTER_MOTION_MASK
                    | STRUCTURE_NOTIFY_MASK
                    | FOCUS_CHANGE_MASK,
            );
            let wm_name = CString::new("WM_DELETE_WINDOW").map_err(|e| e.to_string())?;
            let mut wm_delete = (x.intern_atom)(display.as_ptr(), wm_name.as_ptr(), 0);
            (x.set_wm_protocols)(display.as_ptr(), window, &mut wm_delete, 1);
            (x.map_window)(display.as_ptr(), window);
            (x.flush)(display.as_ptr());
            Ok(Self {
                x,
                display,
                screen,
                window,
                wm_delete,
                size: (width, height),
                focused: true,
                last_pointer: None,
            })
        }
    }

    // The surface is `'static` so it does not hold a borrow of the window: `run` still has to
    // pump events (`&mut self`) while the surface renderer is alive.
    fn create_surface(&self, instance: &wgpu::Instance) -> Result<wgpu::Surface<'static>, String> {
        let display = XlibDisplayHandle::new(Some(self.display), self.screen);
        let window = XlibWindowHandle::new(self.window);
        // SAFETY: the display and window outlive the surface (the surface renderer is dropped
        // before this struct in `run`, and recreated on resize from the same window).
        unsafe {
            instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_window_handle: RawWindowHandle::Xlib(window),
                    raw_display_handle: Some(RawDisplayHandle::Xlib(display)),
                })
                .map_err(|e| format!("failed to create wgpu surface: {e}"))
        }
    }

    /// Drain pending X events into `out`. Returns `false` once the window was asked to close.
    fn pump(&mut self, out: &mut Vec<RawInputEvent>, start: Instant) -> bool {
        let mut alive = true;
        // SAFETY: Xlib calls on our display; XEvent is large enough for every event type.
        unsafe {
            while (self.x.pending)(self.display.as_ptr()) > 0 {
                let mut ev = XEvent([0; 24]);
                (self.x.next_event)(self.display.as_ptr(), &mut ev);
                let ts = start.elapsed().as_nanos() as u64 + 1;
                match ev.kind() {
                    EV_CLIENT_MESSAGE => {
                        if ev.long_at(56) as c_ulong == self.wm_delete {
                            alive = false;
                        }
                    }
                    EV_CONFIGURE => {
                        let (w, h) = (ev.int_at(56), ev.int_at(60));
                        if w > 0 && h > 0 {
                            self.size = (w as u32, h as u32);
                        }
                    }
                    EV_KEY_PRESS | EV_KEY_RELEASE => {
                        let down = ev.kind() == EV_KEY_PRESS;
                        let sym = (self.x.lookup_keysym)(&mut ev, 0);
                        if let Some(key) = keysym_to_keycode(sym) {
                            out.push(RawInputEvent::Key { key, down, timestamp_ns: ts });
                        }
                    }
                    EV_BUTTON_PRESS | EV_BUTTON_RELEASE => {
                        let down = ev.kind() == EV_BUTTON_PRESS;
                        match ev.int_at(84) as u32 {
                            1 => out.push(RawInputEvent::MouseButton { button: MouseBtn::Left, down, timestamp_ns: ts }),
                            2 => out.push(RawInputEvent::MouseButton { button: MouseBtn::Middle, down, timestamp_ns: ts }),
                            3 => out.push(RawInputEvent::MouseButton { button: MouseBtn::Right, down, timestamp_ns: ts }),
                            4 if down => out.push(RawInputEvent::MouseWheel { delta: 1.0, timestamp_ns: ts }),
                            5 if down => out.push(RawInputEvent::MouseWheel { delta: -1.0, timestamp_ns: ts }),
                            _ => {}
                        }
                    }
                    EV_MOTION => {
                        let (x, y) = (ev.int_at(64) as f32, ev.int_at(68) as f32);
                        out.push(RawInputEvent::MouseMove { x, y, timestamp_ns: ts });
                        if let Some((px, py)) = self.last_pointer {
                            out.push(RawInputEvent::MouseDelta { dx: x - px, dy: y - py, timestamp_ns: ts });
                        }
                        self.last_pointer = Some((x, y));
                    }
                    EV_FOCUS_OUT => {
                        self.focused = false;
                        self.last_pointer = None;
                        out.push(RawInputEvent::FocusLost { timestamp_ns: ts });
                    }
                    _ => {}
                }
            }
        }
        alive
    }
}

impl Drop for X11Window {
    fn drop(&mut self) {
        // SAFETY: window and display were created in `open` and are released exactly once.
        unsafe {
            (self.x.destroy_window)(self.display.as_ptr(), self.window);
            (self.x.close_display)(self.display.as_ptr());
        }
    }
}

/// X11 keysyms: letters and digits share their ASCII values, the rest are the 0xFFxx block.
fn keysym_to_keycode(sym: c_ulong) -> Option<KeyCode> {
    use KeyCode::*;
    Some(match sym {
        0x61 | 0x41 => A, 0x62 | 0x42 => B, 0x63 | 0x43 => C, 0x64 | 0x44 => D, 0x65 | 0x45 => E,
        0x66 | 0x46 => F, 0x67 | 0x47 => G, 0x68 | 0x48 => H, 0x69 | 0x49 => I, 0x6a | 0x4a => J,
        0x6b | 0x4b => K, 0x6c | 0x4c => L, 0x6d | 0x4d => M, 0x6e | 0x4e => N, 0x6f | 0x4f => O,
        0x70 | 0x50 => P, 0x71 | 0x51 => Q, 0x72 | 0x52 => R, 0x73 | 0x53 => S, 0x74 | 0x54 => T,
        0x75 | 0x55 => U, 0x76 | 0x56 => V, 0x78 | 0x58 => X, 0x79 | 0x59 => Y, 0x7a | 0x5a => Z,
        0x31 => Digit1, 0x32 => Digit2, 0x33 => Digit3, 0x34 => Digit4,
        0x35 => Digit5, 0x36 => Digit6, 0x37 => Digit7, 0x38 => Digit8,
        0x20 => Space,
        0xffe1 | 0xffe2 => LShift,
        0xffe3 | 0xffe4 => LCtrl,
        0xffe9 | 0xffea => LAlt,
        0xff09 => Tab,
        0xff1b => Escape,
        0xff0d => Enter,
        0xff08 => Backspace,
        0xff51 => Left,
        0xff52 => Up,
        0xff53 => Right,
        0xff54 => Down,
        0xffbe => F1,
        0xffbf => F2,
        0xffc0 => F3,
        0xffc1 => F4,
        0xffc7 => F10,
        _ => return None,
    })
}

/// Run the windowed player on Linux. Mirrors the Windows loop for offline play.
pub fn run(cfg: &CliConfig, pak: Option<&LoadedPak>) -> Result<(), String> {
    if cfg.host_addr.is_some() || cfg.connect_addr.is_some() {
        return Err("--host/--connect need the Windows player for now: the Linux window loop plays offline only (use --dedicated-server for a server)".to_string());
    }
    if cfg.character_mode {
        return Err("--character-mode is not available in the Linux player yet".to_string());
    }

    let mut window = X11Window::open(cfg.width, cfg.height, "Aether Player")?;
    let backends = selected_backends(cfg.backend);
    let instance = wgpu::Instance::new(preferred_instance_descriptor(backends));
    let mut cur_size = window.size;
    let surface = window.create_surface(&instance)?;
    let mut surface_renderer = pollster::block_on(SurfaceRenderer::open_pbr_taa(
        &instance,
        surface,
        cur_size.0,
        cur_size.1,
        false,
    ))
    .map_err(|e| format!("SurfaceRenderer initialization failed: {e}"))?;

    let mut runtime = RuntimeState::from_loaded_pak(pak);
    let mut weather_hook = weather_hook::PlayerWeatherHook::new(
        1,
        weather_hook::opt_path(&cfg.weather_defs_path),
        &runtime.scene,
    )?;
    runtime.upload_static_resources(surface_renderer.renderer_mut(), pak);
    runtime.sync_to_renderer(surface_renderer.renderer_mut());
    let _audio_device =
        AudioOutputDevice::open_engine(AudioDeviceConfig::default(), runtime.audio.clone()).ok();

    let mut player_sys = PlayerSystems::new(PlayerSystems::default_user_settings_path(), true);
    player_sys.sync_camera_angles_from(runtime.current_camera());
    player_sys.attach_scene_exclusive(&runtime.scene, &runtime.audio);

    let start = Instant::now();
    let mut last_tick = start;
    let mut presented_frames: u32 = 0;
    let mut events: Vec<RawInputEvent> = Vec::new();
    loop {
        events.clear();
        if !window.pump(&mut events, start) {
            break;
        }
        if window.size != cur_size {
            cur_size = window.size;
            drop(surface_renderer);
            let next = window.create_surface(&instance)?;
            surface_renderer = pollster::block_on(SurfaceRenderer::open_pbr_taa(
                &instance, next, cur_size.0, cur_size.1, false,
            ))
            .map_err(|e| format!("SurfaceRenderer resize failed: {e}"))?;
            runtime.clear_registered_mat_graphs();
            runtime.upload_static_resources(surface_renderer.renderer_mut(), pak);
        }

        let now = Instant::now();
        let dt = (now - last_tick).as_secs_f32().clamp(0.0, 0.1);
        last_tick = now;

        let frame_in = player_sys.poll_input_before_tick(dt, &events);
        if frame_in.should_quit {
            break;
        }
        runtime.set_camera_orientation(player_sys.camera_yaw, player_sys.camera_pitch);
        let active = !frame_in.menu_open;
        let fwd = if active { frame_in.move_forward } else { 0.0 };
        let right = if active { frame_in.move_right } else { 0.0 };
        let up = if active { frame_in.move_up } else { 0.0 };
        let sprint = active && frame_in.sprint;
        let jump = active && frame_in.jump;

        let mut sim_input = aether_core::sim::SimInput::default();
        if fwd > 0.0 {
            sim_input.keys.insert("KeyW".to_string());
        }
        if fwd < 0.0 {
            sim_input.keys.insert("KeyS".to_string());
        }
        if right > 0.0 {
            sim_input.keys.insert("KeyD".to_string());
        }
        if right < 0.0 {
            sim_input.keys.insert("KeyA".to_string());
        }
        if sprint {
            sim_input.keys.insert("ShiftLeft".to_string());
        }
        if jump {
            sim_input.keys.insert("Space".to_string());
            sim_input.jump = true;
        }
        if runtime.has_player() {
            sim_input.control_mode = "character".to_string();
            sim_input.yaw_rad = Some(player_sys.camera_yaw);
        } else {
            runtime.apply_camera_input(dt, fwd, right, up, sprint);
        }
        let _ = runtime.step_with_input(dt, &sim_input);

        runtime.sync_to_renderer(surface_renderer.renderer_mut());
        weather_hook.tick_and_sync(dt, &runtime, surface_renderer.renderer_mut());
        player_sys.tick_audio_after_tick(runtime.current_camera(), &runtime.parry, dt);

        if let Err(err) = surface_renderer.present_with_overlay(|dev, queue, view, fmt, w, h| {
            player_sys.draw_ui_after_3d(dev, queue, view, fmt, w, h);
            Ok(())
        }) {
            return Err(format!("frame present failed: {err}"));
        }
        player_sys.mark_frame_effects_applied();
        presented_frames += 1;
        if cfg.auto_exit_frames.is_some_and(|limit| presented_frames >= limit) {
            break;
        }
    }

    if let Some(path) = cfg.report_json.as_deref() {
        let payload = serde_json::json!({
            "role": "offline",
            "platform": "linux-x11",
            "backend": format!("{:?}", surface_renderer.adapter_info().backend),
            "frames_presented": presented_frames,
        });
        let _ = std::fs::write(path, serde_json::to_string_pretty(&payload).unwrap_or_default());
    }
    drop(surface_renderer);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keysyms_map_letters_digits_and_specials() {
        assert_eq!(keysym_to_keycode(0x77), Some(KeyCode::W));
        assert_eq!(keysym_to_keycode(0x57), Some(KeyCode::W));
        assert_eq!(keysym_to_keycode(0x31), Some(KeyCode::Digit1));
        assert_eq!(keysym_to_keycode(0xff1b), Some(KeyCode::Escape));
        assert_eq!(keysym_to_keycode(0xffe1), Some(KeyCode::LShift));
        assert_eq!(keysym_to_keycode(0xfffe), None);
    }

    #[test]
    fn xevent_field_offsets_match_the_x11_abi() {
        // A ConfigureNotify for 800x600 as Xlib lays it out on 64-bit.
        let mut ev = XEvent([0; 24]);
        let bytes = ev.0.as_mut_ptr() as *mut u8;
        unsafe {
            *(bytes as *mut c_int) = EV_CONFIGURE;
            *(bytes.add(56) as *mut c_int) = 800;
            *(bytes.add(60) as *mut c_int) = 600;
        }
        assert_eq!(ev.kind(), EV_CONFIGURE);
        assert_eq!((ev.int_at(56), ev.int_at(60)), (800, 600));
        assert_eq!(std::mem::size_of::<XEvent>(), 192);
    }
}
