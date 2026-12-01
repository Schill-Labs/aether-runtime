//! Check actual DirectX 12 DLSS Super Resolution writes with a constant HDR fixture.
//! Set `AETHER_NVIDIA_DLSS_SDK` to the NVIDIA DLSS SDK v310.9.16 root and run
//! `cargo run --locked --release -p aether-render --features nvidia-dlss --example dlss_probe -- <nvngx_dlss.dll>`.

#[cfg(not(windows))]
fn main() {
    eprintln!("The NVIDIA DLSS probe requires Windows and DX12.");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use aether_render::{nvidia_dlss::NvidiaDlss, Camera, TemporalFrame};
    use std::path::PathBuf;
    use wgpu::*;

    let mut desc = InstanceDescriptor::new_without_display_handle();
    desc.backends = Backends::DX12;
    let instance = Instance::new(desc);
    let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
        power_preference: PowerPreference::HighPerformance,
        ..Default::default()
    }))?;
    let info = adapter.get_info();
    if info.vendor != 0x10de {
        println!(
            "{}",
            serde_json::json!({
                "actual_dispatch": false, "supported": false, "reason": "NVIDIA DX12 GPU required",
                "device": info.name, "vendor": info.vendor, "backend": format!("{:?}", info.backend),
            })
        );
        return Ok(());
    }

    let mut args = std::env::args_os().skip(1);
    let dll = PathBuf::from(args.next().ok_or("expected a path to nvngx_dlss.dll")?);
    let data = args.next().map(PathBuf::from).unwrap_or_else(|| {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("AetherEngine")
            .join("ngx")
    });
    if args.next().is_some() {
        return Err("usage: dlss_probe <nvngx_dlss.dll> [NGX app data directory]".into());
    }

    let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor::default()))?;
    let input = [640, 360];
    let output = [1280, 720];
    let mut dlss = NvidiaDlss::open(&device, &queue, &dll, &data, input, output)?;
    let texture = |format| {
        device.create_texture(&TextureDescriptor {
            label: Some("NGX verification fixture"),
            size: Extent3d {
                width: input[0],
                height: input[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
    };
    let color = texture(TextureFormat::Rgba16Float);
    let depth = texture(TextureFormat::Depth32Float);
    let motion = texture(TextureFormat::Rg16Float);
    let color_view = color.create_view(&Default::default());
    let depth_view = depth.create_view(&Default::default());
    let motion_view = motion.create_view(&Default::default());
    let clear = |rgb: [f64; 3]| {
        let mut encoder = device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[
                Some(RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color {
                            r: rgb[0],
                            g: rgb[1],
                            b: rgb[2],
                            a: 1.0,
                        }),
                        store: StoreOp::Store,
                    },
                }),
                Some(RenderPassColorAttachment {
                    view: &motion_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                }),
            ],
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(Operations {
                    load: LoadOp::Clear(0.8),
                    store: StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        }));
        queue.submit([encoder.finish()]);
    };
    let frame = |reset| TemporalFrame {
        device: &device,
        queue: &queue,
        color: &color,
        depth: &depth,
        motion_vectors: &motion,
        width: input[0],
        height: input[1],
        camera: Camera::default(),
        jitter: [0.0; 2],
        reset,
    };
    let center = ((output[1] / 2 * output[0] + output[0] / 2) * 8) as usize;
    let pixel = |data: &[u8]| -> [u16; 4] {
        std::array::from_fn(|i| {
            u16::from_le_bytes([data[center + i * 2], data[center + i * 2 + 1]])
        })
    };

    clear([0.25, 0.5, 0.75]);
    for index in 0..4 {
        // Same device and queue, with the three source textures exclusively held by this probe.
        unsafe {
            dlss.dispatch(frame(index == 0))?;
        }
    }
    let first = dlss.capture_rgba16()?;
    let first_pixel = pixel(&first);
    if !(0 < first_pixel[0]
        && first_pixel[0] < first_pixel[1]
        && first_pixel[1] < first_pixel[2]
        && first_pixel[2] < 0x7c00)
    {
        return Err(format!("invalid DLSS RGB readback: {first_pixel:04x?}").into());
    }

    clear([0.75, 0.5, 0.25]);
    unsafe {
        dlss.dispatch(frame(true))?;
    }
    let reset_pixel = pixel(&dlss.capture_rgba16()?);
    if !(0 < reset_pixel[2]
        && reset_pixel[2] < reset_pixel[1]
        && reset_pixel[1] < reset_pixel[0]
        && reset_pixel[0] < 0x7c00)
    {
        return Err(format!("DLSS did not process the changed fixture: {reset_pixel:04x?}").into());
    }
    println!(
        "{}",
        serde_json::json!({
            "provider": "NVIDIA DLSS Super Resolution", "actual_dispatch": true, "supported": true,
            "device": info.name, "backend": format!("{:?}", info.backend), "driver": info.driver,
            "loaded_module": dlss.loaded_module(), "mode": "performance",
            "render_size": input, "output_size": output, "frames": 5,
            "readback_bytes": first.len(), "center_rgba16_words": first_pixel,
            "reset_center_rgba16_words": reset_pixel, "fixture": "constant HDR, depth and zero motion",
        })
    );
    Ok(())
}
