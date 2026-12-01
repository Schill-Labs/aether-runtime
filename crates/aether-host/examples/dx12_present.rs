//! Windows PBR presentation preview.
//! cargo run --locked --release -p aether-host --example dx12_present -- --frames 60
//! Add `--temporal-smoke` instead to verify motion, jitter, HDR and depth on DX12.

#[cfg(windows)]
#[path = "dx12_present/temporal_smoke.rs"]
mod temporal_smoke;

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
        let args: Vec<_> = std::env::args().skip(1).collect();
        let temporal_smoke = args == ["--temporal-smoke"];
        let frames = match args.as_slice() {
            [] => None,
            [_] if temporal_smoke => None,
            [flag, count] if flag == "--frames" => Some(count.parse::<u32>()?),
            _ => return Err("usage: dx12_present [--frames COUNT | --temporal-smoke]".into()),
        };
        if frames == Some(0) {
            return Err("--frames must be positive".into());
        }

        let window = Window::open()?;
        let (width, height) = window.size()?;
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::DX12;
        let instance = wgpu::Instance::new(desc);
        let surface = window.surface(&instance)?;
        if temporal_smoke {
            let renderer = pollster::block_on(SurfaceRenderer::open_temporal(
                &instance,
                surface,
                width,
                height,
                [320, 180],
            ))?;
            require_dx12(&renderer)?;
            unsafe {
                let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
            }
            return Ok(super::temporal_smoke::run(
                renderer,
                [width, height],
                quit_requested,
            )?);
        }
        let mut renderer =
            pollster::block_on(SurfaceRenderer::open(&instance, surface, width, height))?;
        require_dx12(&renderer)?;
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
        renderer.set_scene(
            Camera {
                eye: [7.5, 4.2, 8.5],
                target: [0.0, 0.4, 0.0],
                ..Camera::default()
            },
            &reflection_scene(),
        );
        unsafe {
            let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
        }

        let started = Instant::now();
        let mut presented = 0u64;
        while !quit_requested() && frames.is_none_or(|n| presented < u64::from(n)) {
            if frames.is_some() && started.elapsed() > Duration::from_secs(10) {
                return Err(format!("timed out after {presented} present calls").into());
            }
            if renderer.present()? {
                presented += 1;
            } else {
                std::thread::sleep(Duration::from_millis(16));
            }
        }
        renderer.wait_idle(Duration::from_secs(3))?;
        if frames.is_some_and(|n| presented != u64::from(n)) {
            return Err(format!("window closed after {presented} present calls").into());
        }
        println!(
            "{}",
            json!({
                "surface": receipt,
                "presented_frames": presented,
                "elapsed_wall_ms": started.elapsed().as_secs_f64() * 1000.0,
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
