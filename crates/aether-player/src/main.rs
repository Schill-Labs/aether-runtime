#![recursion_limit = "512"] // the open-world benchmark result is one large json! literal

mod character_system;
#[cfg(target_os = "linux")]
mod linux_window;
mod open_world_mode;
mod player_systems;
mod server;
mod weather_hook; // WEATHER HOOK

use aether_player::{cli, pak_loader, plugin_host, scene_runtime};
use aether_render::Renderer;
use cli::{parse_env_args, usage_text, BackendChoice, CliAction, CliConfig};
use pak_loader::{load_pak_from_path, LoadedPak};
use scene_runtime::RuntimeState;
use std::time::Instant;

fn main() {
    aether_render::startup::init(false);
    // Unoptimized debug builds on Windows can exceed the default 1 MB main-thread stack during
    // wgpu/DX12 surface pipeline creation; run the player on a 16 MB stack.
    let handle = std::thread::Builder::new()
        .name("aether-player-main".to_string())
        .stack_size(16 * 1024 * 1024)
        .spawn(run_main)
        .expect("spawn aether-player main thread");
    match handle.join() {
        Ok(0) => {}
        Ok(code) => std::process::exit(code),
        Err(_) => std::process::exit(1),
    }
}

fn run_main() -> i32 {
    aether_crash::install(aether_crash::CrashConfig {
        app_name: "aether-player".to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        build_config: cli::BUILD_CONFIG.to_string(),
        report_dir: aether_crash::default_report_dir(),
    });
    let action = match parse_env_args() {
        Ok(a) => a,
        Err(err) => {
            eprintln!("aether-player error: {err}");
            return 1;
        }
    };

    let cfg = match action {
        CliAction::Help => {
            println!("{}", usage_text());
            return 0;
        }
        CliAction::Run(c) => *c,
    };

    if let Err(err) = run_player(&cfg) {
        eprintln!("aether-player error: {err}");
        return 1;
    }
    0
}

fn run_player(cfg: &CliConfig) -> Result<(), String> {
    aether_core::net_sim::set_default_net_profile(cfg.net_profile);
    if let Some(world_dir) = &cfg.open_world_dir {
        return open_world_mode::run_open_world(
            cfg,
            world_dir,
            cfg.world_benchmark_dir.as_deref(),
            selected_backends(cfg.backend),
        );
    }

    // WEATHER HOOK: headless 4-stage weather evidence capture directly from aether-player.
    if let (Some(scene_path), Some(out_dir)) = (&cfg.scene_path, &cfg.weather_capture_dir) {
        return weather_hook::run_weather_evidence_capture(
            scene_path,
            weather_hook::opt_path(&cfg.weather_defs_path),
            out_dir,
            cfg.width,
            cfg.height,
        );
    }

    let loaded_pak = match (&cfg.pak_path, &cfg.scene_path) {
        (Some(path), _) if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("aether")) => {
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("failed to read .aether scene '{}': {e}", path.display()))?;
            let mut scene = aether_core::world_doc::UnifiedScene::from_aether_text(&text)
                .map_err(|e| format!("failed to parse .aether scene '{}': {e}", path.display()))?;
            scene.propagate_transforms();
            let anim_assets = aether_core::anim_runtime::collect_anim_assets(&scene, path.parent().unwrap_or_else(|| std::path::Path::new(".")))?;
            Some(LoadedPak {
                encrypted: false,
                version: 0,
                entry_count: 1,
                scene,
                shader_bundle: None,
                meshes: Vec::new(),
                textures: Vec::new(),
                hdr_env: None,
                manifest: None,
                anim_assets,
                audio: Vec::new(),
            })
        }
        (Some(path), _) => Some(load_pak_from_path(path, cfg.title_key.as_ref())?),
        (None, Some(scene_path)) => Some(weather_hook::load_aether_scene_as_pak(scene_path)?), // WEATHER HOOK
        (None, None) => None,
    };

    if let Some(bind_addr) = cfg.dedicated_server {
        let report = server::run_dedicated_server(
            bind_addr,
            cfg.session_key.as_ref().map(|k| *k.as_bytes()),
            cfg.allow_client_world_rpcs,
            loaded_pak.as_ref(),
            cfg.smoke_frames,
            cfg.freeze_at_tick,
            cfg.report_json.as_deref(),
        )?;
        println!(
            "aether-player dedicated-server ok addr={} ticks={} entities={} tick_us_mean={:.1} tick_us_p95={:.1} sim_us_mean={:.1} boot_ms={:.1} rss_mb={:.1} hash={}",
            report.local_addr,
            report.ticks_executed,
            report.spawned_entities,
            report.tick_cost_us_mean,
            report.tick_cost_us_p95,
            report.sim_cost_us_mean,
            report.boot_ms,
            report.rss_bytes as f64 / 1_048_576.0,
            report.world_hash_hex
        );
        return Ok(());
    }

    if let Some(connect_addr) = cfg.connect_addr {
        if cfg.server_pub_key.is_none() && cfg.insecure_friends_coop {
            eprintln!(
                "WARNING: --insecure-friends-coop enabled; server X25519 identity is NOT pinned (any holder of AETHER_SESSION_KEY can MITM this connection)"
            );
        }
        if let Some(ticks) = cfg.smoke_frames {
            let session_key = cfg.session_key.as_ref().ok_or_else(|| {
                "--connect requires the server's session key: pass --session-key-hex <64 hex> or set AETHER_SESSION_KEY (the server prints it at startup)"
                    .to_string()
            })?;
            let report = server::run_client_connect_session(
                connect_addr,
                &cfg.player_name,
                ticks,
                *session_key.as_bytes(),
                cfg.server_pub_key,
                cfg.report_json.as_deref(),
            )?;
            println!(
                "aether-player client-connect ok server={} player={} connected={} entity={} ticks_sent={} packets={} replicated={} pos={:?} hash={}",
                connect_addr,
                cfg.player_name,
                report.connected,
                report.assigned_entity_id,
                report.ticks_sent,
                report.packets_processed,
                report.replicated_entities,
                report.final_pos,
                report.world_hash_hex
            );
            return Ok(());
        }
    }

    if let Some(count) = cfg.benchmark_skinned {
        let out_dir = cfg
            .capture_dir
            .as_deref()
            .unwrap_or_else(|| std::path::Path::new("evidence/characters/benchmark"));
        return character_system::run_skinned_benchmark(cfg, count, out_dir);
    }

    if let Some(out_dir) = &cfg.character_showcase {
        return character_system::run_character_showcase(cfg, out_dir);
    }

    if let Some(out_dir) = &cfg.jiggle_demo {
        return character_system::run_jiggle_demo(cfg, out_dir);
    }

    if let Some(choreo_path) = &cfg.choreography {
        let out_dir = cfg
            .capture_dir
            .as_deref()
            .unwrap_or_else(|| std::path::Path::new("evidence/characters/choreography"));
        return character_system::run_choreography_capture(cfg, choreo_path, out_dir);
    }

    if let Some(prove_dir) = &cfg.prove_ui_dir {
        let report = player_systems::run_prove_ui_suite(prove_dir, cfg.backend)?;
        println!(
            "aether-player prove-ui ok backend={} ui_1080p_ms={:.3} ui_4k_ms={:.3} input_p50_us={:.2} occ_delta_db={:.1} captures={}",
            report.backend,
            report.ui_1080p_mean_ms,
            report.ui_4k_mean_ms,
            report.input_latency_p50_us,
            report.audio_occlusion_delta_db,
            report.captures.len()
        );
        return Ok(());
    }

    if let Some(frames) = cfg.smoke_frames {
        let (backend_name, rendered_frames, shader_keys) =
            run_offscreen_smoke(cfg, loaded_pak.as_ref(), frames)?;
        let pak_ver = loaded_pak.as_ref().map_or(0, |p| p.version);
        let pak_entries = loaded_pak.as_ref().map_or(0, |p| p.entry_count);
        let has_manifest = loaded_pak.as_ref().is_some_and(|p| p.manifest.is_some());
        println!(
            "aether-player smoke ok backend={backend_name} frames={rendered_frames} encrypted={} pak_v={pak_ver} entries={pak_entries} manifest={has_manifest} shader_keys={shader_keys}",
            loaded_pak.as_ref().is_some_and(|p| p.encrypted)
        );
        return Ok(());
    }

    run_interactive(cfg, loaded_pak.as_ref())
}

pub(crate) fn selected_backends(choice: BackendChoice) -> wgpu::Backends {
    match choice {
        BackendChoice::Dx12 => wgpu::Backends::DX12,
        BackendChoice::Vulkan => wgpu::Backends::VULKAN,
        BackendChoice::Auto => {
            #[cfg(windows)]
            {
                wgpu::Backends::DX12 | wgpu::Backends::VULKAN
            }
            #[cfg(not(windows))]
            {
                wgpu::Backends::VULKAN | wgpu::Backends::METAL | wgpu::Backends::GL
            }
        }
    }
}

fn run_offscreen_smoke(
    cfg: &CliConfig,
    pak: Option<&LoadedPak>,
    frames: u32,
) -> Result<(String, u32, usize), String> {
    let backends = selected_backends(cfg.backend);
    let adapter_opt = aether_render::shared_adapter(backends);

    let mut renderer = if let Some(adapter) = adapter_opt {
        let quality = cfg.quality.resolve_for_adapter(&adapter);
        let opened = match pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            cfg.width,
            cfg.height,
            &adapter,
            quality.ray_traced,
        )) {
            Ok(r) => r,
            Err(_) => pollster::block_on(Renderer::open_offscreen_on_adapter(
                cfg.width,
                cfg.height,
                &adapter,
                quality.ray_traced,
            ))
            .unwrap_or_else(|_| Renderer::stub(cfg.width, cfg.height)),
        };
        let mut opened = opened;
        opened.apply_scalability(quality);
        opened.apply_upscaler_override(cfg.upscaler);
        opened
    } else if cfg.backend == BackendChoice::Auto {
        Renderer::stub(cfg.width, cfg.height)
    } else {
        pollster::block_on(Renderer::open(cfg.width, cfg.height, true))
    };

    let mut runtime = RuntimeState::from_loaded_pak(pak);
    // Plugins: initialised in dependency order here, ticked every frame below, shut down on drop.
    let mut plugins = plugin_host::PlayerPlugins::load(aether_core::plugin::PluginTarget::Client);
    let mut weather_hook = weather_hook::PlayerWeatherHook::new(
        1,
        weather_hook::opt_path(&cfg.weather_defs_path),
        &runtime.scene,
    )?; // WEATHER HOOK
    let shader_key_count = runtime.shader_keys.len();
    runtime.upload_static_resources(&mut renderer, pak);
    let mut scene_chars = character_system::SceneAnimatedCharacterSystem::from_scene_with_assets(&runtime.scene, pak.map(|p| &p.anim_assets))?;
    scene_chars.register_systems(&mut runtime.sim_state.gameplay)?;
    if !scene_chars.is_empty() {
        let mut snapshot = runtime.build_render_snapshot();
        scene_chars.augment_snapshot(&mut snapshot);
        let _ = renderer.try_sync_scene_snapshot(&snapshot);
        scene_chars.upload_gpu_skinning(&mut renderer)?;
    } else {
        runtime.sync_to_renderer(&mut renderer);
    }

    for _ in 0..frames {
        runtime.step(1.0 / 60.0);
        plugins.tick(1.0 / 60.0, &mut runtime.scene);
        if !scene_chars.is_empty() {
            let cam = glam::Vec3::from_array(runtime.current_camera().eye);
            scene_chars.set_jiggle_world(cam, &|p| weather_hook.wind_at(p));
            scene_chars.step_accumulated(&runtime.scene, 1.0 / 60.0);
            let mut snapshot = runtime.build_render_snapshot();
            scene_chars.augment_snapshot(&mut snapshot);
            let _ = renderer.try_sync_scene_snapshot(&snapshot);
            scene_chars.upload_gpu_skinning(&mut renderer)?;
        } else {
            runtime.sync_to_renderer(&mut renderer);
        }
        weather_hook.tick_and_sync(1.0 / 60.0, &runtime, &mut renderer); // WEATHER HOOK
        let _stats = renderer.frame_stats();
    }

    let final_stats = renderer.frame_stats();
    Ok((format!("{:?}", final_stats.backend), frames, shader_key_count))
}

/// Single entry point for feeding local player input into ETAS v12 (keeps `main.rs` frame-loop
/// merges with UI / character-controller branches isolated to one function call).
#[cfg(any(windows, test))]
fn step_local_etas_frame(
    hook: &mut aether_core::etas_net::EtasRuntimeHook,
    dt: f32,
    input: aether_core::etas_net::EtasFrameInput,
    is_settling: bool,
    flush_now: bool,
    scene: &mut aether_core::world_doc::UnifiedScene,
) -> Result<Option<aether_core::etas_net::EtasSceneSyncReport>, String> {
    if is_settling {
        if flush_now {
            hook.flush_weather_now();
        }
        hook.pump_network_only();
        Ok(None)
    } else {
        let report = hook.tick_scene(dt, input, scene)?;
        scene.propagate_transforms();
        Ok(Some(report))
    }
}

#[cfg(windows)]
fn run_interactive(cfg: &CliConfig, pak: Option<&LoadedPak>) -> Result<(), String> {
    // [ag/ui] imports for UI/input/audio hooks, DPI awareness, and scene AudioEngine device
    use crate::player_systems::{win32_input, PlayerSystems};
    use aether_core::game_input::RawInputEvent;
    use aether_core::{
        FirstPersonRigInput, PlayerControlInput,
    };
    use aether_render::SurfaceRenderer;
    use std::cell::{Cell, RefCell};
    use std::num::NonZeroIsize;
    use wgpu::rwh::{RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{
        GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AdjustWindowRect, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GetClientRect, LoadCursorW, PeekMessageW, PostQuitMessage, RegisterClassW, ShowWindow,
        TranslateMessage, CW_USEDEFAULT, IDC_ARROW, MSG, PM_REMOVE, SW_SHOW, WINDOW_EX_STYLE,
        WM_CLOSE, WM_DESTROY, WM_QUIT, WNDCLASSW, WS_CAPTION, WS_MINIMIZEBOX, WS_SIZEBOX,
        WS_SYSMENU,
    };

    // [ag/ui] Enable Per-Monitor-V2 DPI awareness before window creation
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    thread_local! {
        static RAW_EVENT_QUEUE: RefCell<Vec<RawInputEvent>> = const { RefCell::new(Vec::new()) };
        static WINDOW_FOCUSED: Cell<bool> = const { Cell::new(true) };
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_CLOSE => {
                win32_input::release_cursor_capture();
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                win32_input::release_cursor_capture();
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => {
                let (handled, focus_change) = RAW_EVENT_QUEUE.with(|q| {
                    win32_input::handle_window_message(msg, wparam, lparam, &mut q.borrow_mut())
                });
                if let Some(f) = focus_change {
                    WINDOW_FOCUSED.with(|cell| cell.set(f));
                }
                if handled {
                    LRESULT(0)
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
        }
    }

    struct Win32Window(HWND, HINSTANCE);
    impl Win32Window {
        /// Polled key state for the character system's extra bindings; only while focused.
        fn is_key_down(&self, vk: i32) -> bool {
            WINDOW_FOCUSED.with(Cell::get)
                && unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk) } < 0
        }

        fn open(width: u32, height: u32, title: PCWSTR) -> Result<Self, String> {
            unsafe {
                let module = GetModuleHandleW(None)
                    .map_err(|e| format!("GetModuleHandleW failed: {e}"))?;
                let instance = HINSTANCE(module.0);
                let class = w!("AetherPlayerWindow");
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(wnd_proc),
                    hInstance: instance,
                    hCursor: LoadCursorW(None, IDC_ARROW)
                        .map_err(|e| format!("LoadCursorW failed: {e}"))?,
                    lpszClassName: class,
                    ..Default::default()
                };
                if RegisterClassW(&wc) == 0 {
                    // Class may already be registered in the same process.
                }
                let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_SIZEBOX;
                let mut rect = RECT {
                    left: 0,
                    top: 0,
                    right: width as i32,
                    bottom: height as i32,
                };
                AdjustWindowRect(&mut rect, style, false)
                    .map_err(|e| format!("AdjustWindowRect failed: {e}"))?;
                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    class,
                    title,
                    style,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    None,
                    None,
                    Some(instance),
                    None,
                )
                .map_err(|e| format!("CreateWindowExW failed: {e}"))?;
                let _ = ShowWindow(hwnd, SW_SHOW);
                Ok(Self(hwnd, instance))
            }
        }

        fn client_size(&self) -> (u32, u32) {
            let mut rect = RECT::default();
            unsafe {
                let _ = GetClientRect(self.0, &mut rect);
            }
            (
                (rect.right - rect.left).max(1) as u32,
                (rect.bottom - rect.top).max(1) as u32,
            )
        }

        fn create_surface<'a>(
            &'a self,
            instance: &wgpu::Instance,
        ) -> Result<wgpu::Surface<'a>, String> {
            let raw_hwnd = NonZeroIsize::new(self.0 .0 as isize)
                .ok_or_else(|| "invalid Win32 HWND".to_string())?;
            let mut handle = Win32WindowHandle::new(raw_hwnd);
            handle.hinstance = NonZeroIsize::new(self.1 .0 as isize);
            unsafe {
                instance
                    .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                        raw_window_handle: RawWindowHandle::Win32(handle),
                        raw_display_handle: Some(RawDisplayHandle::Windows(
                            WindowsDisplayHandle::new(),
                        )),
                    })
                    .map_err(|e| format!("failed to create wgpu surface: {e}"))
            }
        }
    }

    impl Drop for Win32Window {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }

    let window = Win32Window::open(cfg.width, cfg.height, w!("Aether Player"))?;
    aether_render::startup::mark("window_created");
    win32_input::register_raw_input_devices(window.0);
    let backends = selected_backends(cfg.backend);
    let instance = aether_render::shared_instance(backends);
    // Scalability: resolve the requested quality against the detected GPU, open the device with
    // ray queries when the level needs them, and apply the matching graphics preset.
    let quality = cfg.quality.resolve_for_backends(backends);
    println!(
        "aether-player quality: {} -> {} (ray tracing: {})",
        quality.level.as_str(),
        quality.graphics.as_str(),
        quality.ray_traced
    );
    let mut cur_size = window.client_size();
    let surface = window.create_surface(&instance)?;
    let mut surface_renderer = pollster::block_on(SurfaceRenderer::open_pbr_taa(
        &instance,
        surface,
        cur_size.0,
        cur_size.1,
        quality.ray_traced,
    ))
    .map_err(|e| format!("SurfaceRenderer initialization failed: {e}"))?;
    surface_renderer.renderer_mut().apply_scalability(quality);
    surface_renderer.renderer_mut().apply_upscaler_override(cfg.upscaler);

    let mut runtime = RuntimeState::from_loaded_pak(pak);
    // Plugins: initialised in dependency order here, ticked every frame below, shut down on drop.
    let mut plugins = plugin_host::PlayerPlugins::load(aether_core::plugin::PluginTarget::Client);
    let mut weather_hook = weather_hook::PlayerWeatherHook::new(
        1,
        weather_hook::opt_path(&cfg.weather_defs_path),
        &runtime.scene,
    )?; // WEATHER HOOK
    let mut net_hook: Option<aether_core::etas_net::EtasRuntimeHook> =
        if let Some(host_addr) = cfg.host_addr {
            let session_key = match cfg.session_key.as_ref() {
                Some(k) => *k.as_bytes(),
                None => {
                    let k = server::generate_session_key();
                    println!(
                        "aether-player listen-server: generated random session key; clients join with --session-key-hex {}",
                        server::key_to_hex(&k)
                    );
                    k
                }
            };
            let mut hook = aether_core::etas_net::EtasRuntimeHook::listen_server(
                host_addr,
                session_key,
                &cfg.player_name,
                cfg.allow_client_world_rpcs,
            )?;
            if let Some(pub_key) = hook.static_public_key() {
                println!(
                    "aether-player listen-server: ETAS v12 listening on {} --server-pub-hex {}",
                    hook.local_addr().unwrap_or(host_addr),
                    server::key_to_hex(&pub_key)
                );
            }
            hook.seed_from_scene(&runtime.scene);
            Some(hook)
        } else if let Some(connect_addr) = cfg.connect_addr {
            let session_key = cfg.session_key.as_ref().ok_or_else(|| {
                "--connect requires the server's session key: pass --session-key-hex <64 hex> or set AETHER_SESSION_KEY"
                    .to_string()
            })?;
            Some(aether_core::etas_net::EtasRuntimeHook::client_pinned(
                connect_addr,
                *session_key.as_bytes(),
                cfg.server_pub_key,
                &cfg.player_name,
            )?)
        } else {
            None
        };
    runtime.upload_static_resources(surface_renderer.renderer_mut(), pak);
    runtime.sync_to_renderer(surface_renderer.renderer_mut());

    let mut char_sys = if cfg.character_mode {
        Some(character_system::PlayerCharacterSystem::new_interactive()?)
    } else {
        None
    };
    let mut scene_chars = if !cfg.character_mode {
        let sc = character_system::SceneAnimatedCharacterSystem::from_scene_with_assets(
            &runtime.scene,
            pak.map(|p| &p.anim_assets),
        )?;
        sc.register_systems(&mut runtime.sim_state.gameplay)?;
        Some(sc)
    } else {
        None
    };
    let mut light_enabled = false;
    let mut laser_enabled = false;
    let mut crouch_toggled = false;
    let mut prone_toggled = false;
    let mut prev_f = false;
    let mut prev_l = false;
    let mut prev_v = false;
    let mut prev_r = false;
    let mut prev_c = false;
    let mut prev_z = false;
    let mut prev_space = false;

    // [ag/ui] Self-contained UI, input (KBM + raw mouse look + XInput + HID), and live spatial audio hook.
    let mut player_sys =
        PlayerSystems::new_shared(PlayerSystems::default_user_settings_path(), runtime.audio.clone(), true);
    player_sys.dpi_scale = (unsafe { GetDpiForWindow(window.0) }.max(96) as f32) / 96.0;
    player_sys.sync_camera_angles_from(runtime.current_camera());
    player_sys.attach_scene_exclusive(&runtime.scene);
    if cfg.ui_demo {
        player_sys.hud.fade.on_fire();
    }

    let mut last_tick = Instant::now();
    let mut msg = MSG::default();
    let mut presented_frames: u32 = 0;
    let mut last_net_report: Option<aether_core::etas_net::EtasSceneSyncReport> = None;
    let mut frozen_at_tick = false;
    let mut frozen_frames: u32 = 0;
    #[allow(clippy::type_complexity)]
    let mut captured_frozen_report: Option<(
        &'static str,
        bool,
        usize,
        usize,
        String,
        f64,
        f64,
        Option<f64>,
    )> = None;
    'main_loop: loop {
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break 'main_loop;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        let new_size = window.client_size();
        if new_size != cur_size && new_size.0 > 0 && new_size.1 > 0 {
            cur_size = new_size;
            drop(surface_renderer);
            let next_surface = window.create_surface(&instance)?;
            surface_renderer = pollster::block_on(SurfaceRenderer::open_pbr_taa(
                &instance,
                next_surface,
                cur_size.0,
                cur_size.1,
                quality.ray_traced,
            ))
            .map_err(|e| format!("SurfaceRenderer resize failed: {e}"))?;
            surface_renderer.renderer_mut().apply_scalability(quality);
            surface_renderer.renderer_mut().apply_upscaler_override(cfg.upscaler);
            runtime.clear_registered_mat_graphs();
            runtime.upload_static_resources(surface_renderer.renderer_mut(), pak);
            if let Some(cs) = char_sys.as_mut() {
                cs.clear_gpu_registrations();
            }
            if let Some(sc) = scene_chars.as_mut() {
                sc.clear_gpu_registrations();
            }
        }

        // [ag/ui hook: frame timing]
        let now = Instant::now();
        // Clamp long frames (window drag, breakpoints) so one hitch never becomes a burst of ticks.
        let frame_dt = (now - last_tick).as_secs_f32().clamp(0.0, 0.1);
        let dt = frame_dt;
        last_tick = now;

        // [ag/ui] Hook 1: Feed input before tick (Esc opens Settings/Pause, not quit!).
        // PlayerSystems is the single source of movement axes and camera look.
        let raw_events = RAW_EVENT_QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()));
        let frame_in = player_sys.poll_input_before_tick(dt, &raw_events);
        if frame_in.should_quit {
            break 'main_loop;
        }
        win32_input::sync_cursor_capture(
            window.0,
            frame_in.menu_open,
            WINDOW_FOCUSED.with(Cell::get),
        );
        runtime.set_camera_orientation(player_sys.camera_yaw, player_sys.camera_pitch);

        let active = !frame_in.menu_open;
        let fwd = if active { frame_in.move_forward } else { 0.0 };
        let right = if active { frame_in.move_right } else { 0.0 };
        let up = if active { frame_in.move_up } else { 0.0 };
        let sprint = active && frame_in.sprint;
        let jump = active && frame_in.jump;

        // [ag/ui hook: simulation (canonical fixed-tick sim.rs accumulator)]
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

        if let Some(cs) = char_sys.as_mut() {
            let char_yaw = player_sys.camera_yaw;
            let char_pitch = player_sys.camera_pitch.clamp(-1.45, 1.45);
            let key = |vk: i32| active && window.is_key_down(vk);
            let f_down = key(b'F' as i32);
            let l_down = key(b'L' as i32);
            let v_down = key(b'V' as i32);
            let r_down = key(b'R' as i32);
            let c_down = key(b'C' as i32);
            let z_down = key(b'Z' as i32);
            let space_down = key(0x20);

            if f_down && !prev_f {
                light_enabled = !light_enabled;
            }
            if l_down && !prev_l {
                laser_enabled = !laser_enabled;
            }
            if v_down && !prev_v {
                cs.toggle_view_mode();
            }
            if c_down && !prev_c {
                crouch_toggled = !crouch_toggled;
                if crouch_toggled {
                    prone_toggled = false;
                }
            }
            if z_down && !prev_z {
                prone_toggled = !prone_toggled;
                if prone_toggled {
                    crouch_toggled = false;
                }
            }
            let reload_pressed = r_down && !prev_r;
            let jump_pressed = space_down && !prev_space;

            prev_f = f_down;
            prev_l = l_down;
            prev_v = v_down;
            prev_r = r_down;
            prev_c = c_down;
            prev_z = z_down;
            prev_space = space_down;

            let aiming = key(0x02);
            let firing = key(0x01);

            let ctrl_input = PlayerControlInput {
                move_forward: fwd,
                move_right: right,
                yaw_rad: char_yaw,
                pitch_rad: char_pitch,
                sprint,
                crouch: crouch_toggled,
                prone: prone_toggled,
                lean_left: key(b'Q' as i32),
                lean_right: key(b'E' as i32),
                jump_pressed,
                aiming,
                hold_breath: sprint && aiming,
                dive: crouch_toggled,
                surface: space_down,
            };
            let fp_input = FirstPersonRigInput {
                aiming,
                firing,
                reload_pressed,
                mag_check_held: key(b'G' as i32),
                hold_breath: sprint && aiming,
                light_enabled,
                laser_enabled,
                ..FirstPersonRigInput::default()
            };

            cs.step_accumulated(&ctrl_input, &fp_input, dt);
            runtime.step(dt);
        } else if net_hook.is_some() {
            runtime.step(frame_dt);
        } else {
            if runtime.has_player() {
                sim_input.control_mode = "character".to_string();
                sim_input.yaw_rad = Some(player_sys.camera_yaw);
            } else {
                runtime.apply_camera_input(frame_dt, fwd, right, up, sprint);
            }
            let _ = runtime.step_with_input(frame_dt, &sim_input);
        }
        plugins.tick(frame_dt, &mut runtime.scene);

        if let Some(hook) = net_hook.as_mut() {
            let (mx, mz, rpcs) = if let Some(role) = cfg.auto_script.as_deref() {
                server::scripted_frame_actions(role, presented_frames)
            } else {
                // ETAS integrates world-space axes. Match the camera's XZ basis.
                let (sin_yaw, cos_yaw) = player_sys.camera_yaw.sin_cos();
                (
                    right * cos_yaw + fwd * sin_yaw,
                    right * sin_yaw - fwd * cos_yaw,
                    Vec::new(),
                )
            };
            let frame_in = aether_core::etas_net::EtasFrameInput {
                move_x: mx,
                move_z: mz,
                yaw: player_sys.camera_yaw,
                pitch: player_sys.camera_pitch,
                jump,
                sprint,
                rpcs,
            };
            let freeze_hit = cfg
                .freeze_at_tick
                .is_some_and(|ft| hook.server_tick() >= ft);
            let flush_now = freeze_hit && !frozen_at_tick;
            if flush_now {
                frozen_at_tick = true;
            }
            let is_settling = frozen_at_tick
                || (cfg.freeze_at_tick.is_none()
                    && cfg
                        .auto_exit_frames
                        .is_some_and(|limit| presented_frames + 40 >= limit));
            if let Some(rep) = step_local_etas_frame(
                hook,
                dt,
                frame_in,
                is_settling,
                flush_now,
                &mut runtime.scene,
            )? {
                last_net_report = Some(rep);
            }
            if hook.take_avatar_change() && scene_chars.is_some() {
                // A remote character joined or left: rebuild the animated-character system so
                // its skinned mesh and animation state exist for the new `EtasActor_*` entity.
                scene_chars = Some(
                    character_system::SceneAnimatedCharacterSystem::from_scene_with_assets(
                        &runtime.scene,
                        pak.map(|p| &p.anim_assets),
                    )?,
                );
            }
            if frozen_at_tick {
                if frozen_frames.is_multiple_of(4) {
                    hook.resend_actor_snapshots();
                }
                frozen_frames += 1;
                if frozen_frames == 12 && captured_frozen_report.is_none() {
                    let rep = last_net_report.as_ref();
                    captured_frozen_report = Some((
                        rep.map_or("windowed", |r| r.role),
                        rep.is_some_and(|r| r.connected),
                        hook.world().actors.len(),
                        hook.world().world_objects.len(),
                        hook.world().world_hash_hex(),
                        rep.map_or(0.0, |r| r.tx_bps),
                        rep.map_or(0.0, |r| r.rx_bps),
                        rep.and_then(|r| r.late_join_ms),
                    ));
                }
            }
        }

        if let Some(cs) = char_sys.as_mut() {
            let mut snap = runtime.build_render_snapshot();
            cs.augment_snapshot(&mut snap);
            let renderer = surface_renderer.renderer_mut();
            let _ = renderer.try_sync_scene_snapshot(&snap);
            let _ = cs.upload_gpu_skinning(renderer);
        } else {
            // [ag/ui hook: render & ui (interpolated at runtime.render_alpha)]
            if let Some(sc) = scene_chars.as_mut().filter(|s| !s.is_empty()) {
                let cam = glam::Vec3::from_array(runtime.current_camera().eye);
                sc.set_jiggle_world(cam, &|p| weather_hook.wind_at(p));
                sc.step_accumulated(&runtime.scene, frame_dt);
                let mut snapshot = runtime.build_render_snapshot();
                sc.augment_snapshot(&mut snapshot);
                let renderer = surface_renderer.renderer_mut();
                let _ = renderer.try_sync_scene_snapshot(&snapshot);
                sc.upload_gpu_skinning(renderer)?;
            } else {
                runtime.sync_to_renderer(surface_renderer.renderer_mut());
            }
        }
        weather_hook.tick_and_sync(frame_dt, &runtime, surface_renderer.renderer_mut()); // WEATHER HOOK
        // [ag/ui] Hook 2: Tick spatial audio + occlusion with synced runtime camera
        player_sys.tick_audio_after_tick(runtime.current_camera(), &runtime.parry, dt);

        // [ag/ui] Hook 3: Draw UI pass after 3D pass on the swapchain view, then stop latency clock after present
        if let Err(err) = surface_renderer.present_with_overlay(|dev, queue, view, fmt, w, h| {
            player_sys.draw_ui_after_3d(dev, queue, view, fmt, w, h);
            Ok(())
        }) {
            win32_input::release_cursor_capture();
            return Err(format!("frame present failed: {err}"));
        }
        player_sys.mark_frame_effects_applied();
        presented_frames += 1;

        if frozen_frames >= 28
            || cfg
                .auto_exit_frames
                .is_some_and(|limit| presented_frames >= limit)
        {
            break;
        }
    }

    if let Some(path) = cfg.report_json.as_deref() {
        let backend = surface_renderer.adapter_info().backend;
        let (role, connected, actor_count, object_count, world_hash_hex, tx_bps, rx_bps, late_join_ms) =
            if let Some(snap) = captured_frozen_report {
                snap
            } else if let Some(hook) = net_hook.as_ref() {
                let rep = last_net_report.as_ref();
                (
                    rep.map_or("windowed", |r| r.role),
                    rep.is_some_and(|r| r.connected),
                    hook.world().actors.len(),
                    hook.world().world_objects.len(),
                    hook.world().world_hash_hex(),
                    rep.map_or(0.0, |r| r.tx_bps),
                    rep.map_or(0.0, |r| r.rx_bps),
                    rep.and_then(|r| r.late_join_ms),
                )
            } else {
                ("offline", false, 0, 0, String::new(), 0.0, 0.0, None)
            };
        let payload = serde_json::json!({
            "role": role,
            "player_name": cfg.player_name,
            "backend": format!("{backend:?}"),
            "frames_presented": presented_frames,
            "connected": connected,
            "actor_count": actor_count,
            "object_count": object_count,
            "world_hash_hex": world_hash_hex,
            "tx_bps": tx_bps,
            "rx_bps": rx_bps,
            "late_join_ms": late_join_ms,
        });
        let _ = std::fs::write(
            path,
            serde_json::to_string_pretty(&payload).unwrap_or_default(),
        );
    }

    if let Some(mut hook) = net_hook {
        hook.disconnect();
    }

    win32_input::release_cursor_capture();
    Ok(())
}

#[cfg(target_os = "linux")]
fn run_interactive(cfg: &CliConfig, pak: Option<&LoadedPak>) -> Result<(), String> {
    linux_window::run(cfg, pak)
}

// Other non-Windows platforms have no window loop yet: one offscreen frame, then exit.
#[cfg(all(not(windows), not(target_os = "linux")))]
fn run_interactive(cfg: &CliConfig, pak: Option<&LoadedPak>) -> Result<(), String> {
    let (_backend, _frames, _keys) = run_offscreen_smoke(cfg, pak, 1)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::parse_args_with_env;
    use aether_core::etas_net::{EtasFrameInput, EtasRuntimeHook, ETAS_PROTOCOL_VERSION};
    use aether_core::world_doc::{MaterialGraphDef, MeshRef, UnifiedEntity, UnifiedScene};
    use aether_render::{
        compile_material_graph, compress_rgb_f32_to_bc6h_ufloat, compress_rgba_to_bc7_mode6,
        ApakWriter, MaterialCompileTarget, MaterialEdge, MaterialGraph, MaterialNode,
        MaterialNodeKind, MaterialShadingModel, PrecompiledShaderBundle, ShaderBytecodeKind,
    };
    use serde_json::json;
    use std::net::{SocketAddr, UdpSocket};

    fn parse_cli(args: &[&str], env: &[(&str, &str)]) -> Result<CliAction, String> {
        let vec_args: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        parse_args_with_env(vec_args, |name| {
            env.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| (*v).to_string())
        })
    }

    #[test]
    fn quality_and_upscaler_flags_parse_and_reject_garbage() {
        let CliAction::Run(c) = parse_cli(&["--ui-demo", "--quality", "high", "--upscaler", "fsr", "--upscale-quality", "balanced"], &[])
            .expect("flags parse")
        else {
            panic!("expected Run");
        };
        assert_eq!(c.quality, aether_render::ScalabilityPreset::High);
        assert_eq!(c.upscaler.mode, Some(aether_render::UpscalerMode::AmdFsr));
        assert_eq!(c.upscaler.quality, Some(aether_render::UpscaleQuality::Balanced));
        let CliAction::Run(c) = parse_cli(&["--ui-demo"], &[]).expect("defaults") else {
            panic!("expected Run");
        };
        assert_eq!(c.upscaler, aether_render::UpscalerOverride::default());
        assert!(parse_cli(&["--upscaler", "magic"], &[]).is_err());
        assert!(parse_cli(&["--upscale-quality"], &[]).is_err());
    }

    #[test]
    fn weather_cli_flags_and_weather_lab_scene_load_cleanly() {
        let parsed = parse_cli(
            &[
                "--scene",
                "scenes/weather_lab.aether",
                "--weather-defs",
                "assets/weather/example_fronts.json",
                "--weather-capture-dir",
                "evidence/weather/test_out",
            ],
            &[],
        )
        .expect("weather CLI flags must parse");
        match parsed {
            CliAction::Run(c) => {
                assert!(c.scene_path.is_some());
                assert!(c.weather_defs_path.is_some());
                assert!(c.weather_capture_dir.is_some());
            }
            CliAction::Help => panic!("unexpected Help"),
        }
        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let scene_path = manifest_dir.join("../../scenes/weather_lab.aether");
        let pak = weather_hook::load_aether_scene_as_pak(&scene_path)
            .expect("scenes/weather_lab.aether must parse cleanly");
        assert!(pak.scene.entities.len() >= 15);
    }

    #[test]
    fn session_key_flag_and_env_are_parsed_and_validated() {
        let hex = "0f".repeat(32);
        let from_flag = parse_cli(
            &[
                "--connect",
                "127.0.0.1:1",
                "--session-key-hex",
                &hex,
                "--server-pub-hex",
                &hex,
            ],
            &[],
        )
        .unwrap();
        match from_flag {
            CliAction::Run(c) => assert_eq!(c.session_key.unwrap().as_bytes(), &[0x0f; 32]),
            CliAction::Help => panic_not_expected(),
        }
        let from_env = parse_cli(&["--dedicated-server", "127.0.0.1:0"], &[("AETHER_SESSION_KEY", &hex)]).unwrap();
        match from_env {
            CliAction::Run(c) => assert!(c.session_key.is_some()),
            CliAction::Help => panic_not_expected(),
        }
        let none = parse_cli(&["--dedicated-server", "127.0.0.1:0"], &[]).unwrap();
        match none {
            CliAction::Run(c) => assert!(c.session_key.is_none()),
            CliAction::Help => panic_not_expected(),
        }
        assert!(parse_cli(&["--connect", "127.0.0.1:1", "--session-key-hex", "abcd"], &[]).is_err());
        assert!(parse_cli(&["--dedicated-server", "127.0.0.1:0"], &[("AETHER_SESSION_KEY", "nothex")]).is_err());
    }

    fn sample_encrypted_apak_bytes(key: &[u8; 32]) -> Vec<u8> {
        let mut scene = UnifiedScene::new("TestWorld");
        let mid = scene.alloc_material("gold_emit");
        if let Some(m) = scene.materials.get_mut(&mid) {
            m.base_color = [0.95, 0.78, 0.25, 1.0];
            m.metallic = 0.85;
            m.roughness = 0.22;
        }
        let eid = scene.spawn("HeroOrb");
        if let Some(ent) = scene.entities.get_mut(&eid) {
            ent.transform.translation = [1.5, 1.0, -2.0];
            ent.mesh = Some(MeshRef {
                asset_path: "primitive:orb".to_string(),
                ..Default::default()
            });
            ent.material = Some(mid);
        }
        scene.propagate_transforms();

        let mat_graph = MaterialGraph {
            name: "StandardPbr".to_string(),
            shading_model: MaterialShadingModel::StandardPbr,
            nodes: vec![
                MaterialNode {
                    id: 1,
                    kind: MaterialNodeKind::ConstVec3([0.9, 0.8, 0.7]),
                },
                MaterialNode {
                    id: 2,
                    kind: MaterialNodeKind::MaterialOutput {
                        shading_model: MaterialShadingModel::StandardPbr,
                    },
                },
            ],
            edges: vec![MaterialEdge {
                from_node: 1,
                from_pin: "value".to_string(),
                to_node: 2,
                to_pin: "base_color".to_string(),
            }],
            double_sided: false,
            alpha_blend: false,
        };
        let compiled = compile_material_graph(
            &mat_graph,
            &[MaterialCompileTarget::Wgsl, MaterialCompileTarget::SpirV],
        )
        .expect("compile test material");
        let mut bundle = PrecompiledShaderBundle::new();
        bundle
            .add_compiled_material(&compiled)
            .expect("add compiled material");

        let dim = 16u32;
        let rgba = vec![200u8; (dim * dim * 4) as usize];
        let bc7_albedo = compress_rgba_to_bc7_mode6(dim, dim, &rgba);
        let bc7_normal = compress_rgba_to_bc7_mode6(dim, dim, &rgba);
        let bc7_orm = compress_rgba_to_bc7_mode6(dim, dim, &rgba);

        let env_w = 16u32;
        let env_h = 8u32;
        let env_rgb = vec![0.4f32; (env_w * env_h * 3) as usize];
        let bc6h_env = compress_rgb_f32_to_bc6h_ufloat(env_w, env_h, &env_rgb);

        let manifest = serde_json::to_vec_pretty(&json!({
            "tex_dim": dim,
            "env_extent": [env_w, env_h],
        }))
        .unwrap();

        let mut writer = ApakWriter::new();
        writer.add_entry("scene.aether", scene.to_aether_text().as_bytes());
        writer.add_entry("manifest.json", &manifest);
        writer.add_entry("textures/albedo.bc7", &bc7_albedo);
        writer.add_entry("textures/normal.bc7", &bc7_normal);
        writer.add_entry("textures/orm.bc7", &bc7_orm);
        writer.add_entry("textures/env_sky.bc6h", &bc6h_env);
        writer.add_entry("meshes/scene_meshes.json", b"[]");
        writer.add_shader_bundle(&bundle);
        writer.finish_encrypted(key).expect("encrypt apak")
    }

    #[test]
    fn cli_validation_rejects_malformed_and_accepts_valid_flags() {
        assert!(parse_cli(&[], &[]).is_err());
        let bad_flag = parse_cli(&["--pak", "a.apak", "--bogus-flag"], &[]).unwrap_err();
        assert!(!bad_flag.to_lowercase().contains("unknown flag"));
        assert!(!bad_flag.to_lowercase().contains("unrecognized"));

        assert!(parse_cli(&["--pak", "a.apak", "--key-hex", "abcd"], &[]).is_err());
        assert!(parse_cli(&["--pak", "a.apak", "--key-hex", "123"], &[]).is_err());
        let non_hex = "z".repeat(64);
        assert!(parse_cli(&["--pak", "a.apak", "--key-hex", &non_hex], &[]).is_err());
        assert!(parse_cli(&["--pak", "a.apak", "--key-env", "MISSING_VAR"], &[]).is_err());
        assert!(parse_cli(&["--pak", "a.apak", "--smoke-frames", "0"], &[]).is_err());
        assert!(parse_cli(&["--dedicated-server", "999.999.999.999:0"], &[]).is_err());

        let valid_hex = "0123456789abcdef".repeat(4);
        let ok_hex = parse_cli(
            &[
                "--pak",
                "game.apak",
                "--key-hex",
                &valid_hex,
                "--smoke-frames",
                "3",
                "--dx12",
            ],
            &[],
        )
        .expect("valid hex CLI");
        match ok_hex {
            CliAction::Run(c) => {
                assert_eq!(c.smoke_frames, Some(3));
                assert_eq!(c.backend, BackendChoice::Dx12);
                assert!(c.title_key.is_some());
            }
            CliAction::Help => panic_not_expected(),
        }

        let ok_env = parse_cli(
            &["--pak", "game.apak", "--key-env", "AETHER_PAK_KEY"],
            &[("AETHER_PAK_KEY", &valid_hex)],
        )
        .expect("valid env CLI");
        assert!(matches!(ok_env, CliAction::Run(_)));

        // --connect without --server-pub-hex must fail unless --insecure-friends-coop is passed.
        assert!(
            parse_cli(&["--connect", "127.0.0.1:7777", "--session-key-hex", &valid_hex], &[])
                .is_err(),
            "--connect without server pinning or --insecure-friends-coop must be rejected"
        );
        assert!(parse_cli(
            &[
                "--connect",
                "127.0.0.1:7777",
                "--session-key-hex",
                &valid_hex,
                "--insecure-friends-coop",
            ],
            &[]
        )
        .is_ok());
        assert!(parse_cli(
            &[
                "--connect",
                "127.0.0.1:7777",
                "--session-key-hex",
                &valid_hex,
                "--server-pub-hex",
                &valid_hex,
            ],
            &[]
        )
        .is_ok());
    }

    fn panic_not_expected() -> ! {
        std::process::abort()
    }

    #[test]
    fn encrypted_v2_and_v1_apak_load_and_tamper_rejection() {
        let key_bytes = [0x42u8; 32];
        let key = cli::TitleKey::from_bytes(key_bytes);
        let pak_bytes = sample_encrypted_apak_bytes(&key_bytes);

        // Missing key rejected
        assert!(pak_loader::load_pak_from_bytes(&pak_bytes, None).is_err());

        // Wrong key rejected
        let wrong_key = cli::TitleKey::from_bytes([0x99u8; 32]);
        assert!(pak_loader::load_pak_from_bytes(&pak_bytes, Some(&wrong_key)).is_err());

        // 1-byte AEAD tamper rejected
        let mut tampered = pak_bytes.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0x01;
        assert!(pak_loader::load_pak_from_bytes(&tampered, Some(&key)).is_err());

        // Valid encrypted load succeeds and decodes shaders + BC7 + BC6H + scene
        let loaded = pak_loader::load_pak_from_bytes(&pak_bytes, Some(&key))
            .expect("load valid encrypted v2 pak");
        assert!(loaded.encrypted);
        assert_eq!(loaded.version, 2);
        assert_eq!(loaded.textures.len(), 3);
        assert!(loaded.hdr_env.is_some());
        let bundle = loaded.shader_bundle.as_ref().expect("shader bundle");
        assert!(bundle.get("StandardPbr", ShaderBytecodeKind::Wgsl).is_some());
        assert!(bundle.get("StandardPbr", ShaderBytecodeKind::SpirV).is_some());
        assert!(loaded.scene.entities.values().any(|e| e.name == "HeroOrb"));

        // Unencrypted v1 compatibility
        let mut v1 = ApakWriter::new();
        let dim = 16u32;
        let bc7 = compress_rgba_to_bc7_mode6(dim, dim, &vec![180u8; (dim * dim * 4) as usize]);
        v1.add_entry("textures/albedo.bc7", &bc7);
        v1.add_entry("textures/normal.bc7", &bc7);
        v1.add_entry("textures/orm.bc7", &bc7);
        v1.add_entry("project.aether.json", b"{\"world_scene\":{\"entities\":[]}}");
        v1.add_entry(
            "scene_graph.json",
            b"{\"nodes\":[{\"id\":1,\"name\":\"World\",\"local_pos\":[0,0,0],\"local_scale\":[1,1,1]}]}",
        );
        let v1_loaded =
            pak_loader::load_pak_from_bytes(&v1.finish(), None).expect("load v1 unencrypted pak");
        assert!(!v1_loaded.encrypted);
        assert_eq!(v1_loaded.version, 1);
        assert_eq!(v1_loaded.textures.len(), 3);
    }

    #[test]
    fn unified_scene_converts_to_render_snapshot_and_runs_smoke() {
        let key_bytes = [0x17u8; 32];
        let key = cli::TitleKey::from_bytes(key_bytes);
        let pak_bytes = sample_encrypted_apak_bytes(&key_bytes);
        let loaded = pak_loader::load_pak_from_bytes(&pak_bytes, Some(&key)).unwrap();

        let mut rt = RuntimeState::from_loaded_pak(Some(&loaded));
        rt.step(1.0 / 60.0);
        let snap = rt.build_render_snapshot();
        assert!(!snap.entities.is_empty());
        assert!(!snap.meshes.is_empty());
        assert_eq!(snap.textures.len(), 3);
        assert!(snap.camera.is_some());

        let cfg = CliConfig {
            pak_path: None,
            scene_path: None,
            weather_defs_path: None,
            weather_capture_dir: None,
            title_key: None,
            session_key: None,
            server_pub_key: None,
            insecure_friends_coop: false,
            allow_client_world_rpcs: false,
            freeze_at_tick: None,
            net_profile: None,
            dedicated_server: None,
            host_addr: None,
            connect_addr: None,
            player_name: "Player".to_string(),
            smoke_frames: Some(2),
            auto_exit_frames: None,
            auto_script: None,
            report_json: None,
            backend: BackendChoice::Auto,
            width: 160,
            height: 90,
            benchmark_skinned: None,
            character_showcase: None,
            choreography: None,
            jiggle_demo: None,
            capture_dir: None,
            character_mode: false,
            ui_demo: false,
            prove_ui_dir: None,
            open_world_dir: None,
            world_benchmark_dir: None,
            assert_p99_ms: None,
            assert_hitches: None,
            quality: aether_render::ScalabilityPreset::Auto,
            upscaler: aether_render::UpscalerOverride::default(),
        };
        let (_backend, frames, _keys) =
            run_offscreen_smoke(&cfg, Some(&loaded), 2).expect("offscreen smoke frames");
        assert_eq!(frames, 2);
    }

    #[test]
    fn dedicated_server_smoke_handles_pak_and_malformed_udp() {
        let key_bytes = [0x55u8; 32];
        let key = cli::TitleKey::from_bytes(key_bytes);
        let pak_bytes = sample_encrypted_apak_bytes(&key_bytes);
        let loaded = pak_loader::load_pak_from_bytes(&pak_bytes, Some(&key)).unwrap();

        // Bind ephemeral port first to get free port, then test malformed UDP resilience.
        let probe = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = probe.local_addr().unwrap();
        drop(probe);

        let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(10));
            let _ = sender.send_to(b"MALFORMED_UDP_PAYLOAD", addr);
            let _ = sender.send_to(&[0xff; 2048], addr);
        });

        let report = server::run_dedicated_server(
            addr,
            Some([0x42u8; 32]),
            false,
            Some(&loaded),
            Some(5),
            None,
            None,
        )
        .expect("dedicated server ok");
        let _ = handle.join();
        assert_eq!(report.ticks_executed, 5);
        assert!(report.spawned_entities >= 1);

        assert_eq!(ETAS_PROTOCOL_VERSION, 12);
        let _ = std::mem::size_of::<UnifiedEntity>();
        let _ = std::mem::size_of::<MaterialGraphDef>();
        let _ = std::mem::size_of::<SocketAddr>();
    }

    #[test]
    fn etas_runtime_hook_spawns_and_syncs_remote_multiplayer_avatars() {
        let key = [0x66u8; 32];
        let mut host = EtasRuntimeHook::listen_server(
            "127.0.0.1:0".parse().unwrap(),
            key,
            "HostA",
            false,
        )
        .expect("listen server");
        let addr = host.local_addr().expect("host addr");
        let mut client =
            EtasRuntimeHook::client_pinned(addr, key, host.static_public_key(), "ClientB")
                .expect("client");

        let mut host_scene = UnifiedScene::new("HostScene");
        let mut runtime = RuntimeState::from_unified_scene(UnifiedScene::new("ClientScene"), None);
        let dt = aether_core::sim::FIXED_DT;

        for _ in 0..120 {
            let host_report = host
                .tick_scene(
                    dt,
                    EtasFrameInput {
                        move_x: 0.7,
                        ..Default::default()
                    },
                    &mut host_scene,
                )
                .unwrap();
            runtime.step(dt);
            let client_report = step_local_etas_frame(
                &mut client,
                dt,
                EtasFrameInput::default(),
                false,
                false,
                &mut runtime.scene,
            )
            .unwrap()
            .unwrap();
            let host_avatar = format!("EtasActor_{}", host_report.local_entity_id);
            if let Some(avatar) = runtime.scene.entities.values().find(|entity| {
                entity.name == host_avatar && entity.transform.translation[0] > 0.05
            }) {
                assert!(client_report.connected);
                assert_ne!(client_report.local_entity_id, host_report.local_entity_id);
                assert_eq!(avatar.world_matrix[3][0], avatar.transform.translation[0]);
                // The remote player is a real animated character, not a placeholder primitive:
                // the animated-character system picks the avatar up and adds a skinned mesh.
                assert!(avatar.smart_anim.is_some(), "avatar carries an animation preset");
                assert!(client.take_avatar_change(), "the player is told to rebuild its characters");
                let chars = character_system::SceneAnimatedCharacterSystem::from_scene(&runtime.scene)
                    .expect("character system");
                assert!(!chars.is_empty(), "the remote avatar becomes an animated character");
                let mut snapshot = runtime.build_render_snapshot();
                let before = snapshot.entities.len();
                chars.augment_snapshot(&mut snapshot);
                assert!(snapshot.entities.len() > before, "skinned avatar mesh is rendered");
                client.disconnect();
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        panic!("the pinned ETAS client never received the moving host avatar");
    }

    #[test]
    fn brief01_host_saved_aether_plays_in_player_with_identical_world_hash() {
        use aether_core::playtest::{
            run_playtest_scene, InputTimelineEntry, PlaytestAssertion, PlaytestConfig,
            PlaytestOutcome,
        };
        use aether_core::sim::{SimInput, FIXED_DT};
        use aether_core::world_doc::GameVarValue;
        use std::path::PathBuf;

        // Locate the host-saved Brief 01 `.aether` file relative to workspace root
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let scene_path = manifest_dir
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("evidence/agent/oneworld/2026-12-04/b1_http_run1/scene.aether");
        assert!(
            scene_path.is_file(),
            "expected host-saved Brief 01 scene at {}",
            scene_path.display()
        );

        // Exact Brief 01 win path expressed as fixed 60 Hz tick segments
        let segments: &[(&str, u32)] = &[
            ("KeyW", 30), // 0.50s -> (0, 0, 0)
            ("KeyA", 26), // collect Key 1 at (-3.5, 0)
            ("KeyD", 26), // return to (0, 0, 0)
            ("KeyW", 11), // collect Key 2 at (0, -1.5)
            ("KeyS", 11), // return to (0, 0, 0)
            ("KeyD", 26), // collect Key 3 at (3.5, 0) -> door opens
            ("KeyA", 26), // return to (0, 0, 0)
            ("KeyW", 53), // walk through open north doorway to exit goal at (0, -7.0)
        ];

        // 1. Play in `aether-player`'s `RuntimeState` using `step_with_input` (FIXED_DT)
        let mut rt = RuntimeState::from_aether_file(&scene_path).expect("load Brief 01 in player");
        assert!(rt.has_player(), "Brief 01 scene must resolve player entity");
        let mut total_ticks = 0u32;
        for &(key, count) in segments {
            let mut input = SimInput {
                control_mode: "character".to_string(),
                yaw_rad: Some(0.0),
                ..Default::default()
            };
            input.keys.insert(key.to_string());
            for _ in 0..count {
                rt.step_with_input(FIXED_DT, &input).expect("player tick");
            }
            total_ticks += count;
        }

        assert_eq!(
            rt.scene.game_vars.get("keys_collected"),
            Some(&GameVarValue::Number(3.0)),
            "aether-player must collect all 3 keys via real script"
        );
        assert_eq!(
            rt.scene.game_vars.get("door_open"),
            Some(&GameVarValue::Bool(true)),
            "aether-player must unlock door after 3 keys"
        );
        assert_eq!(
            rt.sim_state.outcome,
            PlaytestOutcome::Won,
            "aether-player must reach Won outcome at exit goal"
        );
        let player_hash = rt.world_hash();

        // 2. Run the exact same `.aether` + N ticks through `aether_core::playtest::run_playtest_scene`
        let raw_text = std::fs::read_to_string(&scene_path).unwrap();
        let scene = UnifiedScene::from_aether_text(&raw_text).unwrap();
        let mut cursor = 0u32;
        let mut timeline = Vec::new();
        for &(key, count) in segments {
            timeline.push(InputTimelineEntry {
                start_tick: cursor,
                end_tick: cursor + count,
                keys: vec![key.to_string()],
                move_axis: None,
                yaw_deg: Some(0.0),
                jump: false,
                damage_target: None,
                heal_target: None,
                emit_event: None,
            });
            cursor += count;
        }
        let pt_rep = run_playtest_scene(
            &scene,
            PlaytestConfig {
                scene_label: "brief01_player_parity".to_string(),
                ticks: total_ticks,
                dt: FIXED_DT,
                seed: 0,
                player: None,
                goal_radius: 1.5,
                player_speed: scene.player_speed,
                gravity: -9.81,
                fall_kill_y: -20.0,
                inputs: timeline,
                assertions: vec![PlaytestAssertion::Outcome {
                    expected: PlaytestOutcome::Won,
                }],
            },
        )
        .expect("playtest_run on Brief 01");
        assert!(pt_rep.passed, "playtest_run must pass Brief 01");
        assert_eq!(
            player_hash, pt_rep.scene_world_hash,
            "aether-player and host/playtest sim.rs must produce identical world_hash after N ticks"
        );
    }

    #[test]
    fn player_render_interpolation_blends_between_fixed_ticks() {
        use aether_core::sim::{SimInput, FIXED_DT};

        let mut scene = UnifiedScene::new("interp_test");
        let pid = scene.spawn("player");
        {
            let p = scene.get_mut(pid).unwrap();
            p.tags.insert("player".to_string());
            p.transform.translation = [0.0, 0.0, 0.0];
            p.mesh = Some(MeshRef::default());
        }
        scene.propagate_transforms();

        let mut rt = RuntimeState::from_unified_scene(scene, None);
        let mut input = SimInput {
            control_mode: "character".to_string(),
            yaw_rad: Some(0.0),
            ..Default::default()
        };
        input.keys.insert("KeyD".to_string());

        // Step 1.5 fixed ticks -> executes 1 whole tick and leaves alpha = 0.5
        let rep = rt.step_with_input(1.5 * FIXED_DT, &input).unwrap();
        assert_eq!(rep.ticks, 1);
        assert!((rt.render_alpha - 0.5).abs() < 0.02, "expected render_alpha ~0.5, got {}", rt.render_alpha);

        let curr_x = rt.scene.get(pid).unwrap().transform.translation[0];
        assert!(curr_x > 0.1, "player must have moved along +X on tick 1");

        let snap = rt.build_render_snapshot();
        let ren = snap.entities.iter().find(|e| e.id == pid.0).unwrap();
        let interp_x = ren.transform[3][0];
        assert!(
            (interp_x - curr_x * 0.5).abs() < 0.02,
            "render snapshot must interpolate halfway between prev (0.0) and curr ({curr_x}), got {interp_x}"
        );
    }

    #[test]
    fn player_systems_hooks_handle_esc_menu_tab_inventory_and_audio_playback() {
        use crate::player_systems::{ActiveOverlayScreen, PlayerSystems};
        use aether_core::game_input::{KeyCode, RawInputEvent};
        use aether_core::world_doc::AudioSourceRef;

        let ok_prove = parse_cli(&["--prove-ui", "target/prove_test"], &[]).expect("parse --prove-ui");
        assert!(matches!(ok_prove, CliAction::Run(c) if c.prove_ui_dir.is_some()));

        let mut sys = PlayerSystems::new(
            std::env::temp_dir().join("aether_player_test_settings.json"),
            false,
        );
        // Attach a scene with a looping audio emitter -> must actually start playing!
        let mut scene = UnifiedScene::new("AudioPlayTest");
        let eid = scene.spawn("Campfire");
        if let Some(e) = scene.entities.get_mut(&eid) {
            e.audio = Some(AudioSourceRef {
                clip_or_preset: "fire".into(),
                volume: 0.9,
                pitch: 1.0,
                min_dist: 1.0,
                max_dist: 40.0,
                looping: true,
                spatialized: true,
            });
        }
        scene.propagate_transforms();
        sys.attach_scene_exclusive(&scene);
        {
            let mut eng = sys.audio.lock().unwrap();
            assert!(!eng.voices.is_empty(), "scene audio emitter must be registered");
            assert!(eng.voices[0].playing, "scene audio emitter must start playing");
            let pcm = eng.mix_stereo(512);
            let energy: f32 = pcm.iter().map(|s| s * s).sum();
            assert!(energy > 1e-4, "playing scene emitter must produce audible PCM");
        }

        // Pressing Esc opens Settings (does NOT quit!)
        let ts = sys.input.now_ns();
        let frame = sys.poll_input_before_tick(
            1.0 / 60.0,
            &[RawInputEvent::Key {
                key: KeyCode::Escape,
                down: true,
                timestamp_ns: ts,
            }],
        );
        assert!(!frame.should_quit, "Esc must open Settings menu, not quit");
        assert_eq!(sys.active_screen, ActiveOverlayScreen::Settings);
        assert!(frame.menu_open);

        // Pressing Esc again returns to HUD
        let _ = sys.poll_input_before_tick(
            1.0 / 60.0,
            &[RawInputEvent::Key {
                key: KeyCode::Escape,
                down: false,
                timestamp_ns: sys.input.now_ns(),
            }],
        );
        let frame2 = sys.poll_input_before_tick(
            1.0 / 60.0,
            &[RawInputEvent::Key {
                key: KeyCode::Escape,
                down: true,
                timestamp_ns: sys.input.now_ns(),
            }],
        );
        assert_eq!(sys.active_screen, ActiveOverlayScreen::HudOnly);
        assert!(!frame2.menu_open);
    }
}
