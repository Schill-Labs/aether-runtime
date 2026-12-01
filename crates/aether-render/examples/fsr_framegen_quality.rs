//! Compare actual FSR interpolation with separate PBR midpoint renders.
#[cfg(not(windows))]
fn main() {
    eprintln!("This quality probe requires Windows and DX12.");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    win::capture()
}

#[cfg(windows)]
mod win {
    use aether_render::{
        amd_framegen::AmdFrameGeneration, Camera, IndexedMesh, Light, MeshInstance, RenderError,
        Renderer, TemporalInstance, Vertex,
    };
    use serde_json::{json, Value};
    use std::{error::Error, fs, path::PathBuf, time::Instant};

    const SIZE: [u32; 2] = [1280, 720];
    const SAMPLES: [u32; 6] = [8, 11, 14, 17, 20, 23];
    const TICK_MS: f32 = 1000.0 / 60.0;
    const CAMERA_Z: f32 = 8.0;
    const FOREGROUND_Z: f32 = 2.4;
    const FOV_Y: f32 = 45.0;

    #[derive(Clone, Copy)]
    struct Pose {
        camera: [f32; 2],
        foreground: [f32; 2],
    }

    impl Pose {
        fn at(tick: f32) -> Self {
            Self {
                camera: [0.65 * (0.24 * tick).sin(), 0.18 * (0.18 * tick).cos()],
                foreground: [2.1 * (0.31 * tick).sin(), 0.47 * (0.27 * tick).cos()],
            }
        }

        fn camera(self) -> Camera {
            Camera {
                eye: [self.camera[0], self.camera[1], CAMERA_Z],
                target: [self.camera[0], self.camera[1], 0.0],
                fovy_deg: FOV_Y,
                ..Camera::default()
            }
        }

        fn json(self) -> Value {
            json!({"camera_xy": self.camera, "foreground_xy": self.foreground})
        }
    }

    fn quad(left: f32, right: f32, bottom: f32, top: f32) -> IndexedMesh {
        IndexedMesh {
            vertices: [[left, bottom], [right, bottom], [right, top], [left, top]]
                .map(|[x, y]| Vertex {
                    position: [x, y, 0.0],
                    normal: [0.0, 0.0, 1.0],
                })
                .to_vec(),
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        }
    }

    fn scene() -> (Vec<IndexedMesh>, Vec<TemporalInstance>) {
        let mut meshes = Vec::new();
        let mut instances = Vec::new();
        let mut add = |mesh, material| {
            instances.push(TemporalInstance {
                id: meshes.len() as u64 + 1,
                mesh: material,
            });
            meshes.push(mesh);
        };
        for (index, albedo) in [
            [0.94, 0.025, 0.015],
            [0.43, 0.035, 0.01],
            [0.8, 0.08, 0.015],
        ]
        .into_iter()
        .enumerate()
        {
            let left = -0.9 + index as f32 * 0.6;
            add(
                quad(left, left + 0.6, -0.9, 0.9),
                MeshInstance::dielectric([0.0, 0.0, FOREGROUND_Z], 1.0, albedo, 0.82),
            );
        }
        for y in -5i32..5 {
            for x in -8i32..8 {
                let albedo = match (x + 2 * y).rem_euclid(5) {
                    0 => [0.18, 0.23, 0.36],
                    1 => [0.49, 0.53, 0.59],
                    2 => [0.06, 0.11, 0.20],
                    3 => [0.25, 0.31, 0.35],
                    _ => [0.35, 0.39, 0.47],
                };
                add(
                    quad(0.0, 1.0, 0.0, 1.0),
                    MeshInstance::dielectric([x as f32, y as f32, 0.0], 1.0, albedo, 0.92),
                );
            }
        }
        (meshes, instances)
    }

    fn place(
        renderer: &mut Renderer,
        instances: &mut [TemporalInstance],
        pose: Pose,
    ) -> Result<(), RenderError> {
        for instance in &mut instances[..3] {
            instance.mesh.position = [pose.foreground[0], pose.foreground[1], FOREGROUND_Z];
        }
        renderer.set_temporal_scene(pose.camera(), instances)
    }

    fn temporal_error(error: Box<dyn Error>) -> RenderError {
        RenderError::Temporal(error.to_string())
    }

    pub fn capture() -> Result<(), Box<dyn Error>> {
        let mut args = std::env::args_os().skip(1);
        let loader = PathBuf::from(args.next().ok_or("expected AMD DX12 loader path")?);
        let output = PathBuf::from(args.next().ok_or("expected a new capture directory")?);
        if args.next().is_some() {
            return Err("usage: fsr_framegen_quality <loader.dll> <new-directory>".into());
        }
        fs::create_dir(&output)?;

        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::DX12;
        let instance = wgpu::Instance::new(descriptor);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))?;
        let info = adapter.get_info();
        let (mut renderer, mut fg) =
            pollster::block_on(Renderer::open_temporal_with(&adapter, |device, queue| {
                AmdFrameGeneration::open(device, queue, &loader, SIZE)
                    .map(|fg| (SIZE, fg))
                    .map_err(temporal_error)
            }))?;
        let (meshes, mut instances) = scene();
        renderer.set_indexed_meshes(&meshes)?;
        renderer.set_light(Light {
            direction: [0.25, 0.4, 1.0],
            color: [1.0; 3],
            intensity: 2.2,
        });
        renderer.set_temporal_jitter([0.0; 2])?;

        let started = Instant::now();
        let mut previous = None;
        let mut sample_receipts = Vec::with_capacity(SAMPLES.len());
        for tick in 0..=*SAMPLES.last().unwrap() {
            let pose = Pose::at(tick as f32);
            place(&mut renderer, &mut instances, pose)?;
            let is_current = SAMPLES.contains(&tick);
            let is_previous = SAMPLES.contains(&(tick + 1));
            let (rendered, generated) = renderer.render_temporal(|frame| {
                if frame.reset != (tick == 0) {
                    return Err(RenderError::Temporal(
                        "unexpected temporal history reset".into(),
                    ));
                }
                let rendered = (is_previous || is_current)
                    .then(|| fg.capture_rgba16(frame.color))
                    .transpose()
                    .map_err(temporal_error)?;
                // This callback owns the renderer's inputs and shares the SDK device and queue.
                unsafe { fg.dispatch(frame, TICK_MS).map_err(temporal_error)? };
                let generated = is_current
                    .then(|| fg.capture_rgba16(fg.output()))
                    .transpose()
                    .map_err(temporal_error)?;
                Ok((rendered, generated))
            })?;
            if let Some(generated) = generated {
                let rendered = rendered.ok_or("missing rendered endpoint")?;
                let prior = previous.take().ok_or("missing previous endpoint")?;
                if generated == prior || generated == rendered {
                    return Err(format!(
                        "tick {tick} returned an endpoint instead of interpolation"
                    )
                    .into());
                }
                let folder = output.join(format!("pair-{tick:02}"));
                fs::create_dir(&folder)?;
                fs::write(folder.join("previous.rgba16f"), prior)?;
                fs::write(folder.join("current.rgba16f"), rendered)?;
                fs::write(folder.join("generated.rgba16f"), generated)?;
                sample_receipts.push(json!({
                    "end_tick": tick,
                    "previous": Pose::at(tick as f32 - 1.0).json(),
                    "midpoint": Pose::at(tick as f32 - 0.5).json(),
                    "current": pose.json(),
                }));
            } else if is_previous {
                previous = rendered;
            }
        }

        // Only full-tick renders entered the SDK. Ground truth is rendered after capture.
        renderer.reset_temporal_history();
        for tick in SAMPLES {
            place(&mut renderer, &mut instances, Pose::at(tick as f32 - 0.5))?;
            let rendered = renderer
                .render_temporal(|frame| fg.capture_rgba16(frame.color).map_err(temporal_error))?;
            fs::write(
                output.join(format!("pair-{tick:02}/midpoint.rgba16f")),
                rendered,
            )?;
        }
        let (provider, provider_id) = fg.provider();
        let receipt = json!({
            "adapter": info.name,
            "driver": info.driver,
            "driver_info": info.driver_info,
            "backend": format!("{:?}", info.backend),
            "provider": provider,
            "provider_id": format!("{provider_id:016x}"),
            "render_extent": SIZE,
            "generated_extent": [fg.output().width(), fg.output().height()],
            "color_format": "little-endian RGBA16F linear, top-left row-major",
            "previous_minus_current_motion": "unjittered render pixels",
            "jitter_px": [0.0, 0.0],
            "full_tick_ms": TICK_MS,
            "full_tick_frames": SAMPLES.last().unwrap() + 1,
            "elapsed_capture_wall_ms": started.elapsed().as_secs_f64() * 1000.0,
            "fixture": {
                "camera_z": CAMERA_Z, "background_z": 0.0, "foreground_z": FOREGROUND_Z,
                "foreground_half_extents": [0.9, 0.9], "vertical_fov_deg": FOV_Y,
            },
            "pairs": sample_receipts,
        });
        fs::write(
            output.join("capture.json"),
            serde_json::to_vec_pretty(&receipt)?,
        )?;
        println!("{}", serde_json::to_string(&receipt)?);
        Ok(())
    }
}
