//! Verify that the requested AMD SDK actually writes an upscaled DX12 image.

#[cfg(not(windows))]
fn main() {
    eprintln!("The AMD FSR probe requires Windows and DX12.");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use aether_render::{
        amd_fsr::{AmdFsr, UpscaleFrame},
        Camera,
    };
    use std::{path::PathBuf, sync::mpsc, time::Duration};
    use wgpu::*;

    let loader = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("expected the AMD FSR loader path")?,
    );
    let mut desc = InstanceDescriptor::new_without_display_handle();
    desc.backends = Backends::DX12;
    let instance = Instance::new(desc);
    let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
        power_preference: PowerPreference::HighPerformance,
        ..Default::default()
    }))?;
    let info = adapter.get_info();
    let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor::default()))?;
    let input = [320, 180];
    let output = [640, 360];
    let mut fsr = AmdFsr::open(&device, &queue, &loader, input, output)?;
    let texture = |format| {
        device.create_texture(&TextureDescriptor {
            label: Some("FSR probe fixture"),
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
    let mut encoder = device.create_command_encoder(&Default::default());
    let clear = |value| Operations {
        load: LoadOp::Clear(value),
        store: StoreOp::Store,
    };
    drop(encoder.begin_render_pass(&RenderPassDescriptor {
        color_attachments: &[
            Some(RenderPassColorAttachment {
                view: &color_view,
                depth_slice: None,
                resolve_target: None,
                ops: clear(Color {
                    r: 0.25,
                    g: 0.5,
                    b: 0.75,
                    a: 1.0,
                }),
            }),
            Some(RenderPassColorAttachment {
                view: &motion_view,
                depth_slice: None,
                resolve_target: None,
                ops: clear(Color::TRANSPARENT),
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

    for frame in 0..5 {
        let jitter = fsr.jitter(frame)?;
        // This constant fixture is invariant to subpixel jitter. All resources use this queue.
        unsafe {
            fsr.dispatch(UpscaleFrame {
                color: &color,
                depth: &depth,
                motion_vectors: &motion,
                camera: Camera::default(),
                jitter,
                elapsed_ms: 16.67,
                reset: frame == 0,
            })?;
        }
    }
    let readback = device.create_buffer(&BufferDescriptor {
        label: Some("FSR output probe pixel"),
        size: 8,
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        TexelCopyTextureInfo {
            texture: fsr.output(),
            mip_level: 0,
            aspect: TextureAspect::All,
            origin: Origin3d {
                x: output[0] / 2,
                y: output[1] / 2,
                z: 0,
            },
        },
        TexelCopyBufferInfo {
            buffer: &readback,
            layout: TexelCopyBufferLayout::default(),
        },
        Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let submission = queue.submit([encoder.finish()]);
    let (send, receive) = mpsc::channel();
    readback.slice(..).map_async(MapMode::Read, move |result| {
        let _ = send.send(result);
    });
    device.poll(PollType::Wait {
        submission_index: Some(submission),
        timeout: Some(Duration::from_secs(10)),
    })?;
    receive.recv_timeout(Duration::from_secs(1))??;
    let data = readback.slice(..).get_mapped_range()?;
    let pixel: Vec<u16> = data
        .chunks_exact(2)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .collect();
    if !(0 < pixel[0] && pixel[0] < pixel[1] && pixel[1] < pixel[2] && pixel[2] < 0x7c00) {
        return Err(
            format!("FSR did not preserve ordered finite color channels: {pixel:04x?}").into(),
        );
    }
    println!(
        "{}",
        serde_json::json!({ "provider": fsr.provider(), "device": info.name,
        "backend": format!("{:?}", info.backend), "driver": info.driver_info,
        "render_size": input, "output_size": output, "frames": 5, "center_rgba16_words": pixel })
    );
    Ok(())
}
