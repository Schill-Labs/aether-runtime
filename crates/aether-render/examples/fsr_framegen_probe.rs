//! Manually generate and read back an AMD FSR in-between frame.
//! Set `AETHER_AMD_FSR_SDK` to SDK 2.4's Kits/FidelityFX directory.
//! cargo run --locked --release -p aether-render --features amd-fsr-framegen --example fsr_framegen_probe -- <loader.dll> [evidence-directory]

#[cfg(not(windows))]
fn main() {
    eprintln!("The AMD FSR frame-generation probe requires Windows and DX12.");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    win::probe()
}

#[cfg(windows)]
mod win {
    use aether_render::{amd_framegen::AmdFrameGeneration, Camera, TemporalFrame};
    use std::error::Error;
    use std::io::Write;
    use std::path::PathBuf;
    use wgpu::*;

    const SIZE: [u32; 2] = [640, 360];
    const STEP: u32 = 28;
    const FIXTURE: &str = r#"
        @group(0) @binding(0) var<uniform> motion: vec4<f32>;
        @vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
            let coordinates = array<vec2<f32>, 3>(
                vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0)
            );
            return vec4<f32>(coordinates[i], 0.0, 1.0);
        }
        struct Pixel {
            @location(0) color: vec4<f32>,
            @location(1) velocity: vec2<f32>,
            @builtin(frag_depth) depth: f32,
        };
        @fragment fn pixel(@builtin(position) p: vec4<f32>) -> Pixel {
            let checker = f32((u32(p.x) / 24 + u32(p.y) / 24) % 2);
            let background = 0.08 + checker * 0.035;
            if (abs(p.x - motion.x) < 38.0 && abs(p.y - 180.0) < 43.0) {
                let stripes = f32((u32(abs(p.x - motion.x)) / 6) % 2);
                return Pixel(vec4<f32>(1.28 + stripes * 0.16, 0.08, 0.04, 1.0),
                    vec2<f32>(motion.y, 0.0), 0.94);
            }
            return Pixel(vec4<f32>(background, background, background, 1.0), vec2<f32>(0.0), 0.99);
        }
    "#;

    pub fn probe() -> Result<(), Box<dyn Error>> {
        let mut args = std::env::args_os().skip(1);
        let loader = PathBuf::from(args.next().ok_or("expected the AMD FSR loader path")?);
        let evidence = args.next().map(PathBuf::from);
        if args.next().is_some() {
            return Err("usage: fsr_framegen_probe <loader.dll> [evidence-directory]".into());
        }
        let mut desc = InstanceDescriptor::new_without_display_handle();
        desc.backends = Backends::DX12;
        let instance = Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
            power_preference: PowerPreference::HighPerformance,
            ..Default::default()
        }))?;
        let info = adapter.get_info();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&DeviceDescriptor::default()))?;
        let mut fg = AmdFrameGeneration::open(&device, &queue, &loader, SIZE)?;

        let texture = |format, extra| {
            device.create_texture(&TextureDescriptor {
                label: Some("frame generation fixture"),
                size: Extent3d {
                    width: SIZE[0],
                    height: SIZE[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT | extra,
                view_formats: &[],
            })
        };
        let color = texture(TextureFormat::Rgba16Float, TextureUsages::COPY_SRC);
        let motion = texture(TextureFormat::Rg16Float, TextureUsages::empty());
        let depth = texture(TextureFormat::Depth32Float, TextureUsages::empty());
        let color_view = color.create_view(&Default::default());
        let motion_view = motion.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());

        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("moving HDR rectangle with depth and known motion"),
            source: ShaderSource::Wgsl(FIXTURE.into()),
        });
        let target = |format| {
            Some(ColorTargetState {
                format,
                blend: None,
                write_mask: ColorWrites::ALL,
            })
        };
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("pixel"),
                targets: &[
                    target(TextureFormat::Rgba16Float),
                    target(TextureFormat::Rg16Float),
                ],
                compilation_options: Default::default(),
            }),
            depth_stencil: Some(DepthStencilState {
                format: TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            primitive: Default::default(),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let motion_uniform = device.create_buffer(&BufferDescriptor {
            label: None,
            size: 16,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bindings = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[BindGroupEntry {
                binding: 0,
                resource: motion_uniform.as_entire_binding(),
            }],
        });

        let mut endpoints = Vec::with_capacity(2);
        for index in 0..5 {
            let uniforms = [
                200.0 + (index * STEP) as f32,
                if index == 0 { 0.0 } else { -(STEP as f32) },
                0.0,
                0.0,
            ];
            queue.write_buffer(&motion_uniform, 0, bytemuck::cast_slice(&uniforms));
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let attachment = |view| {
                    Some(RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: Operations {
                            load: LoadOp::Clear(Color::BLACK),
                            store: StoreOp::Store,
                        },
                    })
                };
                let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                    color_attachments: &[attachment(&color_view), attachment(&motion_view)],
                    depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                        view: &depth_view,
                        depth_ops: Some(Operations {
                            load: LoadOp::Clear(1.0),
                            store: StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &bindings, &[]);
                pass.draw(0..3, 0..1);
            }
            queue.submit([encoder.finish()]);

            if index >= 3 {
                endpoints.push(fg.capture_rgba16(&color)?);
            }
            // All textures initialized on this device and held exclusively during dispatch.
            unsafe {
                fg.dispatch(
                    TemporalFrame {
                        device: &device,
                        queue: &queue,
                        color: &color,
                        depth: &depth,
                        motion_vectors: &motion,
                        width: SIZE[0],
                        height: SIZE[1],
                        camera: Camera::default(),
                        jitter: [0.0; 2],
                        reset: index == 0,
                    },
                    1000.0 / 60.0,
                )?;
            }
        }
        let generated = fg.capture_rgba16(fg.output())?;
        let first = foreground_x(&endpoints[0])?;
        let last = foreground_x(&endpoints[1])?;
        let middle = foreground_x(&generated)?;
        let fraction = (middle - first) / (last - first);
        if (last - first - STEP as f64).abs() > 1.0
            || !(0.1..0.9).contains(&fraction)
            || generated == endpoints[0]
            || generated == endpoints[1]
        {
            return Err(format!("SDK output did not interpolate the moving object: {first:.2}, {middle:.2}, {last:.2}").into());
        }

        if let Some(dir) = evidence {
            std::fs::create_dir_all(&dir)?;
            for (name, bytes) in [
                ("previous.rgba16f", &endpoints[0]),
                ("generated.rgba16f", &generated),
                ("current.rgba16f", &endpoints[1]),
            ] {
                std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(dir.join(name))?
                    .write_all(bytes)?;
            }
        }
        let (provider, id) = fg.provider();
        println!(
            "{}",
            serde_json::json!({
                "provider": provider, "provider_id": format!("{id:016x}"),
                "actual_interpolation": true, "backend": format!("{:?}", info.backend), "adapter": info.name,
                "driver": info.driver, "extent": SIZE, "input_frames": 5, "verified_between_frame_ids": [3,4],
                "fixture": "translated HDR rectangle with rendered depth and motion",
                "previous_centroid_x": first, "generated_centroid_x": middle, "current_centroid_x": last,
                "position_fraction_between_endpoints": fraction, "readback_bytes_per_frame": generated.len(),
            })
        );
        Ok(())
    }

    fn foreground_x(data: &[u8]) -> Result<f64, Box<dyn Error>> {
        let mut count = 0u64;
        let mut x_sum = 0u64;
        for (index, pixel) in data.chunks_exact(8).enumerate() {
            let red = u16::from_le_bytes([pixel[0], pixel[1]]);
            let green = u16::from_le_bytes([pixel[2], pixel[3]]);
            if (0x3a00..0x7c00).contains(&red) && green < 0x3600 {
                count += 1;
                x_sum += (index % SIZE[0] as usize) as u64;
            }
        }
        if count < 100 {
            return Err("readback did not contain the foreground object".into());
        }
        Ok(x_sum as f64 / count as f64 + 0.5)
    }
}
