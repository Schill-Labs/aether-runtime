use super::win::Provider;
#[cfg(feature = "amd-fsr")]
use aether_render::amd_fsr::{AmdFsr, UpscaleFrame};
#[cfg(feature = "intel-xess")]
use aether_render::intel_xess::IntelXess;
#[cfg(feature = "nvidia-dlss")]
use aether_render::nvidia_dlss::NvidiaDlss;
use aether_render::{RenderError, TemporalFrame};
use serde_json::{json, Value};
#[cfg(feature = "amd-fsr")]
use std::time::Instant;
use std::{error::Error, path::Path};
use wgpu::*;

pub struct Upscaler {
    backend: Backend,
    input: [u32; 2],
    #[cfg(feature = "amd-fsr")]
    previous_frame: Option<Instant>,
}

enum Backend {
    #[cfg(feature = "amd-fsr")]
    Fsr(AmdFsr),
    #[cfg(feature = "nvidia-dlss")]
    Dlss(NvidiaDlss),
    #[cfg(feature = "intel-xess")]
    Xess(IntelXess),
}

impl Upscaler {
    pub fn open(
        device: &Device,
        queue: &Queue,
        kind: Provider,
        loader: &Path,
        input: [u32; 2],
        output: [u32; 2],
    ) -> Result<Self, Box<dyn Error>> {
        let (backend, input) = match kind {
            #[cfg(feature = "amd-fsr")]
            Provider::Fsr => (
                Backend::Fsr(AmdFsr::open(device, queue, loader, input, output)?),
                input,
            ),
            #[cfg(feature = "nvidia-dlss")]
            Provider::Dlss => {
                let data = std::env::var_os("LOCALAPPDATA")
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir)
                    .join("AetherEngine")
                    .join("ngx");
                (
                    Backend::Dlss(NvidiaDlss::open(
                        device, queue, loader, &data, input, output,
                    )?),
                    input,
                )
            }
            #[cfg(feature = "intel-xess")]
            Provider::Xess => {
                let xess = IntelXess::open(device, queue, loader, output)?;
                let extent = xess.input_extent();
                (Backend::Xess(xess), extent)
            }
            #[allow(unreachable_patterns)]
            _ => return Err("rebuild with the requested upscaler Cargo feature".into()),
        };
        Ok(Self {
            backend,
            input,
            #[cfg(feature = "amd-fsr")]
            previous_frame: None,
        })
    }

    pub fn input(&self) -> [u32; 2] {
        self.input
    }

    pub fn info(&self, input: [u32; 2], output: [u32; 2]) -> Value {
        match &self.backend {
            #[cfg(feature = "amd-fsr")]
            Backend::Fsr(fsr) => json!({ "name": "AMD FSR", "provider": fsr.provider(),
                "render_size": input, "output_size": output }),
            #[cfg(feature = "nvidia-dlss")]
            Backend::Dlss(dlss) => {
                json!({ "name": "NVIDIA DLSS Super Resolution", "mode": "performance",
                "loaded_module": dlss.loaded_module(), "render_size": input, "output_size": output })
            }
            #[cfg(feature = "intel-xess")]
            Backend::Xess(xess) => {
                json!({ "name": "Intel XeSS Super Resolution", "mode": "performance",
                "version": xess.version(), "render_size": input, "output_size": output })
            }
        }
    }

    pub fn jitter(&mut self, index: u32) -> Result<[f32; 2], Box<dyn Error>> {
        match &mut self.backend {
            #[cfg(feature = "amd-fsr")]
            Backend::Fsr(fsr) => fsr.jitter(index),
            #[cfg(feature = "nvidia-dlss")]
            Backend::Dlss(_) => Ok(halton_jitter(index, 32)),
            #[cfg(feature = "intel-xess")]
            Backend::Xess(xess) => {
                let ratio = xess.output().width() as f32 / self.input[0] as f32;
                Ok(halton_jitter(index, (8.0 * ratio * ratio).ceil() as u32))
            }
        }
    }

    /// The preview owns submission order on this device and the input textures come from the renderer.
    pub fn dispatch(&mut self, frame: TemporalFrame<'_>) -> Result<(), RenderError> {
        let result = match &mut self.backend {
            #[cfg(feature = "amd-fsr")]
            Backend::Fsr(fsr) => {
                let now = Instant::now();
                let elapsed_ms = self.previous_frame.replace(now).map_or(16.67, |last| {
                    now.duration_since(last).as_secs_f32() * 1000.0
                });
                unsafe {
                    fsr.dispatch(UpscaleFrame {
                        color: frame.color,
                        depth: frame.depth,
                        motion_vectors: frame.motion_vectors,
                        camera: frame.camera,
                        jitter: frame.jitter,
                        elapsed_ms: elapsed_ms.max(f32::EPSILON),
                        reset: frame.reset,
                    })
                }
            }
            #[cfg(feature = "nvidia-dlss")]
            Backend::Dlss(dlss) => unsafe { dlss.dispatch(frame) },
            #[cfg(feature = "intel-xess")]
            Backend::Xess(xess) => unsafe { xess.dispatch(frame) },
        };
        result.map_err(|error| RenderError::Temporal(error.to_string()))
    }

    pub fn capture(&self, path: &Path) -> Result<(), Box<dyn Error>> {
        use std::io::Write;
        let pixels = match &self.backend {
            #[cfg(feature = "amd-fsr")]
            Backend::Fsr(fsr) => fsr.capture_rgba16()?,
            #[cfg(feature = "nvidia-dlss")]
            Backend::Dlss(dlss) => dlss.capture_rgba16()?,
            #[cfg(feature = "intel-xess")]
            Backend::Xess(xess) => xess.capture_rgba16()?,
        };
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?
            .write_all(&pixels)?;
        Ok(())
    }

    fn output(&self) -> &Texture {
        match &self.backend {
            #[cfg(feature = "amd-fsr")]
            Backend::Fsr(fsr) => fsr.output(),
            #[cfg(feature = "nvidia-dlss")]
            Backend::Dlss(dlss) => dlss.output(),
            #[cfg(feature = "intel-xess")]
            Backend::Xess(xess) => xess.output(),
        }
    }
}

#[cfg(any(feature = "nvidia-dlss", feature = "intel-xess"))]
fn halton_jitter(frame: u32, phases: u32) -> [f32; 2] {
    fn halton(mut index: u32, radix: u32) -> f32 {
        let mut value = 0.0;
        let mut fraction = 1.0;
        while index != 0 {
            fraction /= radix as f32;
            value += fraction * (index % radix) as f32;
            index /= radix;
        }
        value
    }
    let phase = frame % phases.max(1) + 1;
    [halton(phase, 2) - 0.5, halton(phase, 3) - 0.5]
}

pub struct Display {
    pipeline: RenderPipeline,
    inputs: BindGroup,
}

impl Display {
    pub fn new(device: &Device, format: TextureFormat, upscaler: &Upscaler) -> Self {
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Native upscaler display conversion"),
            source: ShaderSource::Wgsl(DISPLAY_SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Native upscaler SDR preview"),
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
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let view = upscaler.output().create_view(&Default::default());
        let inputs = device.create_bind_group(&BindGroupDescriptor {
            label: Some("Native upscaler HDR output"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[BindGroupEntry {
                binding: 0,
                resource: BindingResource::TextureView(&view),
            }],
        });
        Self { pipeline, inputs }
    }

    pub fn draw(&self, device: &Device, queue: &Queue, surface: &TextureView) {
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("Display native upscaled frame"),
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
        queue.submit([encoder.finish()]);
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
