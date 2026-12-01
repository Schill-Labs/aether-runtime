use super::display::Display;
use super::game::Scene;
use super::win::{quit_requested, Window};
use aether_render::{nvidia_framegen::Presenter, RenderError, Renderer};
use serde_json::json;
use std::error::Error;
use std::path::Path;
use std::time::{Duration, Instant};

pub(super) fn windowed(
    instance: &wgpu::Instance,
    window: &Window,
    plugins: &Path,
    (width, height): (u32, u32),
    frame_limit: Option<u32>,
) -> Result<(), Box<dyn Error>> {
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))?;
    let info = adapter.get_info();
    let (mut renderer, ()) = pollster::block_on(Renderer::open_temporal_with(&adapter, |_, _| {
        Ok(([width, height], ()))
    }))?;
    let mut scene = Scene::load(true)?;
    let geometry = scene.geometry().ok_or("Orb Rush meshes are missing")?;
    renderer.set_indexed_meshes(&geometry.meshes)?;
    renderer.set_clear(geometry.clear);
    renderer.set_light(geometry.light);

    let (device, _) = renderer.device_queue().ok_or("DX12 device is missing")?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let sdr = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("DLSS-G scene color before UI"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = sdr.create_view(&Default::default());
    // The renderer and window outlive the presenter and stay on this thread.
    let mut presenter = unsafe { Presenter::open(device, plugins, window.raw(), [width, height]) }?;
    let mut display: Option<Display> = None;
    let mut real = 0u32;
    let mut generated = 0u64;
    let mut vendor_presented = 0u64;
    let mut status = 0u32;
    let mut dxgi_status = 0u32;
    let mut focused = 0u32;
    window.activate();
    let started = Instant::now();
    let mut last = started;
    while !quit_requested() && frame_limit.is_none_or(|count| real < count) {
        focused += u32::from(window.focused());
        presenter.begin_frame(real)?;
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f64().clamp(0.001, 0.1);
        last = now;
        scene.update(real, true, window.movement(), dt)?;
        renderer.set_temporal_scene(scene.camera(), scene.instances())?;
        presenter.begin_render()?;
        let result = renderer.render_temporal(|frame| {
            display
                .get_or_insert_with(|| Display::new(frame.device, format, frame.color))
                .draw(frame.device, frame.queue, &view);
            // All three tagged inputs and the SDR target belong to this renderer.
            unsafe { presenter.present(&frame, &sdr) }
                .map_err(|err| RenderError::Temporal(err.to_string()))
        })?;
        status |= result.status;
        dxgi_status |= result.dxgi_status;
        vendor_presented += u64::from(result.frames_presented);
        if result.status == 0 && result.dxgi_status == 0 {
            generated += u64::from(result.frames_presented.saturating_sub(1));
        }
        real += 1;
        if frame_limit.is_some_and(|count| {
            started.elapsed()
                > Duration::from_secs(10) + Duration::from_millis(u64::from(count) * 100)
        }) {
            return Err(format!("DLSS-G window timed out after {real} rendered frames").into());
        }
    }
    println!(
        "{}",
        json!({
            "scene": scene.name(),
            "geometry": scene.geometry_receipt(),
            "goal": scene.goal(),
            "backend": format!("{:?}", info.backend),
            "adapter": info.name,
            "driver": info.driver,
            "extent": [width, height],
            "headless": false,
            "presentation": "NVIDIA Streamline DXGI proxy",
            "frame_generation": "DLSS Frame Generation",
            "rendered_frames": real,
            "foreground_frames": focused,
            "streamline_reported_presents": vendor_presented,
            "streamline_reported_generated_frames": generated,
            "streamline_status_mask": status,
            "dxgi_status_mask": dxgi_status,
            "elapsed_wall_ms": started.elapsed().as_secs_f64() * 1000.0,
        })
    );
    if frame_limit.is_some() && (status != 0 || dxgi_status != 0 || generated == 0) {
        return Err(format!("DLSS-G reported no clean generation (status={status:#x}, DXGI={dxgi_status:#x}, generated={generated})").into());
    }
    Ok(())
}
