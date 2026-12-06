//! Pure-Rust + WGSL GPU Instanced Particle / VFX System (up to 4,096 emissive billboards).
//! Supports gravity, drag, curl-like sinusoidal turbulence, color/size over life, and
//! depth-tested additive billboard rendering directly inside the main PBR/HDR pass.

use crate::pso::PsoDeviceExt;
use bytemuck::{Pod, Zeroable};
use glam::Vec3;

pub const MAX_PARTICLES: usize = 4096;
pub const MAX_PARTICLE_STREAKS: usize = 8192;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct ParticleGpu {
    /// xyz = world position, w = billboard radius in world units.
    pub pos_size: [f32; 4],
    /// rgb = linear HDR emissive color, a = opacity [0, 1].
    pub color_alpha: [f32; 4],
}

/// Camera-aligned velocity-stretched world-space streak ribbon (rain streaks, supersonic tracers,
/// incandescent ricochet sparks). Rendered with zero overhead when empty.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct ParticleStreakGpu {
    /// xyz = world-space head position, w = ribbon half-width in world units.
    pub start_width: [f32; 4],
    /// xyz = world-space tail position, w = core sharpness exponent (typically 1.5..4.0).
    pub end_sharpness: [f32; 4],
    /// rgb = linear HDR emissive/scattered color, a = opacity [0, 1].
    pub color_alpha: [f32; 4],
}

#[derive(Clone, Copy, Debug)]
struct ParticleState {
    position: Vec3,
    velocity: Vec3,
    age: f32,
    lifetime: f32,
    size_start: f32,
    size_end: f32,
    color_start: [f32; 3],
    color_end: [f32; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct ParticleEmitter {
    pub origin: [f32; 3],
    pub spread: f32,
    pub velocity_min: [f32; 3],
    pub velocity_max: [f32; 3],
    pub gravity: [f32; 3],
    pub drag: f32,
    pub turbulence: f32,
    pub size_start: f32,
    pub size_end: f32,
    pub color_start: [f32; 3],
    pub color_end: [f32; 3],
    pub lifetime_min: f32,
    pub lifetime_max: f32,
    pub rate: f32,
}

impl ParticleEmitter {
    /// Warm glowing fire ember emitter (e.g. Sponza atrium braziers / torches).
    pub fn fire_embers(origin: [f32; 3]) -> Self {
        Self {
            origin,
            spread: 0.22,
            velocity_min: [-0.25, 0.85, -0.25],
            velocity_max: [0.25, 2.20, 0.25],
            gravity: [0.0, 0.35, 0.0],
            drag: 0.35,
            turbulence: 1.4,
            size_start: 0.018,
            size_end: 0.003,
            color_start: [12.0, 4.5, 0.6],
            color_end: [3.0, 0.35, 0.02],
            lifetime_min: 1.0,
            lifetime_max: 2.6,
            rate: 45.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ParticleSystem {
    emitters: Vec<(ParticleEmitter, f32)>,
    particles: Vec<ParticleState>,
    gpu_cache: Vec<ParticleGpu>,
    time: f32,
    rng: u32,
}

impl Default for ParticleSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl ParticleSystem {
    pub fn new() -> Self {
        Self {
            emitters: Vec::new(),
            particles: Vec::with_capacity(512),
            gpu_cache: Vec::with_capacity(512),
            time: 0.0,
            rng: 0x9E37_79B9,
        }
    }

    pub fn add_emitter(&mut self, emitter: ParticleEmitter) {
        self.emitters.push((emitter, 0.0));
    }

    pub fn clear(&mut self) {
        self.emitters.clear();
        self.particles.clear();
        self.gpu_cache.clear();
    }

    pub fn len(&self) -> usize {
        self.particles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.particles.is_empty()
    }

    pub fn gpu_particles(&self) -> &[ParticleGpu] {
        &self.gpu_cache
    }

    fn next_f32(&mut self) -> f32 {
        self.rng = self.rng.wrapping_mul(1664525).wrapping_add(1013904223);
        ((self.rng >> 8) as f32) / ((1u32 << 24) as f32)
    }

    /// Spawn a burst of `count` particles immediately from `emitter`.
    pub fn spawn_burst(&mut self, emitter: &ParticleEmitter, count: usize) {
        let flame_cores = count / 4;
        for i in 0..count {
            if self.particles.len() >= MAX_PARTICLES {
                break;
            }
            if i < flame_cores {
                // Tapered incandescent flame tongues & glowing coal bed nested tightly inside the brazier bowl.
                let rx = (self.next_f32() * 2.0 - 1.0) * 0.085;
                let ry = self.next_f32() * 0.14;
                let rz = (self.next_f32() * 2.0 - 1.0) * 0.085;
                let life = 0.42 + 0.48 * self.next_f32();
                let init_age = self.next_f32() * life * 0.60;
                let vy = 0.16 + 0.24 * self.next_f32();
                let position = Vec3::from_array(emitter.origin)
                    + Vec3::new(rx * (1.0 - init_age * 0.6), ry + vy * init_age * 0.45, rz * (1.0 - init_age * 0.6));
                self.particles.push(ParticleState {
                    position,
                    velocity: Vec3::new(-rx * 0.2, vy, -rz * 0.2),
                    age: init_age,
                    lifetime: life,
                    size_start: 0.068,
                    size_end: 0.016,
                    color_start: [13.5, 4.5, 0.65],
                    color_end: [4.5, 0.65, 0.03],
                });
                continue;
            }
            let rx = (self.next_f32() * 2.0 - 1.0) * emitter.spread;
            let ry = self.next_f32() * emitter.spread * 0.5;
            let rz = (self.next_f32() * 2.0 - 1.0) * emitter.spread;
            let vx = emitter.velocity_min[0]
                + (emitter.velocity_max[0] - emitter.velocity_min[0]) * self.next_f32();
            let vy = emitter.velocity_min[1]
                + (emitter.velocity_max[1] - emitter.velocity_min[1]) * self.next_f32();
            let vz = emitter.velocity_min[2]
                + (emitter.velocity_max[2] - emitter.velocity_min[2]) * self.next_f32();
            let life = (emitter.lifetime_min
                + (emitter.lifetime_max - emitter.lifetime_min).max(0.05) * self.next_f32())
            .max(0.05);
            let init_age = self.next_f32() * life * 0.85;
            let velocity = Vec3::new(vx, vy, vz);
            let gravity = Vec3::from_array(emitter.gravity);
            let swirl_phase = init_age * 3.1 + (rx + rz) * 5.0;
            let swirl_amp = 0.08 * emitter.turbulence * init_age;
            let swirl = Vec3::new(swirl_phase.sin() * swirl_amp, 0.0, swirl_phase.cos() * swirl_amp);
            let position = Vec3::from_array(emitter.origin)
                + Vec3::new(rx, ry, rz)
                + velocity * init_age
                + 0.5 * gravity * init_age * init_age
                + swirl;
            self.particles.push(ParticleState {
                position,
                velocity: velocity + gravity * init_age,
                age: init_age,
                lifetime: life,
                size_start: emitter.size_start,
                size_end: emitter.size_end,
                color_start: emitter.color_start,
                color_end: emitter.color_end,
            });
        }
        self.rebuild_gpu_cache();
    }

    /// Advance all emitters and active particles by `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        self.time += dt;
        let emitter_count = self.emitters.len();
        let mut to_spawn: Vec<(ParticleEmitter, usize)> = Vec::new();
        for idx in 0..emitter_count {
            let (em, acc) = &mut self.emitters[idx];
            *acc += em.rate * dt;
            let n = acc.floor() as usize;
            if n > 0 {
                *acc -= n as f32;
                to_spawn.push((*em, n));
            }
        }
        for (em, n) in to_spawn {
            self.spawn_burst(&em, n);
        }

        let (gravity, drag, turb) = self.emitters.first().map_or(
            (Vec3::new(0.0, 0.35, 0.0), 0.35, 1.4),
            |(e, _)| (Vec3::from_array(e.gravity), e.drag, e.turbulence),
        );
        let t = self.time;
        let damp = (1.0 - drag.clamp(0.0, 1.0) * dt).max(0.0);
        self.particles.retain_mut(|p| {
            p.age += dt;
            if p.age >= p.lifetime {
                return false;
            }
            let curl = Vec3::new(
                (p.position.y * 2.7 + t * 2.1).sin(),
                (p.position.x * 1.9 + p.position.z * 1.9 + t * 1.3).cos() * 0.35,
                (p.position.y * 2.3 - t * 1.8).cos(),
            ) * turb;
            p.velocity = (p.velocity + (gravity + curl) * dt) * damp;
            p.position += p.velocity * dt;
            true
        });
        self.rebuild_gpu_cache();
    }

    fn rebuild_gpu_cache(&mut self) {
        self.gpu_cache.clear();
        self.gpu_cache.reserve(self.particles.len());
        for p in &self.particles {
            let u = (p.age / p.lifetime).clamp(0.0, 1.0);
            let size = p.size_start + (p.size_end - p.size_start) * u;
            let alpha = ((u * 5.0).min(1.0) * (1.0 - u)).clamp(0.0, 1.0);
            let color = [
                p.color_start[0] + (p.color_end[0] - p.color_start[0]) * u,
                p.color_start[1] + (p.color_end[1] - p.color_start[1]) * u,
                p.color_start[2] + (p.color_end[2] - p.color_start[2]) * u,
            ];
            self.gpu_cache.push(ParticleGpu {
                pos_size: [p.position.x, p.position.y, p.position.z, size],
                color_alpha: [color[0], color[1], color[2], alpha],
            });
        }
    }
}

const PARTICLE_WGSL: &str = r#"
struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ibl_sky: vec4<f32>,
    ibl_ground: vec4<f32>,
    environment: vec4<f32>,
    previous_view_proj: mat4x4<f32>,
    viewport_jitter: vec4<f32>,
    rt_params: vec4<f32>,
    weather_params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color_alpha: vec4<f32>,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    @location(0) pos_size: vec4<f32>,
    @location(1) color_alpha: vec4<f32>,
) -> VsOut {
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let corner = corners[vid];
    let to_cam = normalize(frame.camera_pos.xyz - pos_size.xyz);
    let up_ref = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(to_cam.y) > 0.98);
    let right = normalize(cross(up_ref, to_cam));
    let up = cross(to_cam, right);
    let world = pos_size.xyz + (right * corner.x + up * corner.y) * pos_size.w;

    var out: VsOut;
    out.clip = frame.view_proj * vec4<f32>(world, 1.0);
    out.uv = corner;
    out.color_alpha = color_alpha;
    return out;
}

fn tone_map(hdr: vec3<f32>, mode_exposure: f32) -> vec3<f32> {
    let c = max(hdr, vec3<f32>(0.0)) * abs(mode_exposure);
    if mode_exposure < 0.0 {
        return clamp((c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return c / (c + vec3<f32>(1.0));
}

struct FsOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
};

struct TemporalFsOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) hdr: vec4<f32>,
    @location(3) motion: vec2<f32>,
};

fn radial_glow(uv: vec2<f32>, color_alpha: vec4<f32>) -> vec3<f32> {
    let r2 = dot(uv, uv);
    if r2 >= 1.0 {
        discard;
    }
    let falloff = pow(1.0 - r2, 2.2) * color_alpha.a;
    return color_alpha.rgb * falloff;
}

@fragment
fn fs_main(in: VsOut) -> FsOut {
    let glow = radial_glow(in.uv, in.color_alpha);
    let mapped = tone_map(glow, frame.ibl_ground.w);
    return FsOut(vec4<f32>(mapped, 1.0), vec4<f32>(0.0));
}

@fragment
fn fs_temporal(in: VsOut) -> TemporalFsOut {
    let glow = radial_glow(in.uv, in.color_alpha);
    let mapped = tone_map(glow, frame.ibl_ground.w);
    return TemporalFsOut(vec4<f32>(mapped, 1.0), vec4<f32>(0.0), vec4<f32>(glow, 0.0), vec2<f32>(0.0));
}
"#;

const STREAK_WGSL: &str = r#"
struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ibl_sky: vec4<f32>,
    ibl_ground: vec4<f32>,
    environment: vec4<f32>,
    previous_view_proj: mat4x4<f32>,
    viewport_jitter: vec4<f32>,
    rt_params: vec4<f32>,
    weather_params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color_alpha: vec4<f32>,
    @location(2) sharpness: f32,
};

@vertex
fn vs_streak(
    @builtin(vertex_index) vid: u32,
    @location(0) start_width: vec4<f32>,
    @location(1) end_sharpness: vec4<f32>,
    @location(2) color_alpha: vec4<f32>,
) -> VsOut {
    // u in [-1, 1] across ribbon width; v in [0, 1] from head (0) to tail (1).
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, 0.0),
        vec2<f32>( 1.0, 0.0),
        vec2<f32>( 1.0, 1.0),
        vec2<f32>(-1.0, 0.0),
        vec2<f32>( 1.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    let c = corners[vid];
    let p0 = start_width.xyz;
    let p1 = end_sharpness.xyz;
    let mid = (p0 + p1) * 0.5;
    let seg = p1 - p0;
    let seg_len = length(seg);
    let axis = select(vec3<f32>(0.0, 1.0, 0.0), seg / seg_len, seg_len > 1.0e-4);
    let to_cam = normalize(frame.camera_pos.xyz - mid);
    var side = cross(to_cam, axis);
    let side_len = length(side);
    side = select(vec3<f32>(1.0, 0.0, 0.0), side / side_len, side_len > 1.0e-4);

    let base_pos = mix(p0, p1, c.y);
    // Subtle taper toward the tail for realistic rain streaks and ballistic tracers.
    let width_taper = mix(1.0, 0.35, c.y);
    let world = base_pos + side * (c.x * start_width.w * width_taper);

    var out: VsOut;
    out.clip = frame.view_proj * vec4<f32>(world, 1.0);
    out.uv = c;
    out.color_alpha = color_alpha;
    out.sharpness = max(end_sharpness.w, 1.0);
    return out;
}

fn tone_map(hdr: vec3<f32>, mode_exposure: f32) -> vec3<f32> {
    let c = max(hdr, vec3<f32>(0.0)) * abs(mode_exposure);
    if mode_exposure < 0.0 {
        return clamp((c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return c / (c + vec3<f32>(1.0));
}

struct FsOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
};

struct TemporalFsOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) hdr: vec4<f32>,
    @location(3) motion: vec2<f32>,
};

fn streak_glow(uv: vec2<f32>, color_alpha: vec4<f32>, sharpness: f32) -> vec3<f32> {
    let across = 1.0 - abs(uv.x);
    if across <= 0.0 {
        discard;
    }
    let core = pow(clamp(across, 0.0, 1.0), sharpness);
    let along = smoothstep(0.0, 0.08, uv.y) * smoothstep(1.0, 0.15, uv.y);
    let falloff = core * along * color_alpha.a;
    return color_alpha.rgb * falloff;
}

@fragment
fn fs_streak_main(in: VsOut) -> FsOut {
    let glow = streak_glow(in.uv, in.color_alpha, in.sharpness);
    let mapped = tone_map(glow, frame.ibl_ground.w);
    return FsOut(vec4<f32>(mapped, 1.0), vec4<f32>(0.0));
}

@fragment
fn fs_streak_temporal(in: VsOut) -> TemporalFsOut {
    let glow = streak_glow(in.uv, in.color_alpha, in.sharpness);
    let mapped = tone_map(glow, frame.ibl_ground.w);
    return TemporalFsOut(vec4<f32>(mapped, 1.0), vec4<f32>(0.0), vec4<f32>(glow, 0.0), vec2<f32>(0.0));
}
"#;

pub(crate) struct ParticleGpuPipeline {
    pipeline: wgpu::RenderPipeline,
    buffer: wgpu::Buffer,
    count: u32,
    streak_pipeline: wgpu::RenderPipeline,
    streak_buffer: wgpu::Buffer,
    streak_count: u32,
}

impl ParticleGpuPipeline {
    pub fn new(
        device: &wgpu::Device,
        frame_layout: &wgpu::BindGroupLayout,
        color_format: wgpu::TextureFormat,
        hdr_format: wgpu::TextureFormat,
        motion_format: wgpu::TextureFormat,
        temporal: bool,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-particles-wgsl"),
            source: wgpu::ShaderSource::Wgsl(PARTICLE_WGSL.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-particles-pl"),
            bind_group_layouts: &[Some(frame_layout)],
            immediate_size: 0,
        });
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        };
        let mut targets = vec![
            Some(wgpu::ColorTargetState {
                format: color_format,
                blend: Some(additive),
                write_mask: wgpu::ColorWrites::ALL,
            }),
            Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: wgpu::ColorWrites::empty(),
            }),
        ];
        if temporal {
            targets.push(Some(wgpu::ColorTargetState {
                format: hdr_format,
                blend: Some(additive),
                write_mask: wgpu::ColorWrites::COLOR,
            }));
            targets.push(Some(wgpu::ColorTargetState {
                format: motion_format,
                blend: None,
                write_mask: wgpu::ColorWrites::empty(),
            }));
        }
        let attrs = [
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x4,
            },
            wgpu::VertexAttribute {
                offset: 16,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x4,
            },
        ];
        let pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-particles-pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<ParticleGpu>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attrs,
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if temporal { "fs_temporal" } else { "fs_main" }),
                targets: &targets,
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-particles-instances"),
            size: (MAX_PARTICLES * size_of::<ParticleGpu>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let streak_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-particle-streaks-wgsl"),
            source: wgpu::ShaderSource::Wgsl(STREAK_WGSL.into()),
        });
        let streak_attrs = [
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x4,
            },
            wgpu::VertexAttribute {
                offset: 16,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x4,
            },
            wgpu::VertexAttribute {
                offset: 32,
                shader_location: 2,
                format: wgpu::VertexFormat::Float32x4,
            },
        ];
        let streak_pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-particle-streaks-pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &streak_shader,
                entry_point: Some("vs_streak"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<ParticleStreakGpu>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &streak_attrs,
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &streak_shader,
                entry_point: Some(if temporal {
                    "fs_streak_temporal"
                } else {
                    "fs_streak_main"
                }),
                targets: &targets,
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let streak_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-particle-streaks-instances"),
            size: (MAX_PARTICLE_STREAKS * size_of::<ParticleStreakGpu>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            buffer,
            count: 0,
            streak_pipeline,
            streak_buffer,
            streak_count: 0,
        }
    }

    pub fn upload(&mut self, queue: &wgpu::Queue, particles: &[ParticleGpu]) {
        let n = particles.len().min(MAX_PARTICLES);
        if n > 0 {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&particles[..n]));
        }
        self.count = n as u32;
    }

    pub fn upload_streaks(&mut self, queue: &wgpu::Queue, streaks: &[ParticleStreakGpu]) {
        let n = streaks.len().min(MAX_PARTICLE_STREAKS);
        if n > 0 {
            queue.write_buffer(&self.streak_buffer, 0, bytemuck::cast_slice(&streaks[..n]));
        }
        self.streak_count = n as u32;
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0 && self.streak_count == 0
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, frame_bg: &'a wgpu::BindGroup) {
        if self.count > 0 {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, frame_bg, &[]);
            pass.set_vertex_buffer(0, self.buffer.slice(..));
            pass.draw(0..6, 0..self.count);
        }
        if self.streak_count > 0 {
            pass.set_pipeline(&self.streak_pipeline);
            pass.set_bind_group(0, frame_bg, &[]);
            pass.set_vertex_buffer(0, self.streak_buffer.slice(..));
            pass.draw(0..6, 0..self.streak_count);
        }
    }
}
