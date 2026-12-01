//! Windows PBR presentation preview.
//! cargo run --locked --release -p aether-host --example dx12_present -- --frames 60
//! Add `--temporal-smoke` instead to verify motion, jitter, HDR and depth on DX12.

#[cfg(windows)]
#[path = "dx12_present/temporal_smoke.rs"]
mod temporal_smoke;

#[cfg(all(windows, feature = "amd-fsr"))]
#[path = "dx12_present/fsr.rs"]
mod fsr;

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
    use aether_render::{reflection_scene, Camera, SurfaceRenderer};
    use serde_json::json;
    use std::error::Error;
    use std::num::NonZeroIsize;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};
    use wgpu::rwh::{RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
    use windows::core::w;
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        AdjustWindowRect, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GetClientRect, LoadCursorW, PeekMessageW, PostQuitMessage, RegisterClassW, ShowWindow,
        TranslateMessage, CW_USEDEFAULT, IDC_ARROW, MSG, PM_REMOVE, SW_SHOWNOACTIVATE,
        WINDOW_EX_STYLE, WM_CLOSE, WM_QUIT, WNDCLASSW, WS_CAPTION, WS_MINIMIZEBOX, WS_SYSMENU,
    };

    pub fn run() -> Result<(), Box<dyn Error>> {
        let mut frames = None;
        let mut fsr_loader = None;
        let mut capture = None;
        let mut temporal_smoke = false;
        let mut args = std::env::args_os().skip(1);
        while let Some(flag) = args.next() {
            match flag.to_str() {
                Some("--frames") if frames.is_none() => {
                    frames = Some(
                        args.next()
                            .and_then(|val| val.into_string().ok())
                            .ok_or("--frames requires a count")?
                            .parse::<u32>()?,
                    );
                }
                Some("--fsr") if fsr_loader.is_none() => {
                    fsr_loader = Some(PathBuf::from(
                        args.next()
                            .ok_or("--fsr requires the AMD loader DLL path")?,
                    ));
                }
                Some("--temporal-smoke") if !temporal_smoke => temporal_smoke = true,
                Some("--capture-fsr") if capture.is_none() => {
                    capture = Some(PathBuf::from(args.next().ok_or("--capture-fsr requires an output path")?));
                }
                _ => {
                    return Err(
                        "usage: dx12_present [--frames COUNT] [--fsr AMD_LOADER_DLL [--capture-fsr PATH]] | --temporal-smoke".into(),
                    )
                }
            }
        }
        if frames == Some(0) {
            return Err("--frames must be positive".into());
        }
        if fsr_loader.is_some() && !cfg!(feature = "amd-fsr") {
            return Err("rebuild aether-host with --features amd-fsr to use the AMD SDK".into());
        }
        if capture.is_some() && fsr_loader.is_none() {
            return Err("--capture-fsr requires --fsr".into());
        }
        if temporal_smoke && (frames.is_some() || fsr_loader.is_some()) {
            return Err("--temporal-smoke runs on its own".into());
        }

        let window = Window::open()?;
        let (width, height) = window.size()?;
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::DX12;
        let instance = wgpu::Instance::new(desc);
        let surface = window.surface(&instance)?;
        let use_upscaler = fsr_loader.is_some();
        let mut renderer = if temporal_smoke || use_upscaler {
            pollster::block_on(SurfaceRenderer::open_temporal(
                &instance,
                surface,
                width,
                height,
                [width / 2, height / 2],
            ))?
        } else {
            pollster::block_on(SurfaceRenderer::open(&instance, surface, width, height))?
        };
        require_dx12(&renderer)?;
        if temporal_smoke {
            unsafe {
                let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
            }
            super::temporal_smoke::run(renderer, [width, height], quit_requested)?;
            return Ok(());
        }
        let adapter = renderer.adapter_info();
        let receipt = json!({
            "backend": format!("{:?}", adapter.backend),
            "adapter": adapter.name,
            "driver": adapter.driver,
            "format": format!("{:?}", renderer.format()),
            "width": width, "height": height,
            "present_mode": "Fifo",
            "scene": "reflection_scene",
        });
        let camera = Camera {
            eye: [7.5, 4.2, 8.5],
            target: [0.0, 0.4, 0.0],
            ..Camera::default()
        };
        let meshes = reflection_scene();
        #[cfg(feature = "amd-fsr")]
        let mut upscaler = if let Some(loader) = fsr_loader {
            Some(super::fsr::Preview::open(
                &renderer,
                &loader,
                [width, height],
                camera,
                &meshes,
            )?)
        } else {
            None
        };
        #[cfg(feature = "amd-fsr")]
        let receipt = if let Some(session) = &upscaler {
            let mut receipt = receipt;
            receipt["upscaler"] = json!({"name": "AMD FSR", "provider": session.provider(),
                "render_size": [width / 2, height / 2], "output_size": [width, height]});
            receipt
        } else {
            receipt
        };
        if !use_upscaler {
            renderer.set_scene(camera, &meshes);
        }
        unsafe {
            let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
        }

        let started = Instant::now();
        let mut presented = 0u64;
        while !quit_requested() && frames.is_none_or(|n| presented < u64::from(n)) {
            if frames.is_some() && started.elapsed() > Duration::from_secs(10) {
                return Err(format!("timed out after {presented} present calls").into());
            }
            #[cfg(feature = "amd-fsr")]
            let drew = match &mut upscaler {
                Some(upscaler) => upscaler.present(&mut renderer, presented as u32)?,
                None => renderer.present()?,
            };
            #[cfg(not(feature = "amd-fsr"))]
            let drew = renderer.present()?;
            if drew {
                presented += 1;
            } else {
                std::thread::sleep(Duration::from_millis(16));
            }
        }
        renderer.wait_idle(Duration::from_secs(3))?;
        if frames.is_some_and(|n| presented != u64::from(n)) {
            return Err(format!("window closed after {presented} present calls").into());
        }
        let elapsed_wall_ms = started.elapsed().as_secs_f64() * 1000.0;
        #[cfg(feature = "amd-fsr")]
        if let (Some(session), Some(path)) = (&upscaler, capture) {
            if presented == 0 {
                return Err("no FSR frame was presented".into());
            }
            session.capture(&path)?;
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

    fn require_dx12(renderer: &SurfaceRenderer<'_>) -> Result<(), Box<dyn Error>> {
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

    struct Window(HWND);

    impl Window {
        fn open() -> windows::core::Result<Self> {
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
                    right: 640,
                    bottom: 360,
                    ..Default::default()
                };
                AdjustWindowRect(&mut rect, style, false)?;
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    class,
                    w!("Aether | DX12 PBR Preview"),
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
                .map(Self)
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
            let handle = Win32WindowHandle::new(NonZeroIsize::new(self.0 .0 as isize).unwrap());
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

    fn quit_requested() -> bool {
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
