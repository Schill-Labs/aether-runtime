use aether_render::{
    amd_fsr::{AmdFsr, UpscaleFrame},
    Camera, MeshInstance, RenderError, SurfaceRenderer, TemporalInstance,
};
use std::{error::Error, path::Path, time::Instant};
use wgpu::*;

pub struct Preview {
    fsr: AmdFsr,
    pipeline: RenderPipeline,
    inputs: BindGroup,
    camera: Camera,
    scene: Vec<TemporalInstance>,
    previous_frame: Option<Instant>,
}

impl Preview {
    pub fn open(
        renderer: &SurfaceRenderer<'_>,
        loader: &Path,
        [width, height]: [u32; 2],
        camera: Camera,
        meshes: &[MeshInstance],
    ) -> Result<Self, Box<dyn Error>> {
        let (device, queue) = renderer.device_queue();
        let fsr = AmdFsr::open(
            device,
            queue,
            loader,
            [width / 2, height / 2],
            [width, height],
        )?;
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("AMD FSR display conversion"),
            source: ShaderSource::Wgsl(DISPLAY_SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("AMD FSR SDR preview"),
            layout: None,
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState::default(),
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(renderer.format().into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let view = fsr.output().create_view(&Default::default());
        let inputs = device.create_bind_group(&BindGroupDescriptor {
            label: Some("AMD FSR HDR output texture"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[BindGroupEntry {
                binding: 0,
                resource: BindingResource::TextureView(&view),
            }],
        });
        let scene = meshes
            .iter()
            .enumerate()
            .map(|(id, &mesh)| TemporalInstance {
                id: id as u64,
                mesh,
            })
            .collect();
        Ok(Self {
            fsr,
            pipeline,
            inputs,
            camera,
            scene,
            previous_frame: None,
        })
    }

    pub fn provider(&self) -> &str {
        self.fsr.provider()
    }

    pub fn capture(&self, path: &Path) -> Result<(), Box<dyn Error>> {
        use std::io::Write;
        let data = self.fsr.capture_rgba16()?;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?
            .write_all(&data)?;
        Ok(())
    }

    pub fn present(
        &mut self,
        renderer: &mut SurfaceRenderer<'_>,
        index: u32,
    ) -> Result<bool, Box<dyn Error>> {
        if let Some(cube) = self.scene.first_mut() {
            cube.mesh.yaw = (index % 360) as f32 * 0.01;
        }
        renderer.set_temporal_scene(self.camera, &self.scene)?;
        renderer.set_temporal_jitter(self.fsr.jitter(index)?)?;
        let drew = renderer.present_composited(|frame, surface| {
            let now = Instant::now();
            let elapsed_ms = self.previous_frame.replace(now).map_or(16.67, |last| {
                now.duration_since(last).as_secs_f32() * 1000.0
            });
            // A single render thread owns the submission order and the temporal resources.
            unsafe {
                self.fsr.dispatch(UpscaleFrame {
                    color: frame.color,
                    depth: frame.depth,
                    motion_vectors: frame.motion_vectors,
                    camera: frame.camera,
                    jitter: frame.jitter,
                    elapsed_ms,
                    reset: frame.reset,
                })
            }
            .map_err(|error| RenderError::Temporal(error.to_string()))?;
            let mut encoder = frame.device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                    label: Some("Display AMD FSR result"),
                    color_attachments: &[Some(RenderPassColorAttachment {
                        view: surface,
                        depth_slice: None,
                        resolve_target: None,
                        ops: Operations {
                            load: LoadOp::Clear(Color::BLACK),
                            store: StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.inputs, &[]);
                pass.draw(0..3, 0..1);
            }
            frame.queue.submit([encoder.finish()]);
            Ok(())
        })?;
        Ok(drew)
    }
}

const DISPLAY_SHADER: &str = r#"
@group(0) @binding(0) var upscaled : texture_2d<f32>;

@vertex fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let vertices = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4(vertices[index], 0.0, 1.0);
}

@fragment fn fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let hdr = max(textureLoad(upscaled, vec2<i32>(position.xy), 0).rgb, vec3(0.0));
    let mapped = hdr * (2.51 * hdr + 0.03) / (hdr * (2.43 * hdr + 0.59) + 0.14);
    return vec4(clamp(mapped, vec3(0.0), vec3(1.0)), 1.0);
}
"#;
