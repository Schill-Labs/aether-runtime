use crate::pso::PsoDeviceExt;
use crate::{RenderError, TemporalFrame};
use bytemuck::{Pod, Zeroable};

const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH_HISTORY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FrameGenUniforms {
    depth_range: [f32; 2],
    phase_t: f32,
    history_valid: u32,
}

/// Cross-platform pure-wgpu motion-compensated Multi-Frame Generator (2x / 3x / 4x).
/// Runs on Vulkan, DirectX 12, and Apple Metal without vendor SDK dependencies.
pub struct AetherFrameGen {
    width: u32,
    height: u32,
    interp_pipeline: wgpu::RenderPipeline,
    depth_copy_pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    sampler: wgpu::Sampler,
    prev_color: wgpu::Texture,
    prev_color_view: wgpu::TextureView,
    _prev_depth: wgpu::Texture,
    prev_depth_view: wgpu::TextureView,
    output: wgpu::Texture,
    output_view: wgpu::TextureView,
    has_history: bool,
}

const DEPTH_CONVERT_WGSL: &str = r#"
@group(0) @binding(0) var src_depth: texture_depth_2d;
struct DepthUniform { depth_range: vec2f, _pad: vec2f };
@group(0) @binding(1) var<uniform> cfg: DepthUniform;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let points = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    return vec4f(points[index], 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) screen: vec4f) -> @location(0) f32 {
    let d = textureLoad(src_depth, vec2i(screen.xy), 0);
    if d >= 0.9999 {
        return 1.0e5;
    }
    let n = cfg.depth_range.x;
    let f = cfg.depth_range.y;
    return n * f / max(f - d * (f - n), 1.0e-5);
}
"#;

impl AetherFrameGen {
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Result<Self, RenderError> {
        if width == 0 || height == 0 {
            return Err(RenderError::Temporal(
                "AetherFrameGen extent must be nonzero".into(),
            ));
        }
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let interp_shader = device.create_shader_module(wgpu::include_wgsl!("aether_fg.wgsl"));
        let interp_pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-fg-interpolate"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &interp_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &interp_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(HDR_FORMAT.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let depth_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-fg-depth-convert"),
            source: wgpu::ShaderSource::Wgsl(DEPTH_CONVERT_WGSL.into()),
        });
        let depth_copy_pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-fg-depth-copy"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &depth_shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &depth_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(DEPTH_HISTORY_FORMAT.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-fg-uniforms"),
            size: size_of::<FrameGenUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-fg-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let make_tex = |label, format, extra_usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | extra_usage,
                view_formats: &[],
            })
        };
        let prev_color = make_tex("aether-fg-prev-color", HDR_FORMAT, wgpu::TextureUsages::COPY_DST);
        let prev_depth = make_tex("aether-fg-prev-depth", DEPTH_HISTORY_FORMAT, wgpu::TextureUsages::empty());
        let output = make_tex("aether-fg-output", HDR_FORMAT, wgpu::TextureUsages::COPY_SRC);

        Ok(Self {
            width,
            height,
            interp_pipeline,
            depth_copy_pipeline,
            uniform,
            sampler,
            prev_color_view: prev_color.create_view(&Default::default()),
            prev_depth_view: prev_depth.create_view(&Default::default()),
            output_view: output.create_view(&Default::default()),
            prev_color,
            _prev_depth: prev_depth,
            output,
            has_history: false,
        })
    }

    pub fn output(&self) -> &wgpu::Texture {
        &self.output
    }

    pub fn reset(&mut self) {
        self.has_history = false;
    }

    pub fn has_history(&self) -> bool {
        self.has_history
    }

    /// Generate an intermediate RGBA16F frame at normalized phase `t` in `(0.0, 1.0)`
    /// (e.g. `0.5` for 2x, `0.333/0.667` for 3x, `0.25/0.5/0.75` for 4x), optionally using GPU timestamps.
    pub fn generate(
        &self,
        frame: &TemporalFrame<'_>,
        phase_t: f32,
    ) -> Result<(), RenderError> {
        self.generate_timed(frame, phase_t, None, 0)
    }

    /// Generate an intermediate frame and return GPU execution time in milliseconds if timestamp queries are available.
    pub fn generate_measured(
        &self,
        frame: &TemporalFrame<'_>,
        phase_t: f32,
    ) -> Result<Option<f64>, RenderError> {
        if frame.device.features().contains(crate::gpu_timing::FEATURES) {
            let set = frame.device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("aether-fg-ts"),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            });
            self.generate_timed(frame, phase_t, Some(&set), 0)?;
            let buf = |usage| {
                frame.device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: 16,
                    usage,
                    mapped_at_creation: false,
                })
            };
            let resolved = buf(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
            let readback = buf(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
            let mut enc = frame.device.create_command_encoder(&Default::default());
            enc.resolve_query_set(&set, 0..2, &resolved, 0);
            enc.copy_buffer_to_buffer(&resolved, 0, &readback, 0, 16);
            frame.queue.submit([enc.finish()]);
            let slice = readback.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            frame
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .map_err(|e| RenderError::MapAsync(e.to_string()))?;
            rx.recv()
                .map_err(|e| RenderError::MapAsync(e.to_string()))?
                .map_err(|e| RenderError::MapAsync(e.to_string()))?;
            let mapped = slice
                .get_mapped_range()
                .map_err(|e| RenderError::MapAsync(e.to_string()))?;
            let ticks: &[u64] = bytemuck::cast_slice(&mapped);
            let ms = f64::from(frame.queue.get_timestamp_period()) / 1_000_000.0;
            let dt = ticks[1].saturating_sub(ticks[0]) as f64 * ms;
            drop(mapped);
            readback.unmap();
            Ok(Some(dt))
        } else {
            self.generate_timed(frame, phase_t, None, 0)?;
            Ok(None)
        }
    }

    fn generate_timed(
        &self,
        frame: &TemporalFrame<'_>,
        phase_t: f32,
        queries: Option<&wgpu::QuerySet>,
        base: u32,
    ) -> Result<(), RenderError> {
        if frame.width != self.width || frame.height != self.height {
            return Err(RenderError::Temporal(
                "AetherFrameGen extent does not match frame".into(),
            ));
        }
        let uniform = FrameGenUniforms {
            depth_range: [frame.camera.znear, frame.camera.zfar],
            phase_t: phase_t.clamp(0.0, 1.0),
            history_valid: u32::from(self.has_history && !frame.reset),
        };
        frame
            .queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let color_view = frame.color.create_view(&Default::default());
        let depth_view = frame.depth.create_view(&Default::default());
        let motion_view = frame.motion_vectors.create_view(&Default::default());
        let layout = self.interp_pipeline.get_bind_group_layout(0);
        let group = frame.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-fg-bg"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&self.prev_color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.prev_depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&motion_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: self.uniform.as_entire_binding(),
                },
            ],
        });

        let mut encoder = frame
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-fg-generate"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-fg-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.output_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                timestamp_writes: queries.map(|q| wgpu::RenderPassTimestampWrites {
                    query_set: q,
                    beginning_of_pass_write_index: Some(base),
                    end_of_pass_write_index: Some(base + 1),
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.interp_pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        frame.queue.submit([encoder.finish()]);
        Ok(())
    }

    /// Record the current rendered frame as the previous frame for the next interpolation step.
    pub fn record_history(&mut self, frame: &TemporalFrame<'_>) -> Result<(), RenderError> {
        if frame.width != self.width || frame.height != self.height {
            return Err(RenderError::Temporal(
                "AetherFrameGen extent does not match frame".into(),
            ));
        }
        let uniform = FrameGenUniforms {
            depth_range: [frame.camera.znear, frame.camera.zfar],
            phase_t: 0.0,
            history_valid: 1,
        };
        frame
            .queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let depth_view = frame.depth.create_view(&Default::default());
        let group = frame.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-fg-depth-bg"),
            layout: &self.depth_copy_pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.uniform.as_entire_binding(),
                },
            ],
        });

        let mut encoder = frame
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-fg-history"),
            });
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: frame.color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &self.prev_color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-fg-depth-copy"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.prev_depth_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.depth_copy_pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        frame.queue.submit([encoder.finish()]);
        self.has_history = true;
        Ok(())
    }

    /// Read back tightly packed little-endian RGBA16F bytes from `texture` (`frame.color` or `self.output()`).
    pub fn capture_rgba16(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
    ) -> Result<Vec<u8>, RenderError> {
        let row_bytes = self.width * 8;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = row_bytes.div_ceil(align) * align;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-fg-readback"),
            size: u64::from(padded) * u64::from(self.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;
        rx.recv()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;
        let mut out = Vec::with_capacity((row_bytes * self.height) as usize);
        for y in 0..self.height as usize {
            let start = y * padded as usize;
            out.extend_from_slice(&mapped[start..start + row_bytes as usize]);
        }
        drop(mapped);
        buffer.unmap();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_zero_extent() {
        let r = pollster::block_on(crate::Renderer::open(64, 64, false));
        if let Some((device, _)) = r.device_queue() {
            assert!(AetherFrameGen::new(device, 0, 64).is_err());
            assert!(AetherFrameGen::new(device, 64, 0).is_err());
            let fg = AetherFrameGen::new(device, 64, 64).unwrap();
            assert!(!fg.has_history());
        }
    }
}
