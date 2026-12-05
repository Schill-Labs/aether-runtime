use crate::pso::PsoDeviceExt;
use crate::temporal::HDR_FORMAT;
use bytemuck::{Pod, Zeroable};

pub(crate) const SCENE_COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH_HISTORY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const MOMENTS_HISTORY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ResolveUniforms {
    depth_range: [f32; 2],
    jitter_delta: [f32; 2],
    render_extent: [f32; 2],
    output_extent: [f32; 2],
    history_valid: u32,
    tone_map_exposure: f32,
    denoise_strength: f32,
    vignette_intensity: f32,
}

pub(crate) struct TaaGpu {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    history: [History; 2],
    groups: [wgpu::BindGroup; 2],
    read: usize,
    frame: usize,
    previous_jitter: [f32; 2],
}

struct History {
    color_tex: wgpu::Texture,
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    moments: wgpu::TextureView,
}

pub(crate) struct TaaResolveParams<'a> {
    pub scene_color: &'a wgpu::TextureView,
    pub depth_range: [f32; 2],
    pub render_extent: [f32; 2],
    pub output_extent: [f32; 2],
    pub jitter: [f32; 2],
    pub tone_map_exposure: f32,
    pub denoise_strength: f32,
    pub vignette_intensity: f32,
}

impl TaaGpu {
    pub fn new(
        device: &wgpu::Device, size: wgpu::Extent3d,
        current: &wgpu::TextureView, depth: &wgpu::TextureView, motion: &wgpu::TextureView,
        aux: &wgpu::TextureView,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("taa.wgsl"));
        let pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-taa-resolve"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader, entry_point: Some("vs_main"), buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader, entry_point: Some("fs_main"),
                targets: &[
                    Some(HDR_FORMAT.into()),
                    Some(DEPTH_HISTORY_FORMAT.into()),
                    Some(SCENE_COLOR_FORMAT.into()),
                    Some(MOMENTS_HISTORY_FORMAT.into()),
                ],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-taa-uniforms"),
            size: size_of::<ResolveUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let history: [_; 2] = std::array::from_fn(|_| {
            let color_tex = history_texture(device, size, HDR_FORMAT);
            let color = color_tex.create_view(&Default::default());
            let depth = history_texture(device, size, DEPTH_HISTORY_FORMAT)
                .create_view(&Default::default());
            let moments = history_texture(device, size, MOMENTS_HISTORY_FORMAT)
                .create_view(&Default::default());
            History {
                color_tex,
                color,
                depth,
                moments,
            }
        });
        let layout = pipeline.get_bind_group_layout(0);
        let groups = std::array::from_fn(|slot| {
            let view = |binding, texture| wgpu::BindGroupEntry {
                binding, resource: wgpu::BindingResource::TextureView(texture),
            };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-taa-inputs"), layout: &layout,
                entries: &[
                    view(0, current), view(1, depth), view(2, motion), view(3, &history[slot].color),
                    view(4, &history[slot].depth),
                    wgpu::BindGroupEntry { binding: 5, resource: uniform.as_entire_binding() },
                    view(6, aux),
                    view(7, &history[slot].moments),
                ],
            })
        });
        Self { pipeline, uniform, history, groups, read: 0, frame: 0, previous_jitter: [0.0; 2] }
    }

    pub fn rebind_inputs(
        &mut self,
        device: &wgpu::Device,
        current: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        motion: &wgpu::TextureView,
        aux: &wgpu::TextureView,
    ) {
        let layout = self.pipeline.get_bind_group_layout(0);
        self.groups = std::array::from_fn(|slot| {
            let view = |binding, texture| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(texture),
            };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-taa-inputs"),
                layout: &layout,
                entries: &[
                    view(0, current),
                    view(1, depth),
                    view(2, motion),
                    view(3, &self.history[slot].color),
                    view(4, &self.history[slot].depth),
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: self.uniform.as_entire_binding(),
                    },
                    view(6, aux),
                    view(7, &self.history[slot].moments),
                ],
            })
        });
        self.reset();
    }

    pub fn reset(&mut self) {
        self.frame = 0;
        self.previous_jitter = [0.0; 2];
    }

    pub fn frame_index(&self) -> usize {
        self.frame
    }

    pub fn read_slot(&self) -> usize {
        self.read
    }

    pub fn history_valid(&self) -> bool {
        self.frame > 0
    }

    pub fn history_color_views(&self) -> [&wgpu::TextureView; 2] {
        [&self.history[0].color, &self.history[1].color]
    }

    pub fn history_depth_views(&self) -> [&wgpu::TextureView; 2] {
        [&self.history[0].depth, &self.history[1].depth]
    }

    pub fn history_color_texture(&self) -> &wgpu::Texture {
        &self.history[self.read].color_tex
    }

    pub fn jitter_for_scale(&self, render_scale: f32) -> [f32; 2] {
        if self.frame == 0 {
            [0.0; 2]
        } else {
            let period = if render_scale < 0.99 { 16 } else { 8 };
            let i = (self.frame - 1) % period + 1;
            [halton(i, 2) - 0.5, halton(i, 3) - 0.5]
        }
    }

    pub fn resolve(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        params: TaaResolveParams<'_>,
    ) {
        let uniform = ResolveUniforms {
            depth_range: params.depth_range,
            jitter_delta: [
                self.previous_jitter[0] - params.jitter[0],
                self.previous_jitter[1] - params.jitter[1],
            ],
            render_extent: params.render_extent,
            output_extent: params.output_extent,
            history_valid: u32::from(self.frame != 0),
            tone_map_exposure: params.tone_map_exposure,
            denoise_strength: params.denoise_strength.clamp(0.0, 1.0),
            vignette_intensity: params.vignette_intensity.max(0.0),
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let write = 1 - self.read;
        let target = |view| Some(wgpu::RenderPassColorAttachment {
            view, depth_slice: None, resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-taa-resolve"),
                color_attachments: &[
                    target(&self.history[write].color),
                    target(&self.history[write].depth),
                    target(params.scene_color),
                    target(&self.history[write].moments),
                ],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.groups[self.read], &[]);
            pass.draw(0..3, 0..1);
        }
        self.read = write;
        self.frame = self.frame.wrapping_add(1).max(1);
        self.previous_jitter = params.jitter;
    }
}

fn history_texture(device: &wgpu::Device, size: wgpu::Extent3d, format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aether-taa-history"),
        size,
        format,
        sample_count: 1,
        mip_level_count: 1,
        dimension: wgpu::TextureDimension::D2,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn halton(mut sample: usize, base: usize) -> f32 {
    let mut fraction = 1.0;
    let mut value = 0.0;
    while sample != 0 {
        fraction /= base as f32;
        value += fraction * (sample % base) as f32;
        sample /= base;
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jitter_is_deterministic_and_subpixel() {
        assert_eq!(halton(1, 2), 0.5);
        assert_eq!(halton(2, 2), 0.25);
        for base in [2, 3] {
            let samples: Vec<_> = (1..=8).map(|index| halton(index, base) - 0.5).collect();
            assert!(samples.iter().all(|sample| (-0.5..0.5).contains(sample)));
            assert_eq!(samples.iter().map(|sample| sample.to_bits()).collect::<std::collections::HashSet<_>>().len(), 8);
        }
    }
}
