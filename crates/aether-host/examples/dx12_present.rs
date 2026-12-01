//! Windows PBR presentation preview.
//! cargo run --locked --release -p aether-host --example dx12_present -- --frames 60
//! Add `--temporal-smoke` instead to verify motion, jitter, HDR and depth on DX12.

#[cfg(windows)]
#[path = "dx12_present/temporal_smoke.rs"]
mod temporal_smoke;

#[cfg(windows)]
#[path = "dx12_present/game.rs"]
mod game;

#[cfg(all(
    windows,
    any(feature = "amd-fsr", feature = "nvidia-dlss", feature = "intel-xess")
))]
#[path = "dx12_present/upscale.rs"]
mod upscale;

#[cfg(all(
    windows,
    any(
        feature = "amd-fsr",
        feature = "nvidia-dlss",
        feature = "intel-xess",
        feature = "amd-fsr-framegen",
        feature = "nvidia-dlss-framegen",
        feature = "intel-xess-framegen"
    )
))]
#[path = "dx12_present/display.rs"]
mod display;

#[cfg(all(windows, feature = "amd-fsr-framegen"))]
#[path = "dx12_present/framegen.rs"]
mod framegen;
#[cfg(all(windows, feature = "nvidia-dlss-framegen"))]
#[path = "dx12_present/nvidia_framegen.rs"]
mod nvidia_framegen;
#[cfg(all(windows, feature = "intel-xess-framegen"))]
#[path = "dx12_present/intel_framegen.rs"]
mod intel_framegen;

#[cfg(not(windows))]
fn main() {
    eprintln!("DX12 presentation requires Windows.");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    win::run()
}

#[cfg(windows)]
mod win {
    use super::game::{Scene, MOVEMENT_KEYS};
    use aether_host::studio::{StudioScene, STUDIO_EXTENT};
    use aether_render::{Light, SurfaceRenderer, ToneMap};
    #[cfg(any(feature = "amd-fsr", feature = "nvidia-dlss", feature = "intel-xess"))]
    use aether_render::{RenderError, Renderer};
    use serde_json::json;
    use std::error::Error;
    use std::num::NonZeroIsize;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};
    use wgpu::rwh::{RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows::Win32::UI::WindowsAndMessaging::{
        AdjustWindowRect, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GetClientRect, GetForegroundWindow, LoadCursorW, PeekMessageW, PostQuitMessage,
        RegisterClassW, SetWindowTextW, ShowWindow, TranslateMessage, CW_USEDEFAULT, IDC_ARROW,
        MSG, PM_REMOVE, SW_SHOWNOACTIVATE, WINDOW_EX_STYLE, WM_CLOSE, WM_QUIT, WNDCLASSW,
        WS_CAPTION, WS_MINIMIZEBOX, WS_SYSMENU,
    };

    #[derive(Clone, Copy)]
    pub(super) enum Provider {
        Fsr,
        Dlss,
        Xess,
    }

    impl Provider {
        fn feature(self) -> &'static str {
            match self {
                Self::Fsr => "amd-fsr",
                Self::Dlss => "nvidia-dlss",
                Self::Xess => "intel-xess",
            }
        }

        fn built(self) -> bool {
            match self {
                Self::Fsr => cfg!(feature = "amd-fsr"),
                Self::Dlss => cfg!(feature = "nvidia-dlss"),
                Self::Xess => cfg!(feature = "intel-xess"),
            }
        }
    }

    #[derive(Default)]
    struct Options {
        studio: bool,
        studio_assets: Option<PathBuf>,
        environment_yaw: Option<f32>,
        frames: Option<u32>,
        provider: Option<(Provider, PathBuf)>,
        framegen: Option<PathBuf>,
        dlss_framegen: Option<PathBuf>,
        xess_framegen: Option<PathBuf>,
        framegen_capture: Option<PathBuf>,
        capture: Option<PathBuf>,
        temporal_smoke: bool,
        headless: bool,
        orb_rush: bool,
        ray_shadows: bool,
        rt_gi: bool,
        aces: bool,
        taa: bool,
        sun_radius: Option<f32>,
    }

    impl Options {
        fn parse() -> Result<Self, Box<dyn Error>> {
            let mut options = Self::default();
            let mut args = std::env::args_os().skip(1);
            while let Some(flag) = args.next() {
                match flag.to_str() {
                    Some("--frames") if options.frames.is_none() => {
                        options.frames = Some(args.next().and_then(|val| val.into_string().ok())
                            .ok_or("--frames requires a count")?.parse()?);
                    }
                    Some(name @ ("--fsr" | "--dlss" | "--xess")) if options.provider.is_none() => {
                        let kind = match name { "--fsr" => Provider::Fsr, "--dlss" => Provider::Dlss, _ => Provider::Xess };
                        let path = args.next().ok_or("the selected upscaler requires a DLL path")?;
                        if !kind.built() {
                            return Err(format!("rebuild aether-host with --features {}", kind.feature()).into());
                        }
                        options.provider = Some((kind, path.into()));
                    }
                    Some("--fsr-framegen") if options.framegen.is_none() => {
                        if !cfg!(feature = "amd-fsr-framegen") {
                            return Err("rebuild aether-host with --features amd-fsr-framegen".into());
                        }
                        options.framegen = Some(args.next().ok_or("--fsr-framegen requires a DLL path")?.into());
                    }
                    Some("--dlss-framegen") if options.dlss_framegen.is_none() => {
                        if !cfg!(feature = "nvidia-dlss-framegen") {
                            return Err("rebuild aether-host with --features nvidia-dlss-framegen".into());
                        }
                        options.dlss_framegen = Some(args.next().ok_or("--dlss-framegen requires a Streamline bin/x64 directory")?.into());
                    }
                    Some("--xess-framegen") if options.xess_framegen.is_none() => {
                        if !cfg!(feature = "intel-xess-framegen") {
                            return Err("rebuild aether-host with --features intel-xess-framegen".into());
                        }
                        options.xess_framegen = Some(args.next().ok_or("--xess-framegen requires an Intel XeSS bin directory")?.into());
                    }
                    Some("--capture-fg") if options.framegen_capture.is_none() => {
                        options.framegen_capture = Some(args.next().ok_or("--capture-fg requires an output directory")?.into());
                    }
                    Some("--temporal-smoke") if !options.temporal_smoke => options.temporal_smoke = true,
                    Some("--headless") if !options.headless => options.headless = true,
                    Some("--sun-radius-deg") if options.sun_radius.is_none() => {
                        options.sun_radius = Some(args.next().and_then(|v| v.into_string().ok())
                            .ok_or("--sun-radius-deg requires an angular radius")?.parse()?);
                    }
                    Some("--ray-shadows") if !options.ray_shadows => options.ray_shadows = true,
                    Some("--rt-gi") if !options.rt_gi => options.rt_gi = true,
                    Some("--aces") if !options.aces => options.aces = true,
                    Some("--taa") if !options.taa => options.taa = true,
                    Some("--orb-rush") if !options.orb_rush => options.orb_rush = true,
                    Some("--studio") if !options.studio => options.studio = true,
                    Some("--environment-yaw-deg") if options.environment_yaw.is_none() => {
                        let degrees = args.next().and_then(|v| v.into_string().ok())
                            .ok_or("--environment-yaw-deg requires a rotation")?.parse::<f32>()?;
                        if !degrees.is_finite() {
                            return Err("--environment-yaw-deg must be finite".into());
                        }
                        options.environment_yaw = Some(degrees);
                    }
                    Some("--studio-assets") if options.studio_assets.is_none() => {
                        options.studio_assets = Some(args.next().ok_or("--studio-assets requires a directory")?.into());
                    }
                    Some("--capture-fsr" | "--capture-upscaled") if options.capture.is_none() => {
                        options.capture = Some(args.next().ok_or("capture requires an output path")?.into());
                    }
                    _ => return Err("usage: dx12_present [--orb-rush | --studio [--studio-assets DIR] [--environment-yaw-deg DEGREES]] [--ray-shadows [--sun-radius-deg DEGREES]] [--frames COUNT] [--fsr DLL | --dlss DLL | --xess DLL | --fsr-framegen DLL | --dlss-framegen DIR] [--headless] [--capture-upscaled PATH | --capture-fg DIRECTORY] | --temporal-smoke".into()),
                }
            }
            if options.environment_yaw.is_some() && !options.studio {
                return Err("--environment-yaw-deg requires --studio".into());
            }
            if options.xess_framegen.is_some()
                && (!options.orb_rush
                    || options.studio
                    || options.headless
                    || options.ray_shadows
                    || options.taa
                    || options.temporal_smoke
                    || options.provider.is_some()
                    || options.framegen.is_some()
                    || options.dlss_framegen.is_some()
                    || options.capture.is_some()
                    || options.framegen_capture.is_some())
            {
                return Err("--xess-framegen requires the windowed DX12 Orb Rush scene with no other temporal provider or capture mode".into());
            }
            if options.dlss_framegen.is_some()
                && (!options.orb_rush
                    || options.studio
                    || options.headless
                    || options.ray_shadows
                    || options.temporal_smoke
                    || options.provider.is_some()
                    || options.framegen.is_some()
                    || options.capture.is_some()
                    || options.framegen_capture.is_some())
            {
                return Err("--dlss-framegen requires the windowed DX12 Orb Rush scene with no other temporal provider or capture mode".into());
            }
            if options.studio_assets.is_some() && !options.studio {
                return Err("--studio-assets requires --studio".into());
            }
            if options.studio
                && (options.orb_rush
                    || options.temporal_smoke
                    || options.headless
                    || options.provider.is_some()
                    || options.framegen.is_some())
            {
                return Err("--studio selects the windowed PBR preview".into());
            }
            if let Some(degrees) = options.sun_radius {
                if !options.ray_shadows {
                    return Err("--sun-radius-deg requires --ray-shadows".into());
                }
                if !(0.0..=90.0).contains(&degrees) {
                    return Err("--sun-radius-deg must be between 0 and 90 degrees".into());
                }
            }
            if options.ray_shadows {
                if options.provider.is_some()
                    || options.framegen.is_some()
                    || options.temporal_smoke
                    || options.headless
                {
                    return Err("--ray-shadows selects the windowed Vulkan preview. The vendor temporal providers require DX12.".into());
                }
                if !options.studio {
                    options.orb_rush = true;
                }
            }
            if options.taa
                && (options.provider.is_some()
                    || options.framegen.is_some()
                    || options.dlss_framegen.is_some()
                    || options.temporal_smoke
                    || options.headless)
            {
                return Err("--taa requires the windowed PBR preview without an external temporal provider".into());
            }
            if options.frames == Some(0) {
                return Err("--frames must be positive".into());
            }
            if options.capture.is_some() && options.provider.is_none() {
                return Err("capture requires an upscaler".into());
            }
            if options.provider.is_some() && options.framegen.is_some() {
                return Err(
                    "choose either Super Resolution or native-resolution frame generation".into(),
                );
            }
            if options.framegen_capture.is_some()
                && (options.framegen.is_none()
                    || !options.headless
                    || options.frames.unwrap_or(0) < 2)
            {
                return Err("--capture-fg requires --headless --fsr-framegen DLL and at least two real frames".into());
            }
            if options.temporal_smoke
                && (options.frames.is_some()
                    || options.provider.is_some()
                    || options.framegen.is_some()
                    || options.headless
                    || options.orb_rush)
            {
                return Err("--temporal-smoke runs on its own".into());
            }
            if options.headless
                && (options.frames.is_none()
                    || (options.provider.is_none() && options.framegen.is_none()))
            {
                return Err("--headless requires a frame count and a temporal provider".into());
            }
            Ok(options)
        }

        fn output(&self) -> [u32; 2] {
            if self.studio {
                return STUDIO_EXTENT;
            }
            if self.orb_rush || matches!(self.provider, Some((Provider::Dlss | Provider::Xess, _)))
            {
                [1280, 720]
            } else {
                [640, 360]
            }
        }
    }

    fn window_title(orb_rush: bool) -> PCWSTR {
        if orb_rush {
            w!("Aether | Orb Rush - WASD to move")
        } else {
            w!("Aether | DX12 PBR Preview")
        }
    }

    pub fn run() -> Result<(), Box<dyn Error>> {
        let options = Options::parse()?;
        let studio = if options.studio {
            let asset_root = match &options.studio_assets {
                Some(path) => path.clone(),
                None => StudioScene::default_asset_root()?,
            };
            Some(StudioScene::load(&asset_root)?)
        } else {
            None
        };
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = if options.ray_shadows {
            wgpu::Backends::VULKAN
        } else {
            wgpu::Backends::DX12
        };
        let instance = wgpu::Instance::new(desc);
        #[cfg(feature = "nvidia-dlss-framegen")]
        if let Some(plugins) = &options.dlss_framegen {
            let window = Window::open(options.output(), window_title(true))?;
            let extent = window.size()?;
            return super::nvidia_framegen::windowed(&instance, &window, plugins, extent, options.frames);
        }
        #[cfg(feature = "intel-xess-framegen")]
        if let Some(bin_dir) = &options.xess_framegen {
            let window = Window::open(options.output(), window_title(true))?;
            let extent = window.size()?;
            return super::intel_framegen::windowed(&instance, &window, bin_dir, extent, options.frames);
        }
        #[cfg(feature = "amd-fsr-framegen")]
        if let Some(loader) = &options.framegen {
            let mut settings = super::framegen::Settings {
                extent: options.output(),
                loader,
                frames: options.frames,
                orb_rush: options.orb_rush,
                capture: options.framegen_capture.as_deref(),
            };
            if options.headless {
                return super::framegen::headless(&instance, settings);
            }
            let window = Window::open(settings.extent, window_title(settings.orb_rush))?;
            let (width, height) = window.size()?;
            settings.extent = [width, height];
            let surface = window.surface(&instance)?;
            return super::framegen::windowed(&instance, surface, &window, settings);
        }
        #[cfg(any(feature = "amd-fsr", feature = "nvidia-dlss", feature = "intel-xess"))]
        if options.headless {
            return run_headless(&instance, options);
        }

        let title = if options.studio {
            w!("Aether | Photoreal Studio")
        } else {
            window_title(options.orb_rush)
        };
        let window = Window::open(options.output(), title)?;
        let (width, height) = window.size()?;
        let surface = window.surface(&instance)?;
        if options.temporal_smoke {
            let renderer = pollster::block_on(SurfaceRenderer::open_temporal(
                &instance,
                surface,
                width,
                height,
                [width / 2, height / 2],
            ))?;
            require_dx12(&renderer)?;
            window.show();
            super::temporal_smoke::run(renderer, [width, height], quit_requested)?;
            return Ok(());
        }
        #[cfg(any(feature = "amd-fsr", feature = "nvidia-dlss", feature = "intel-xess"))]
        let (mut renderer, mut upscaler) = if let Some((kind, loader)) = &options.provider {
            let (renderer, upscaler) = pollster::block_on(SurfaceRenderer::open_temporal_with(
                &instance,
                surface,
                [width, height],
                |device, queue, output| open_upscaler(device, queue, *kind, loader, output),
            ))?;
            (renderer, Some(upscaler))
        } else if options.taa {
            (
                pollster::block_on(SurfaceRenderer::open_pbr_taa(
                    &instance,
                    surface,
                    width,
                    height,
                    options.ray_shadows,
                ))?,
                None,
            )
        } else {
            (
                pollster::block_on(SurfaceRenderer::open_pbr(
                    &instance,
                    surface,
                    width,
                    height,
                    options.ray_shadows,
                ))?,
                None,
            )
        };
        #[cfg(not(any(feature = "amd-fsr", feature = "nvidia-dlss", feature = "intel-xess")))]
        let mut renderer = if options.taa {
            pollster::block_on(SurfaceRenderer::open_pbr_taa(
                &instance,
                surface,
                width,
                height,
                options.ray_shadows,
            ))?
        } else {
            pollster::block_on(SurfaceRenderer::open_pbr(
                &instance,
                surface,
                width,
                height,
                options.ray_shadows,
            ))?
        };
        if let Some(degrees) = options.sun_radius {
            renderer.set_sun_angular_radius(degrees)?;
        }
        if !options.ray_shadows {
            require_dx12(&renderer)?;
        }
        let mut scene = if let Some(studio) = studio {
            let instances = [studio.instance, studio.floor.instance];
            Scene::Studio(Box::new(studio), instances)
        } else {
            Scene::load(options.orb_rush)?
        };
        if let Scene::Studio(studio, _) = &scene {
            renderer.set_indexed_materials(
                &[studio.geometry.clone(), studio.floor.geometry.clone()],
                &[
                    Some(studio.indexed_material()),
                    Some(studio.floor.material(!options.ray_shadows).into()),
                ],
            )?;
            renderer.set_clear(studio.clear);
            renderer.set_light(Light {
                intensity: 0.0,
                ..Light::default()
            });
            renderer.set_hdr_environment(Some(studio.hdr_environment()))?;
            renderer.set_environment_yaw(options.environment_yaw.unwrap_or(0.0))?;
            renderer.set_ibl_intensity(studio.environment_intensity);
            if options.ray_shadows {
                renderer.set_ray_traced_skylight_samples(if options.taa { 4 } else { 32 })?;
                renderer.set_ray_traced_reflections(1)?;
                renderer.set_ray_traced_gi(options.rt_gi)?;
            } else {
                renderer.set_ray_traced_skylight(false)?;
                renderer.set_ray_traced_reflections(0)?;
                let _ = renderer.set_ray_traced_gi(false);
            }
            renderer.set_tone_map(if options.aces { ToneMap::AcesFilmic } else { ToneMap::Reinhard });
            renderer.set_ssr(false);
            renderer.set_bounce_field(false);
        } else if let Some(geometry) = scene.geometry() {
            renderer.set_indexed_meshes(&geometry.meshes)?;
            renderer.set_clear(geometry.clear);
            renderer.set_light(geometry.light);
            renderer.set_tone_map(if options.aces { ToneMap::AcesFilmic } else { ToneMap::Reinhard });
        }
        let mut geometry = scene.geometry_receipt();
        if options.studio {
            if let Some(geometry) = &mut geometry {
                geometry["indexed_draws"] = json!(2);
                geometry["unique_gpu_textures"] = json!(renderer.indexed_texture_count());
                geometry["environment"]["yaw_degrees"] =
                    json!(options.environment_yaw.unwrap_or(0.0));
            }
        }
        let adapter = renderer.adapter_info();
        let mut receipt = json!({
            "backend": format!("{:?}", adapter.backend),
            "hardware_ray_traced_sun": !options.studio && options.ray_shadows,
            "hardware_ray_traced_skylight": options.studio && options.ray_shadows,
            "ray_traced_gi": options.rt_gi,
            "tone_map": if options.aces { "aces" } else { "reinhard" },
            "native_taa": options.taa,
            "sun_angular_radius_degrees": options.sun_radius.unwrap_or(0.0),
            "adapter": adapter.name,
            "driver": adapter.driver,
            "format": format!("{:?}", renderer.format()),
            "width": width, "height": height,
            "present_mode": "Fifo",
            "scene": scene.name(),
            "geometry": geometry,
        });
        #[cfg(any(feature = "amd-fsr", feature = "nvidia-dlss", feature = "intel-xess"))]
        let display = upscaler.as_ref().map(|session| {
            super::display::Display::new(
                renderer.device_queue().0,
                renderer.format(),
                session.output(),
            )
        });
        if options.provider.is_none() {
            if options.taa {
                renderer.set_temporal_scene(scene.camera(), scene.instances())?;
            } else {
                set_scene(&mut renderer, &scene);
            }
        }
        window.show();

        let started = Instant::now();
        let mut last_frame = started;
        let mut goal_announced = false;
        let mut presented = 0u64;
        let mut prev_hotkeys = 0u8;
        let mut taa_on = options.taa;
        let mut rt_on = options.ray_shadows;
        let mut aces_on = options.aces;
        while !quit_requested() && options.frames.is_none_or(|n| presented < u64::from(n)) {
            if options.frames.is_some() && started.elapsed() > Duration::from_secs(10) {
                return Err(format!("timed out after {presented} present calls").into());
            }
            let cur_hotkeys = window.toggle_hotkeys();
            let edges = cur_hotkeys & !prev_hotkeys;
            prev_hotkeys = cur_hotkeys;
            if (edges & 1) != 0 {
                let next = !taa_on;
                if renderer.set_temporal_aa(next).is_ok() {
                    taa_on = next;
                    renderer.reset_temporal_history();
                    eprintln!("[aether hotkey T] taa={taa_on}");
                }
            }
            if (edges & 2) != 0 && options.ray_shadows {
                rt_on = !rt_on;
                if rt_on {
                    let _ = renderer.set_ray_traced_skylight_samples(if taa_on { 4 } else { 32 });
                    let _ = renderer.set_ray_traced_reflections(1);
                    let _ = renderer.set_ray_traced_gi(true);
                } else {
                    let _ = renderer.set_ray_traced_skylight(false);
                    let _ = renderer.set_ray_traced_reflections(0);
                    let _ = renderer.set_ray_traced_gi(false);
                }
                eprintln!("[aether hotkey R] rt_skylight_refl_gi={rt_on}");
            }
            if (edges & 4) != 0 {
                aces_on = !aces_on;
                renderer.set_tone_map(if aces_on { ToneMap::AcesFilmic } else { ToneMap::Reinhard });
                eprintln!("[aether hotkey C] tone_map={}", if aces_on { "aces" } else { "reinhard" });
            }
            let now = Instant::now();
            let seconds = now.duration_since(last_frame).as_secs_f64().min(0.1);
            last_frame = now;
            scene.update(
                presented as u32,
                options.provider.is_some(),
                if options.orb_rush {
                    window.movement()
                } else {
                    0
                },
                seconds,
            )?;
            if !goal_announced && scene.goal().is_some_and(|goal| goal["won"] == true) {
                window.announce_goal()?;
                goal_announced = true;
            }
            if options.orb_rush && options.provider.is_none() {
                if taa_on {
                    renderer.set_temporal_scene(scene.camera(), scene.instances())?;
                } else {
                    set_scene(&mut renderer, &scene);
                }
            }
            #[cfg(any(feature = "amd-fsr", feature = "nvidia-dlss", feature = "intel-xess"))]
            let drew = if let (Some(upscaler), Some(display)) = (&mut upscaler, &display) {
                renderer.set_temporal_scene(scene.camera(), scene.instances())?;
                renderer.set_temporal_jitter(upscaler.jitter(presented as u32)?)?;
                renderer.present_composited(|frame, surface| {
                    let (device, queue) = (frame.device, frame.queue);
                    upscaler.dispatch(frame)?;
                    display.draw(device, queue, surface);
                    Ok(())
                })?
            } else {
                renderer.present()?
            };
            #[cfg(not(any(feature = "amd-fsr", feature = "nvidia-dlss", feature = "intel-xess")))]
            let drew = renderer.present()?;
            if drew {
                presented += 1;
            } else {
                std::thread::sleep(Duration::from_millis(16));
            }
        }
        renderer.wait_idle(Duration::from_secs(3))?;
        if options.frames.is_some_and(|n| presented != u64::from(n)) {
            return Err(format!("window closed after {presented} present calls").into());
        }
        let elapsed_wall_ms = started.elapsed().as_secs_f64() * 1000.0;
        #[cfg(any(feature = "amd-fsr", feature = "nvidia-dlss", feature = "intel-xess"))]
        if let Some(session) = &upscaler {
            receipt["upscaler"] = session.info(session.input(), [width, height]);
            if let Some(path) = &options.capture {
                if presented == 0 {
                    return Err("no upscaled frame was presented".into());
                }
                session.capture(path)?;
            }
        }
        if let Some(goal) = scene.goal() {
            receipt["goal"] = goal.clone();
        }
        println!(
            "{}",
            json!({
                "surface": receipt,
                "presented_frames": presented,
                "elapsed_wall_ms": elapsed_wall_ms,
            })
        );
        Ok(())
    }

    fn set_scene(renderer: &mut SurfaceRenderer<'_>, scene: &Scene) {
        let meshes: Vec<_> = scene
            .instances()
            .iter()
            .map(|instance| instance.mesh)
            .collect();
        renderer.set_scene(scene.camera(), &meshes);
    }

    #[cfg(any(feature = "amd-fsr", feature = "nvidia-dlss", feature = "intel-xess"))]
    fn open_upscaler(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        kind: Provider,
        loader: &std::path::Path,
        output: [u32; 2],
    ) -> Result<([u32; 2], super::upscale::Upscaler), RenderError> {
        let input = [output[0] / 2, output[1] / 2];
        let session = super::upscale::Upscaler::open(device, queue, kind, loader, input, output)
            .map_err(|error| RenderError::Temporal(error.to_string()))?;
        Ok((session.input(), session))
    }

    #[cfg(any(feature = "amd-fsr", feature = "nvidia-dlss", feature = "intel-xess"))]
    fn run_headless(instance: &wgpu::Instance, options: Options) -> Result<(), Box<dyn Error>> {
        let output = options.output();
        let (kind, loader) = options.provider.ok_or("missing upscaler")?;
        let frames = options.frames.ok_or("missing frame count")?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))?;
        let info = adapter.get_info();
        let (mut renderer, mut upscaler) =
            pollster::block_on(Renderer::open_temporal_with(&adapter, |device, queue| {
                open_upscaler(device, queue, kind, &loader, output)
            }))?;
        let mut scene = Scene::load(options.orb_rush)?;
        if let Some(geometry) = scene.geometry() {
            renderer.set_indexed_meshes(&geometry.meshes)?;
            renderer.set_clear(geometry.clear);
            renderer.set_light(geometry.light);
        }
        let started = Instant::now();
        for index in 0..frames {
            // Headless gameplay replays forward input at a fixed simulation rate.
            scene.update(index, true, u8::from(options.orb_rush), 1.0 / 60.0)?;
            renderer.set_temporal_scene(scene.camera(), scene.instances())?;
            renderer.set_temporal_jitter(upscaler.jitter(index)?)?;
            renderer.render_temporal(|frame| upscaler.dispatch(frame))?;
        }
        let (device, queue) = renderer.device_queue().ok_or("DX12 device missing")?;
        let completion = queue.submit([]);
        device.poll(wgpu::PollType::Wait {
            submission_index: Some(completion),
            timeout: Some(Duration::from_secs(10)),
        })?;
        let elapsed_wall_ms = started.elapsed().as_secs_f64() * 1000.0;
        if let Some(path) = options.capture {
            upscaler.capture(&path)?;
        }
        println!(
            "{}",
            json!({ "headless": true, "rendered_frames": frames, "elapsed_wall_ms": elapsed_wall_ms,
            "scene": scene.name(), "geometry": scene.geometry_receipt(), "goal": scene.goal(), "adapter": info.name, "backend": format!("{:?}", info.backend),
            "driver": info.driver, "upscaler": upscaler.info(upscaler.input(), output) })
        );
        Ok(())
    }

    pub(super) fn require_dx12(renderer: &SurfaceRenderer<'_>) -> Result<(), Box<dyn Error>> {
        let adapter = renderer.adapter_info();
        if adapter.backend != wgpu::Backend::Dx12
            || !matches!(
                adapter.device_type,
                wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
            )
        {
            return Err(format!("DX12 hardware adapter required, got {:?}", adapter).into());
        }
        Ok(())
    }

    pub(super) struct Window(HWND, HINSTANCE);

    impl Window {
        #[cfg(any(feature = "nvidia-dlss-framegen", feature = "intel-xess-framegen"))]
        pub(super) fn raw(&self) -> *mut std::ffi::c_void {
            self.0.0
        }

        fn open([width, height]: [u32; 2], title: PCWSTR) -> windows::core::Result<Self> {
            unsafe {
                let module = GetModuleHandleW(None)?;
                let instance = HINSTANCE(module.0);
                let class = w!("AetherDX12Preview");
                if RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(window_proc),
                    hInstance: instance,
                    hCursor: LoadCursorW(None, IDC_ARROW)?,
                    lpszClassName: class,
                    ..Default::default()
                }) == 0
                {
                    return Err(windows::core::Error::from_thread());
                }
                let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
                let mut rect = RECT {
                    right: width as i32,
                    bottom: height as i32,
                    ..Default::default()
                };
                AdjustWindowRect(&mut rect, style, false)?;
                CreateWindowExW(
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
                .map(|hwnd| Self(hwnd, instance))
            }
        }

        fn size(&self) -> windows::core::Result<(u32, u32)> {
            let mut rect = RECT::default();
            unsafe {
                GetClientRect(self.0, &mut rect)?;
            }
            Ok((
                (rect.right - rect.left) as u32,
                (rect.bottom - rect.top) as u32,
            ))
        }

        fn surface(
            &self,
            instance: &wgpu::Instance,
        ) -> Result<wgpu::Surface<'_>, wgpu::CreateSurfaceError> {
            let mut handle = Win32WindowHandle::new(NonZeroIsize::new(self.0 .0 as isize).unwrap());
            handle.hinstance = NonZeroIsize::new(self.1 .0 as isize);
            // The borrowed HWND is destroyed only after the surface goes out of scope.
            unsafe {
                instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_window_handle: RawWindowHandle::Win32(handle),
                    raw_display_handle: Some(
                        RawDisplayHandle::Windows(WindowsDisplayHandle::new()),
                    ),
                })
            }
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }

    impl Window {
        #[cfg(any(feature = "nvidia-dlss-framegen", feature = "intel-xess-framegen"))]
        pub(super) fn activate(&self) {
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{SetForegroundWindow, SW_SHOW};
                let _ = ShowWindow(self.0, SW_SHOW);
                let _ = SetForegroundWindow(self.0);
            }
        }

        #[cfg(any(feature = "nvidia-dlss-framegen", feature = "intel-xess-framegen"))]
        pub(super) fn focused(&self) -> bool {
            unsafe { GetForegroundWindow() == self.0 }
        }

        pub(super) fn show(&self) {
            unsafe {
                let _ = ShowWindow(self.0, SW_SHOWNOACTIVATE);
            }
        }

        pub(super) fn announce_goal(&self) -> windows::core::Result<()> {
            unsafe { SetWindowTextW(self.0, w!("Aether | Orb Rush - goal reached")) }
        }

        pub(super) fn movement(&self) -> u8 {
            if unsafe { GetForegroundWindow() } != self.0 {
                return 0;
            }
            const KEYS: [u8; MOVEMENT_KEYS.len()] = *b"WASD";
            KEYS.iter().enumerate().fold(0, |held, (index, &key)| {
                let down = unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
                held | (u8::from(down) << index)
            })
        }

        pub(super) fn toggle_hotkeys(&self) -> u8 {
            if unsafe { GetForegroundWindow() } != self.0 {
                return 0;
            }
            const HOTKEYS: [u8; 3] = *b"TRC";
            HOTKEYS.iter().enumerate().fold(0, |held, (index, &key)| {
                let down = unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
                held | (u8::from(down) << index)
            })
        }
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_CLOSE {
            // Tell the loop to drop the surface before DestroyWindow.
            unsafe {
                PostQuitMessage(0);
            }
            return LRESULT(0);
        }
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    pub(super) fn quit_requested() -> bool {
        let mut message = MSG::default();
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    return true;
                }
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        false
    }
}
