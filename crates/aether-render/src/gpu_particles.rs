//! GPU-Simulated Niagara-Class Compute Particle Engine (up to 262,144 particles)
//! + 2D Wave-Equation Water Wake & Buoyancy Simulator.
//!
//! Zero GPU cost when disabled (`configure_gpu_particles(None)`).

use crate::pso::PsoDeviceExt;
use crate::temporal::HDR_FORMAT;
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

pub const MAX_GPU_PARTICLES: u32 = 262_144;

const GPU_PARTICLES_WGSL: &str = include_str!("gpu_particles.wgsl");

/// Configuration for the GPU compute particle emitter.
#[derive(Clone, Copy, Debug)]
pub struct GpuParticleConfig {
    pub count: u32,
    pub emitter_origin: [f32; 3],
    pub gravity: f32,
    pub wind: [f32; 3],
    pub curl_strength: f32,
    pub floor_y: f32,
    pub color_start: [f32; 4],
    pub color_end: [f32; 4],
    pub size: f32,
}

impl Default for GpuParticleConfig {
    fn default() -> Self {
        Self {
            count: 65_536,
            emitter_origin: [0.0, 0.5, 0.0],
            gravity: -4.8,
            wind: [0.6, 0.0, 0.2],
            curl_strength: 2.2,
            floor_y: 0.0,
            color_start: [4.0, 1.8, 0.4, 0.9],
            color_end: [0.8, 0.15, 0.04, 0.0],
            size: 0.045,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ParticleUniformsGpu {
    view_proj: [[f32; 4]; 4],
    camera_right: [f32; 4],
    camera_up: [f32; 4],
    emitter_gravity: [f32; 4],
    wind_curl: [f32; 4],
    floor_size_count: [f32; 4],
    color_start: [f32; 4],
    color_end: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ParticleStateGpu {
    pos_age: [f32; 4],
    vel_life: [f32; 4],
}

/// GPU compute particle simulator & instanced additive billboard renderer.
pub struct GpuParticleEngine {
    compute_pipe: wgpu::ComputePipeline,
    render_hdr_pipe: wgpu::RenderPipeline,
    render_srgb_pipe: wgpu::RenderPipeline,
    compute_bg: wgpu::BindGroup,
    render_bg: wgpu::BindGroup,
    uniform_buf: wgpu::Buffer,
    _particles_buf: wgpu::Buffer,
    config: GpuParticleConfig,
    time_s: f32,
    frame_seed: u32,
}

impl GpuParticleEngine {
    pub fn new(device: &wgpu::Device, cfg: GpuParticleConfig) -> Self {
        let count = cfg.count.clamp(1, MAX_GPU_PARTICLES);
        let mut init_cfg = cfg;
        init_cfg.count = count;

        // Seed initial particle states with staggered lifetimes so frame 1 is immediately populated.
        let mut initial = Vec::with_capacity(count as usize);
        let mut rng = 0x517C_C1B7u32;
        let mut next_f32 = || -> f32 {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (rng >> 8) as f32 * (1.0 / 16_777_215.0)
        };
        for _ in 0..count {
            let rx = (next_f32() * 2.0 - 1.0) * 0.6;
            let ry = next_f32() * 1.4;
            let rz = (next_f32() * 2.0 - 1.0) * 0.6;
            let life = 1.2 + next_f32() * 2.4;
            let age = next_f32() * life * 0.85;
            initial.push(ParticleStateGpu {
                pos_age: [
                    init_cfg.emitter_origin[0] + rx,
                    (init_cfg.emitter_origin[1] + ry).max(init_cfg.floor_y),
                    init_cfg.emitter_origin[2] + rz,
                    age,
                ],
                vel_life: [
                    (next_f32() * 2.0 - 1.0) * 1.5,
                    1.0 + next_f32() * 2.5,
                    (next_f32() * 2.0 - 1.0) * 1.5,
                    life,
                ],
            });
        }

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-gpuparticles-u"),
            size: std::mem::size_of::<ParticleUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let particles_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-gpuparticles-ssbo"),
            contents: cast_slice(&initial),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-gpuparticles-wgsl"),
            source: wgpu::ShaderSource::Wgsl(GPU_PARTICLES_WGSL.into()),
        });

        let compute_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-gpuparticles-cbgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let compute_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-gpuparticles-cbg"),
            layout: &compute_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: particles_buf.as_entire_binding(),
                },
            ],
        });
        let compute_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-gpuparticles-cpl"),
            bind_group_layouts: &[Some(&compute_bgl)],
            immediate_size: 0,
        });
        let compute_pipe = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-gpuparticles-cpipe"),
            layout: Some(&compute_pl),
            module: &shader,
            entry_point: Some("cs_step_particles"),
            compilation_options: Default::default(),
            cache: None,
        });

        let render_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-gpuparticles-rbgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let render_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-gpuparticles-rbg"),
            layout: &render_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: particles_buf.as_entire_binding(),
                },
            ],
        });
        let render_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-gpuparticles-rpl"),
            bind_group_layouts: &[Some(&render_bgl)],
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
        let make_render_pipe = |label: &str, format: wgpu::TextureFormat| {
            device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&render_pl),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_particle"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_particle"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(additive),
                        write_mask: wgpu::ColorWrites::COLOR,
                    })],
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
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let render_hdr_pipe = make_render_pipe("aether-gpuparticles-hdr", HDR_FORMAT);
        let render_srgb_pipe = make_render_pipe(
            "aether-gpuparticles-srgb",
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );

        Self {
            compute_pipe,
            render_hdr_pipe,
            render_srgb_pipe,
            compute_bg,
            render_bg,
            uniform_buf,
            _particles_buf: particles_buf,
            config: init_cfg,
            time_s: 0.0,
            frame_seed: 1,
        }
    }

    pub fn config(&self) -> GpuParticleConfig {
        self.config
    }

    pub fn set_config(&mut self, cfg: GpuParticleConfig) {
        let mut c = cfg;
        c.count = c.count.clamp(1, self.config.count.max(1));
        self.config = c;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step_and_render(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view_proj: Mat4,
        camera_eye: Vec3,
        camera_target: Vec3,
        camera_up: Vec3,
        dt: f32,
        depth_view: &wgpu::TextureView,
        hdr_target: Option<&wgpu::TextureView>,
        srgb_target: Option<&wgpu::TextureView>,
    ) {
        let fwd = (camera_target - camera_eye).normalize_or_zero();
        let right = fwd.cross(camera_up).normalize_or_zero();
        let up = right.cross(fwd).normalize_or_zero();
        let dt_clamped = dt.clamp(0.001, 0.05);
        self.time_s += dt_clamped;
        self.frame_seed = self.frame_seed.wrapping_add(1);

        let u = ParticleUniformsGpu {
            view_proj: view_proj.to_cols_array_2d(),
            camera_right: [right.x, right.y, right.z, dt_clamped],
            camera_up: [up.x, up.y, up.z, self.time_s],
            emitter_gravity: [
                self.config.emitter_origin[0],
                self.config.emitter_origin[1],
                self.config.emitter_origin[2],
                self.config.gravity,
            ],
            wind_curl: [
                self.config.wind[0],
                self.config.wind[1],
                self.config.wind[2],
                self.config.curl_strength,
            ],
            floor_size_count: [
                self.config.floor_y,
                self.config.size,
                self.config.count as f32,
                self.frame_seed as f32,
            ],
            color_start: self.config.color_start,
            color_end: self.config.color_end,
        };
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(&u));

        // Pass 1: GPU compute simulation
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-gpuparticles-step"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.compute_pipe);
            cpass.set_bind_group(0, &self.compute_bg, &[]);
            cpass.dispatch_workgroups(self.config.count.div_ceil(256), 1, 1);
        }

        // Pass 2: Instanced billboard rendering into HDR and/or sRGB
        if let Some(hdr) = hdr_target {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-gpuparticles-hdr"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: hdr,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            rpass.set_pipeline(&self.render_hdr_pipe);
            rpass.set_bind_group(0, &self.render_bg, &[]);
            rpass.draw(0..6, 0..self.config.count);
        }
        if let Some(srgb) = srgb_target {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-gpuparticles-srgb"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: srgb,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            rpass.set_pipeline(&self.render_srgb_pipe);
            rpass.set_bind_group(0, &self.render_bg, &[]);
            rpass.draw(0..6, 0..self.config.count);
        }
    }
}

/// 2D shallow-water wave-equation heightfield simulator with buoyancy queries.
#[derive(Clone, Debug)]
pub struct WaterWakeSim {
    pub width: u32,
    pub depth: u32,
    pub world_size: f32,
    pub water_level: f32,
    pub damping: f32,
    pub wave_speed: f32,
    curr: Vec<f32>,
    prev: Vec<f32>,
}

impl WaterWakeSim {
    pub fn new(width: u32, depth: u32, world_size: f32) -> Self {
        let w = width.max(4);
        let d = depth.max(4);
        let n = (w as usize) * (d as usize);
        Self {
            width: w,
            depth: d,
            world_size: world_size.max(1.0),
            water_level: 0.0,
            damping: 0.992,
            wave_speed: 4.5,
            curr: vec![0.0; n],
            prev: vec![0.0; n],
        }
    }

    pub fn heights(&self) -> &[f32] {
        &self.curr
    }

    /// Inject a circular splash/wake impulse at world `(world_x, world_z)`.
    pub fn add_splash(&mut self, world_x: f32, world_z: f32, radius: f32, strength: f32) {
        let half = self.world_size * 0.5;
        let r = radius.max(0.05);
        let r2 = r * r;
        for iz in 1..(self.depth - 1) {
            let wz = (iz as f32 / (self.depth - 1) as f32) * self.world_size - half;
            let dz = wz - world_z;
            if dz * dz > r2 {
                continue;
            }
            for ix in 1..(self.width - 1) {
                let wx = (ix as f32 / (self.width - 1) as f32) * self.world_size - half;
                let dx = wx - world_x;
                let d2 = dx * dx + dz * dz;
                if d2 < r2 {
                    let t = 1.0 - (d2.sqrt() / r);
                    let w = t * t * (3.0 - 2.0 * t);
                    self.curr[(iz * self.width + ix) as usize] += strength * w;
                }
            }
        }
    }

    /// Advance the 2D wave equation by `dt` seconds (CFL-stable finite difference).
    pub fn step(&mut self, dt: f32) {
        let dx = self.world_size / (self.width.max(self.depth) - 1) as f32;
        let c = self.wave_speed;
        let r2 = ((c * dt) / dx).powi(2).min(0.45);
        let mut next = vec![0.0f32; self.curr.len()];
        let w = self.width as usize;
        let d = self.depth as usize;
        for iz in 1..(d - 1) {
            for ix in 1..(w - 1) {
                let i = iz * w + ix;
                let lap = self.curr[i - 1]
                    + self.curr[i + 1]
                    + self.curr[i - w]
                    + self.curr[i + w]
                    - 4.0 * self.curr[i];
                next[i] = (2.0 * self.curr[i] - self.prev[i] + r2 * lap) * self.damping;
            }
        }
        self.prev = std::mem::replace(&mut self.curr, next);
    }

    /// Bilinearly sampled water surface height at world `(world_x, world_z)`.
    pub fn height_at(&self, world_x: f32, world_z: f32) -> f32 {
        let half = self.world_size * 0.5;
        let u = ((world_x + half) / self.world_size).clamp(0.0, 1.0) * (self.width - 1) as f32;
        let v = ((world_z + half) / self.world_size).clamp(0.0, 1.0) * (self.depth - 1) as f32;
        let x0 = (u.floor() as u32).min(self.width - 1);
        let z0 = (v.floor() as u32).min(self.depth - 1);
        let x1 = (x0 + 1).min(self.width - 1);
        let z1 = (z0 + 1).min(self.depth - 1);
        let tx = u - x0 as f32;
        let tz = v - z0 as f32;
        let h00 = self.curr[(z0 * self.width + x0) as usize];
        let h10 = self.curr[(z0 * self.width + x1) as usize];
        let h01 = self.curr[(z1 * self.width + x0) as usize];
        let h11 = self.curr[(z1 * self.width + x1) as usize];
        let hx0 = h00 + (h10 - h00) * tx;
        let hx1 = h01 + (h11 - h01) * tx;
        self.water_level + hx0 + (hx1 - hx0) * tz
    }

    /// Compute Archimedes buoyancy force vector `[fx, fy, fz]` for a spherical body of radius `body_radius`.
    pub fn buoyancy_force(
        &self,
        world_pos: [f32; 3],
        body_radius: f32,
        fluid_density: f32,
    ) -> [f32; 3] {
        let r = body_radius.max(0.05);
        let surface_y = self.height_at(world_pos[0], world_pos[2]);
        let depth = (surface_y - (world_pos[1] - r)).clamp(0.0, 2.0 * r);
        if depth <= 0.0 {
            return [0.0, 0.0, 0.0];
        }
        // Spherical cap submerged volume: V = pi * h^2 * (3R - h) / 3
        let vol = std::f32::consts::FRAC_PI_3 * depth * depth * (3.0 * r - depth);
        let up_force = fluid_density * 9.81 * vol;
        // Surface slope wave drift
        let eps = self.world_size / (self.width.max(self.depth) - 1) as f32;
        let slope_x = (self.height_at(world_pos[0] - eps, world_pos[2])
            - self.height_at(world_pos[0] + eps, world_pos[2]))
            / (2.0 * eps);
        let slope_z = (self.height_at(world_pos[0], world_pos[2] - eps)
            - self.height_at(world_pos[0], world_pos[2] + eps))
            / (2.0 * eps);
        [slope_x * up_force * 0.25, up_force, slope_z * up_force * 0.25]
    }
}
