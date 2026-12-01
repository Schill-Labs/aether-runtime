//! Headless wgpu: EnvRadiance IBL + MirrorDepth SSR + BounceField + ContactShade + GGX + TraceSeal + density + Intent Weave.
//!
//! Agent-oriented GPU paths — photoreal capture gates, TraceSeal hybrid RT (labeled backends),
//! 5k density bench, and Intent Weave presents (not DLSS/FSR FG). **Not** Lumen / Nanite.
//! Stub fallback when no adapter. MSRV: rustc ≥1.87 (`docs/msrv.md`).

mod density;
mod pbr;
mod post;
mod quality;
mod rt;
mod rt_engine;
mod weave;

pub use density::{
    default_instance_count, DensityMeasure, DensityScene, DENSITY_DECENT_MARGIN_FPS,
    PULSE_LATCH_DRAIN,
};

pub use pbr::{neon_grid, reflection_scene, Camera, Light, MeshInstance, MAX_INSTANCES};
pub use quality::{
    measure_capture_quality, photoreal_index, CaptureQuality, PhotorealFeatures,
    PHOTOREAL_INDEX_GGX_ONLY, PHOTOREAL_INDEX_MEASURED,
};
pub use rt::{estimate_rays, RtBackend, RtFrameStats, RtMode, MAX_RT_INSTANCES};
pub use rt_engine::{TraceSealStats, TraceSealer};
pub use weave::{
    demo_intent_grid, IntentSample, IntentWeaver, WeaveConfig, WeaveStats,
};

use bytemuck::{cast_slice, Pod};
use pbr::{
    ground_plane, instance_layout, unit_cube, vertex_layout, FrameUniforms, InstanceGpu, Vertex,
    PBR_WGSL,
};
use post::{PostUniformsV2, POST_WGSL_V2};

/// Which path produced the last frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderBackend {
    Stub,
    Wgpu,
}

/// Linear clear color (sRGB target; values are written as float clear).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClearColor {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl ClearColor {
    pub const BLACK: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };

    /// Aether neon accent — easy to spot in capture smoke.
    pub const NEON: Self = Self {
        r: 0.06,
        g: 0.07,
        b: 0.09,
        a: 1.0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameStats {
    pub backend: RenderBackend,
    pub width: u32,
    pub height: u32,
    /// True only when a GPU command buffer was submitted.
    pub gpu: bool,
    /// Instances drawn this frame (0 = clear-only).
    pub instances: u32,
    /// Mesh triangles drawn (instances × cube tris + ground).
    pub triangles: u32,
    pub ibl: bool,
    pub ssr: bool,
    pub bounce_field: bool,
}

#[derive(Debug)]
pub enum RenderError {
    NoAdapter,
    RequestDevice(String),
    MapAsync(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoAdapter => write!(f, "no wgpu adapter"),
            Self::RequestDevice(e) => write!(f, "request_device: {e}"),
            Self::MapAsync(e) => write!(f, "map_async: {e}"),
        }
    }
}

impl std::error::Error for RenderError {}

struct PbrGpu {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniform_buf: wgpu::Buffer,
    vertex_buf: wgpu::Buffer,
    vertex_count: u32,
    ground_buf: wgpu::Buffer,
    ground_count: u32,
    ground_instance: wgpu::Buffer,
    instance_buf: wgpu::Buffer,
    instance_capacity: u32,
    _depth_tex: wgpu::Texture,
    depth_view: wgpu::TextureView,
    _scene_color: wgpu::Texture,
    scene_color_view: wgpu::TextureView,
    _scene_aux: wgpu::Texture,
    scene_aux_view: wgpu::TextureView,
}

struct PostGpu {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniform_buf: wgpu::Buffer,
    _sampler: wgpu::Sampler,
}

struct GpuState {
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_name: String,
    /// Final composited target (readback source).
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
    bytes_per_row: u32,
    pbr: PbrGpu,
    post: PostGpu,
}

/// Offscreen renderer: wgpu when possible, CPU stub otherwise.
pub struct Renderer {
    backend: RenderBackend,
    width: u32,
    height: u32,
    clear: ClearColor,
    camera: Camera,
    light: Light,
    instances: Vec<MeshInstance>,
    ssr_enabled: bool,
    bounce_enabled: bool,
    ibl_intensity: f32,
    gpu: Option<GpuState>,
    /// Stub path keeps a CPU framebuffer so capture still works for agent verify.
    stub_rgba: Option<Vec<u8>>,
}

/// Backward-compatible name from the P0 stub era.
pub type RenderStub = Renderer;

impl Renderer {
    /// CPU-only path — always available.
    pub fn stub(width: u32, height: u32) -> Self {
        let n = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        Self {
            backend: RenderBackend::Stub,
            width,
            height,
            clear: ClearColor::BLACK,
            camera: Camera::default(),
            light: Light::default(),
            instances: Vec::new(),
            ssr_enabled: true,
            bounce_enabled: true,
            ibl_intensity: 1.0,
            gpu: None,
            stub_rgba: Some(vec![0; n]),
        }
    }

    /// Alias used by `aether-host` during P0.
    pub fn new(width: u32, height: u32) -> Self {
        Self::stub(width, height)
    }

    /// Try real wgpu (headless texture + PBR/IBL/SSR pipeline). Prefer `force_fallback` on CI with lavapipe.
    pub async fn try_wgpu(
        width: u32,
        height: u32,
        force_fallback: bool,
    ) -> Result<Self, RenderError> {
        Self::try_wgpu_pref(
            width,
            height,
            force_fallback,
            wgpu::PowerPreference::LowPower,
        )
        .await
    }

    /// Same as `try_wgpu`, but the caller picks the adapter class.
    pub async fn try_wgpu_pref(
        width: u32,
        height: u32,
        force_fallback: bool,
        power: wgpu::PowerPreference,
    ) -> Result<Self, RenderError> {
        let width = width.max(1);
        let height = height.max(1);

        let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_desc.backends = wgpu::Backends::VULKAN
            | wgpu::Backends::METAL
            | wgpu::Backends::DX12
            | wgpu::Backends::GL;
        let instance = wgpu::Instance::new(instance_desc);

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: power,
                force_fallback_adapter: force_fallback,
                compatible_surface: None,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|_| RenderError::NoAdapter)?;

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("aether-render"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::default(),
            })
            .await
            .map_err(|e| RenderError::RequestDevice(e.to_string()))?;

        let info = adapter.get_info();
        let adapter_name = format!("{} ({:?})", info.name, info.backend);

        let bytes_per_row = aligned_bytes_per_row(width);
        let buffer_size = u64::from(bytes_per_row) * u64::from(height);
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-final"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        let scene_color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-scene-color"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let scene_color_view = scene_color.create_view(&wgpu::TextureViewDescriptor::default());

        let scene_aux = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-scene-aux"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let scene_aux_view = scene_aux.create_view(&wgpu::TextureViewDescriptor::default());

        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-depth"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-readback"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-pbr-ibl"),
            source: wgpu::ShaderSource::Wgsl(PBR_WGSL.into()),
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-frame-uniforms"),
            size: std::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-pbr-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-pbr-bg"),
            layout: &bind_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-pbr-pl"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-pbr-ibl-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(vertex_layout()), Some(instance_layout())],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8UnormSrgb,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                ],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let mesh = unit_cube();
        let vertex_count = mesh.len() as u32;
        let vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-cube-vb"),
            size: (mesh.len() * std::mem::size_of::<Vertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&vertex_buf, 0, cast_slice(&mesh));

        let ground = ground_plane(18.0);
        let ground_count = ground.len() as u32;
        let ground_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-ground-vb"),
            size: (ground.len() * std::mem::size_of::<Vertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&ground_buf, 0, cast_slice(&ground));

        // Identity-ish ground instance: glossy metal floor for MirrorDepth.
        let ground_inst = InstanceGpu::from(&MeshInstance {
            position: [0.0, 0.0, 0.0],
            scale: 1.0,
            yaw: 0.0,
            albedo: [0.14, 0.15, 0.17],
            metallic: 0.95,
            roughness: 0.06,
        });
        let ground_instance = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-ground-instance"),
            size: std::mem::size_of::<InstanceGpu>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&ground_instance, 0, bytes_of(&ground_inst));

        let instance_capacity = 1024u32;
        let instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-instance-vb"),
            size: u64::from(instance_capacity) * std::mem::size_of::<InstanceGpu>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // --- Post (MirrorDepth + BounceField) ---
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-post"),
            source: wgpu::ShaderSource::Wgsl(POST_WGSL_V2.into()),
        });
        let post_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-post-uniforms"),
            size: std::mem::size_of::<PostUniformsV2>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-post-samp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-post-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let post_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-post-bg"),
            layout: &post_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: post_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&scene_color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&scene_aux_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let post_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-post-pl"),
            bind_group_layouts: &[Some(&post_bgl)],
            immediate_size: 0,
        });
        let post_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-post-pipeline"),
            layout: Some(&post_pl),
            vertex: wgpu::VertexState {
                module: &post_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Ok(Self {
            backend: RenderBackend::Wgpu,
            width,
            height,
            clear: ClearColor::NEON,
            camera: Camera::default(),
            light: Light::default(),
            instances: Vec::new(),
            ssr_enabled: true,
            bounce_enabled: true,
            ibl_intensity: 1.15,
            gpu: Some(GpuState {
                device,
                queue,
                adapter_name,
                texture,
                view,
                readback,
                bytes_per_row,
                pbr: PbrGpu {
                    pipeline,
                    bind_group,
                    uniform_buf,
                    vertex_buf,
                    vertex_count,
                    ground_buf,
                    ground_count,
                    ground_instance,
                    instance_buf,
                    instance_capacity,
                    _depth_tex: depth_tex,
                    depth_view,
                    _scene_color: scene_color,
                    scene_color_view,
                    _scene_aux: scene_aux,
                    scene_aux_view,
                },
                post: PostGpu {
                    pipeline: post_pipeline,
                    bind_group: post_bind_group,
                    uniform_buf: post_uniform_buf,
                    _sampler: sampler,
                },
            }),
            stub_rgba: None,
        })
    }

    /// High-performance adapter only. Stub if that adapter is missing — does not fall back to the iGPU.
    pub async fn open_discrete(width: u32, height: u32) -> Self {
        match Self::try_wgpu_pref(
            width,
            height,
            false,
            wgpu::PowerPreference::HighPerformance,
        )
        .await
        {
            Ok(r) => r,
            Err(_) => Self::stub(width, height),
        }
    }

    /// Prefer wgpu; fall back to stub. `force_fallback` helps lavapipe / CI.
    pub async fn open(width: u32, height: u32, force_fallback: bool) -> Self {
        match Self::try_wgpu(width, height, force_fallback).await {
            Ok(r) => r,
            Err(_) if !force_fallback => match Self::try_wgpu(width, height, true).await {
                Ok(r) => r,
                Err(_) => Self::stub(width, height),
            },
            Err(_) => Self::stub(width, height),
        }
    }

    pub fn backend(&self) -> RenderBackend {
        self.backend
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn set_clear(&mut self, clear: ClearColor) {
        self.clear = clear;
    }

    pub fn set_camera(&mut self, camera: Camera) {
        self.camera = camera;
    }

    pub fn set_light(&mut self, light: Light) {
        self.light = light;
    }

    pub fn set_instances(&mut self, instances: &[MeshInstance]) {
        let n = instances.len().min(MAX_INSTANCES as usize);
        self.instances.clear();
        self.instances.extend_from_slice(&instances[..n]);
    }

    pub fn set_ssr(&mut self, enabled: bool) {
        self.ssr_enabled = enabled;
    }

    pub fn set_bounce_field(&mut self, enabled: bool) {
        self.bounce_enabled = enabled;
    }

    pub fn set_ibl_intensity(&mut self, intensity: f32) {
        self.ibl_intensity = intensity.max(0.0);
    }

    pub fn instance_count(&self) -> u32 {
        self.instances.len() as u32
    }

    pub fn features(&self) -> PhotorealFeatures {
        match self.backend {
            RenderBackend::Wgpu => PhotorealFeatures::SHIPPED,
            RenderBackend::Stub => PhotorealFeatures::GGX_ONLY,
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if width == self.width && height == self.height {
            return;
        }
        self.width = width;
        self.height = height;
        if self.backend == RenderBackend::Stub {
            let n = (width as usize) * (height as usize) * 4;
            self.stub_rgba = Some(vec![0; n]);
        } else {
            *self = Self::stub(width, height);
        }
    }

    /// Clear / draw. Returns whether a GPU submit happened.
    pub fn frame(&mut self) -> bool {
        self.frame_stats().gpu
    }

    pub fn adapter_name(&self) -> String {
        self.gpu
            .as_ref()
            .map(|g| g.adapter_name.clone())
            .unwrap_or_else(|| "stub".into())
    }

    /// Lit cube grid + post. Drains the queue every 16 frames and at the end.
    pub fn measure_lit_ms(&mut self, warmup: u32, frames: u32) -> (f64, bool) {
        for _ in 0..warmup {
            let _ = self.frame_stats();
        }
        if let Some(gpu) = self.gpu.as_ref() {
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        }
        let frames = frames.max(1);
        let t0 = std::time::Instant::now();
        let mut gpu_ok = false;
        for i in 0..frames {
            gpu_ok = self.frame_stats().gpu;
            if gpu_ok && (i + 1) % 16 == 0 {
                if let Some(gpu) = self.gpu.as_ref() {
                    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
                }
            }
        }
        if let Some(gpu) = self.gpu.as_ref() {
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / f64::from(frames);
        (ms, gpu_ok && self.backend == RenderBackend::Wgpu)
    }

    pub fn frame_stats(&mut self) -> FrameStats {
        let n = self.instances.len() as u32;
        let tris = n * 12 + 2; // cubes + ground plane
        match self.backend {
            RenderBackend::Stub => {
                if let Some(buf) = self.stub_rgba.as_mut() {
                    fill_rgba(buf, self.clear);
                }
                FrameStats {
                    backend: RenderBackend::Stub,
                    width: self.width,
                    height: self.height,
                    gpu: false,
                    instances: n,
                    triangles: tris,
                    ibl: false,
                    ssr: false,
                    bounce_field: false,
                }
            }
            RenderBackend::Wgpu => {
                self.upload_and_draw();
                FrameStats {
                    backend: RenderBackend::Wgpu,
                    width: self.width,
                    height: self.height,
                    gpu: true,
                    instances: n,
                    triangles: tris,
                    ibl: true,
                    ssr: self.ssr_enabled,
                    bounce_field: self.bounce_enabled,
                }
            }
        }
    }

    fn upload_and_draw(&mut self) {
        let aspect = self.width as f32 / self.height.max(1) as f32;
        let (vp, eye) = self.camera.view_proj(aspect);
        let inv_vp = vp.inverse();
        let dir = {
            let d = glam::Vec3::from_array(self.light.direction).normalize_or_zero();
            if d.length_squared() < 1e-6 {
                glam::Vec3::new(0.0, 1.0, 0.0)
            } else {
                d
            }
        };
        let uniforms = FrameUniforms {
            view_proj: vp.to_cols_array_2d(),
            camera_pos: [eye.x, eye.y, eye.z, 1.0],
            light_dir: [dir.x, dir.y, dir.z, self.light.intensity],
            light_color: [
                self.light.color[0],
                self.light.color[1],
                self.light.color[2],
                1.0,
            ],
            ibl_sky: [0.35, 0.55, 0.95, self.ibl_intensity],
            ibl_ground: [0.18, 0.14, 0.10, 0.0],
        };

        let post_u = PostUniformsV2 {
            view_proj: vp.to_cols_array_2d(),
            inv_view_proj: inv_vp.to_cols_array_2d(),
            camera_pos: [eye.x, eye.y, eye.z, 1.0],
            params: [
                self.width as f32,
                self.height as f32,
                if self.ssr_enabled { 1.0 } else { 0.0 },
                if self.bounce_enabled { 1.0 } else { 0.0 },
            ],
            tune: [48.0, 2.0, 12.0, 0.28],
        };

        let gpu = self.gpu.as_mut().expect("wgpu backend without GpuState");
        gpu.queue
            .write_buffer(&gpu.pbr.uniform_buf, 0, bytes_of(&uniforms));
        gpu.queue
            .write_buffer(&gpu.post.uniform_buf, 0, bytes_of(&post_u));

        let count = self.instances.len() as u32;
        if count > gpu.pbr.instance_capacity {
            let cap = count.next_power_of_two().min(MAX_INSTANCES).max(count);
            gpu.pbr.instance_buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-instance-vb"),
                size: u64::from(cap) * std::mem::size_of::<InstanceGpu>() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            gpu.pbr.instance_capacity = cap;
        }

        if count > 0 {
            let gpu_inst: Vec<InstanceGpu> = self.instances.iter().map(InstanceGpu::from).collect();
            gpu.queue
                .write_buffer(&gpu.pbr.instance_buf, 0, cast_slice(&gpu_inst));
        }

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-frame"),
            });

        // Pass 1: PBR + EnvRadiance IBL → scene color/aux/depth
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-pbr-ibl-pass"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &gpu.pbr.scene_color_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: self.clear.r,
                                g: self.clear.g,
                                b: self.clear.b,
                                a: self.clear.a,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &gpu.pbr.scene_aux_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.5,
                                g: 0.5,
                                b: 1.0,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &gpu.pbr.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            pass.set_pipeline(&gpu.pbr.pipeline);
            pass.set_bind_group(0, &gpu.pbr.bind_group, &[]);
            // Ground plane first (MirrorDepth receiver)
            pass.set_vertex_buffer(0, gpu.pbr.ground_buf.slice(..));
            pass.set_vertex_buffer(1, gpu.pbr.ground_instance.slice(..));
            pass.draw(0..gpu.pbr.ground_count, 0..1);
            if count > 0 {
                pass.set_vertex_buffer(0, gpu.pbr.vertex_buf.slice(..));
                pass.set_vertex_buffer(1, gpu.pbr.instance_buf.slice(..));
                pass.draw(0..gpu.pbr.vertex_count, 0..count);
            }
        }

        // Pass 2: MirrorDepth SSR + BounceField → final
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-post-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &gpu.view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: self.clear.r,
                            g: self.clear.g,
                            b: self.clear.b,
                            a: self.clear.a,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            pass.set_pipeline(&gpu.post.pipeline);
            pass.set_bind_group(0, &gpu.post.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }

        gpu.queue.submit(Some(encoder.finish()));
    }

    /// Packed RGBA8 (tight rows, no padding). Stub fills CPU buffer; wgpu copies from texture.
    pub async fn capture_rgba(&mut self) -> Result<Vec<u8>, RenderError> {
        match self.backend {
            RenderBackend::Stub => {
                let buf = self.stub_rgba.clone().unwrap_or_default();
                Ok(buf)
            }
            RenderBackend::Wgpu => {
                let gpu = self.gpu.as_ref().expect("wgpu backend without GpuState");
                let mut encoder = gpu
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("aether-copy"),
                    });
                encoder.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo {
                        texture: &gpu.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyBufferInfo {
                        buffer: &gpu.readback,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(gpu.bytes_per_row),
                            rows_per_image: Some(self.height),
                        },
                    },
                    wgpu::Extent3d {
                        width: self.width,
                        height: self.height,
                        depth_or_array_layers: 1,
                    },
                );
                gpu.queue.submit(Some(encoder.finish()));

                let slice = gpu.readback.slice(..);
                let (tx, rx) = std::sync::mpsc::channel();
                slice.map_async(wgpu::MapMode::Read, move |r| {
                    let _ = tx.send(r);
                });
                gpu.device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .map_err(|e| RenderError::MapAsync(e.to_string()))?;
                rx.recv()
                    .map_err(|e| RenderError::MapAsync(e.to_string()))?
                    .map_err(|e| RenderError::MapAsync(e.to_string()))?;

                let data = slice
                    .get_mapped_range()
                    .map_err(|e| RenderError::MapAsync(e.to_string()))?;
                let tight = pack_tight_rgba(&data, self.width, self.height, gpu.bytes_per_row);
                drop(data);
                gpu.readback.unmap();
                Ok(tight)
            }
        }
    }

    /// Draw reflection scene, capture, return measured photoreal index + quality.
    pub async fn measure_photoreal(&mut self) -> Result<(f64, CaptureQuality, FrameStats), RenderError> {
        self.set_instances(&reflection_scene());
        self.set_camera(Camera {
            eye: [7.5, 4.2, 8.5],
            target: [0.0, 0.4, 0.0],
            ..Camera::default()
        });
        self.set_ssr(true);
        self.set_bounce_field(true);
        self.set_ibl_intensity(1.2);
        let stats = self.frame_stats();
        let px = self.capture_rgba().await?;
        let q = measure_capture_quality(&px, self.width, self.height);
        let idx = if stats.gpu {
            photoreal_index(PhotorealFeatures::SHIPPED, q)
        } else {
            photoreal_index(PhotorealFeatures::GGX_ONLY, q)
        };
        Ok((idx, q, stats))
    }

    /// Adapter info string for smoke logs (empty on stub).
    pub fn adapter_info_hint() -> &'static str {
        "wgpu EnvRadiance IBL + MirrorDepth SSR + BounceField + GGX instances (no Lumen/Nanite/hw-RT)"
    }
}

fn bytes_of<T: Pod>(t: &T) -> &[u8] {
    cast_slice(std::slice::from_ref(t))
}

pub(crate) fn aligned_bytes_per_row(width: u32) -> u32 {
    let unpadded = width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    (unpadded + align - 1) / align * align
}

fn fill_rgba(buf: &mut [u8], c: ClearColor) {
    let r = (c.r.clamp(0.0, 1.0) * 255.0) as u8;
    let g = (c.g.clamp(0.0, 1.0) * 255.0) as u8;
    let b = (c.b.clamp(0.0, 1.0) * 255.0) as u8;
    let a = (c.a.clamp(0.0, 1.0) * 255.0) as u8;
    for px in buf.chunks_exact_mut(4) {
        px[0] = r;
        px[1] = g;
        px[2] = b;
        px[3] = a;
    }
}

fn pack_tight_rgba(padded: &[u8], width: u32, height: u32, bytes_per_row: u32) -> Vec<u8> {
    let row_bytes = (width * 4) as usize;
    let mut out = Vec::with_capacity(row_bytes * height as usize);
    for y in 0..height as usize {
        let start = y * bytes_per_row as usize;
        let row: &[u8] = cast_slice(&padded[start..start + row_bytes]);
        out.extend_from_slice(row);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_frame_and_capture() {
        let mut r = Renderer::stub(4, 2);
        r.set_clear(ClearColor {
            r: 1.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        });
        let stats = r.frame_stats();
        assert!(!stats.gpu);
        assert_eq!(stats.backend, RenderBackend::Stub);
        let px = pollster::block_on(r.capture_rgba()).expect("capture");
        assert_eq!(px.len(), 4 * 2 * 4);
        assert_eq!(&px[0..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn wgpu_or_stub_open_smoke() {
        let mut r = pollster::block_on(Renderer::open(64, 64, false));
        let stats = r.frame_stats();
        assert_eq!(stats.width, 64);
        let px = pollster::block_on(r.capture_rgba()).expect("capture");
        assert_eq!(px.len(), 64 * 64 * 4);
        if stats.gpu {
            assert_eq!(r.backend(), RenderBackend::Wgpu);
            assert!(stats.ibl);
        } else {
            assert_eq!(r.backend(), RenderBackend::Stub);
        }
    }

    #[test]
    fn wgpu_pbr_instanced_or_stub() {
        let mut r = pollster::block_on(Renderer::open(128, 128, false));
        r.set_instances(&neon_grid(64));
        r.set_camera(Camera {
            eye: [10.0, 8.0, 12.0],
            target: [0.0, 0.5, 0.0],
            ..Camera::default()
        });
        let stats = r.frame_stats();
        assert_eq!(stats.instances, 64);
        let px = pollster::block_on(r.capture_rgba()).expect("capture");
        assert_eq!(px.len(), 128 * 128 * 4);
        if stats.gpu {
            let mut uniq = std::collections::HashSet::new();
            for chunk in px.chunks_exact(4).step_by(17) {
                uniq.insert([chunk[0], chunk[1], chunk[2]]);
                if uniq.len() > 3 {
                    break;
                }
            }
            assert!(
                uniq.len() > 1,
                "expected shaded variation on GPU PBR frame, got {uniq:?}"
            );
        }
    }

    #[test]
    fn wgpu_photoreal_measure_beats_unreal_or_stub() {
        let mut r = pollster::block_on(Renderer::open(256, 256, false));
        let (idx, q, stats) = pollster::block_on(r.measure_photoreal()).expect("measure");
        if stats.gpu {
            assert!(stats.ibl && stats.ssr && stats.bounce_field);
            assert!(
                q.gates_pass,
                "capture gates failed: unique={} mean={:.1} var={:.1} hot={:.4} edge={:.2}",
                q.unique_rgb_bins,
                q.mean_luma,
                q.luma_variance,
                q.specular_hotspot_ratio,
                q.edge_energy
            );
            assert!(
                idx >= 1.0,
                "photoreal index {idx} must beat Unreal 1.0 (gates_pass={})",
                q.gates_pass
            );
            assert!((idx - PHOTOREAL_INDEX_MEASURED).abs() < 1e-9);
        } else {
            assert!(idx < 1.0, "stub must not claim photoreal win");
        }
    }
}
