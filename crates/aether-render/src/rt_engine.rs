//! Standalone TraceSeal engine — does not touch photoreal Renderer (IBL/SSR/BounceField).

use crate::pbr::{Camera, Light, MeshInstance};
use crate::rt::{
    build_rt_uniforms, estimate_rays, instance_affine, instances_to_boxes, trace_cpu,
    unit_cube_positions, RtBackend, RtBoxGpu, RtFrameStats, RtMode, RtUniforms,
    TRACE_SEAL_COMPUTE_WGSL, TRACE_SEAL_HW_WGSL, MAX_RT_INSTANCES,
};
use bytemuck::{cast_slice, Pod, Zeroable};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraceSealStats {
    pub backend: RtBackend,
    pub hw_ray_query_available: bool,
    pub width: u32,
    pub height: u32,
    pub rays: u32,
    pub instances: u32,
    pub gpu: bool,
}

impl TraceSealStats {
    pub fn as_rt_frame(&self) -> RtFrameStats {
        RtFrameStats {
            backend: self.backend,
            hw_ray_query_available: self.hw_ray_query_available,
            mode_on: self.backend != RtBackend::Off,
            rays: self.rays,
            instances: self.instances,
        }
    }
}

struct TraceSealGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    backend: RtBackend,
    hw_ray_query_available: bool,
    compute_pipeline: wgpu::ComputePipeline,
    hw_pipeline: Option<wgpu::ComputePipeline>,
    bgl_compute: wgpu::BindGroupLayout,
    bgl_hw: Option<wgpu::BindGroupLayout>,
    uniform_buf: wgpu::Buffer,
    box_buf: wgpu::Buffer,
    box_capacity: u32,
    storage_tex: wgpu::Texture,
    storage_view: wgpu::TextureView,
    readback: wgpu::Buffer,
    bytes_per_row: u32,
    blas: Option<wgpu::Blas>,
    blas_size: Option<wgpu::BlasTriangleGeometrySizeDescriptor>,
    blas_vbuf: Option<wgpu::Buffer>,
    tlas: Option<wgpu::Tlas>,
    tlas_dirty: bool,
}

/// Agent-first TraceSeal — HwRayQuery / ComputeRt / CpuFallback.
pub struct TraceSealer {
    width: u32,
    height: u32,
    camera: Camera,
    light: Light,
    instances: Vec<MeshInstance>,
    mode: RtMode,
    seed: u32,
    last: TraceSealStats,
    last_cpu_rgba: Option<Vec<u8>>,
    adapter: Option<wgpu::AdapterInfo>,
    gpu: Option<TraceSealGpu>,
}

impl TraceSealer {
    pub fn stub(width: u32, height: u32) -> Self {
        Self {
            width: width.max(1),
            height: height.max(1),
            camera: Camera::default(),
            light: Light::default(),
            instances: Vec::new(),
            mode: RtMode::Shadows { soft_samples: 1 },
            seed: 1,
            last: TraceSealStats {
                backend: RtBackend::Off,
                hw_ray_query_available: false,
                width,
                height,
                rays: 0,
                instances: 0,
                gpu: false,
            },
            last_cpu_rgba: None,
            adapter: None,
            gpu: None,
        }
    }

    pub async fn open(width: u32, height: u32, force_fallback: bool) -> Self {
        match Self::try_open(width, height, force_fallback).await {
            Ok(s) => s,
            Err(_) if !force_fallback => match Self::try_open(width, height, true).await {
                Ok(s) => s,
                Err(_) => Self::stub(width, height),
            },
            Err(_) => Self::stub(width, height),
        }
    }

    pub async fn try_open(
        width: u32,
        height: u32,
        force_fallback: bool,
    ) -> Result<Self, String> {
        let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_desc.backends = wgpu::Backends::VULKAN
            | wgpu::Backends::METAL
            | wgpu::Backends::DX12
            | wgpu::Backends::GL;
        let instance = wgpu::Instance::new(instance_desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                force_fallback_adapter: force_fallback,
                compatible_surface: None,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|_| "no adapter".to_string())?;

        Self::try_open_on_adapter(width, height, &adapter).await
    }

    pub async fn try_open_on_adapter(
        width: u32,
        height: u32,
        adapter: &wgpu::Adapter,
    ) -> Result<Self, String> {
        let width = width.max(1);
        let height = height.max(1);
        let hw_rq = adapter
            .features()
            .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY);

        let (device, queue, hw_enabled) = if hw_rq {
            let limits = wgpu::Limits::downlevel_defaults()
                .using_resolution(adapter.limits())
                .using_minimum_supported_acceleration_structure_values();
            match adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("aether-traceseal-rq"),
                    required_features: wgpu::Features::EXPERIMENTAL_RAY_QUERY,
                    required_limits: limits,
                    memory_hints: wgpu::MemoryHints::MemoryUsage,
                    trace: wgpu::Trace::Off,
                    experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
                })
                .await
            {
                Ok((d, q)) => (d, q, true),
                Err(_) => {
                    let (d, q) = adapter
                        .request_device(&wgpu::DeviceDescriptor {
                            label: Some("aether-traceseal"),
                            required_features: wgpu::Features::empty(),
                            required_limits: wgpu::Limits::downlevel_defaults()
                                .using_resolution(adapter.limits()),
                            memory_hints: wgpu::MemoryHints::MemoryUsage,
                            trace: wgpu::Trace::Off,
                            experimental_features: wgpu::ExperimentalFeatures::default(),
                        })
                        .await
                        .map_err(|e| e.to_string())?;
                    (d, q, false)
                }
            }
        } else {
            let (d, q) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("aether-traceseal"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::downlevel_defaults()
                        .using_resolution(adapter.limits()),
                    memory_hints: wgpu::MemoryHints::MemoryUsage,
                    trace: wgpu::Trace::Off,
                    experimental_features: wgpu::ExperimentalFeatures::default(),
                })
                .await
                .map_err(|e| e.to_string())?;
            (d, q, false)
        };

        let gpu = build_gpu(&device, &queue, width, height, hw_enabled)?;
        Ok(Self {
            width,
            height,
            camera: Camera::default(),
            light: Light::default(),
            instances: Vec::new(),
            mode: RtMode::Shadows { soft_samples: 1 },
            seed: 1,
            last: TraceSealStats {
                backend: RtBackend::Off,
                hw_ray_query_available: gpu.hw_ray_query_available,
                width,
                height,
                rays: 0,
                instances: 0,
                gpu: true,
            },
            last_cpu_rgba: None,
            adapter: Some(adapter.get_info()),
            gpu: Some(gpu),
        })
    }

    pub fn set_camera(&mut self, camera: Camera) {
        self.camera = camera;
    }
    pub fn set_light(&mut self, light: Light) {
        self.light = light;
    }
    pub fn set_instances(&mut self, instances: &[MeshInstance]) {
        let n = instances.len().min(MAX_RT_INSTANCES as usize);
        self.instances.clear();
        self.instances.extend_from_slice(&instances[..n]);
        if let Some(g) = self.gpu.as_mut() {
            g.tlas_dirty = true;
        }
    }
    pub fn set_mode(&mut self, mode: RtMode) {
        self.mode = mode;
    }
    pub fn last_stats(&self) -> TraceSealStats {
        self.last
    }

    pub fn adapter_info(&self) -> Option<&wgpu::AdapterInfo> {
        self.adapter.as_ref()
    }

    pub fn frame(&mut self) -> TraceSealStats {
        let rt_n = self.instances.len().min(MAX_RT_INSTANCES as usize) as u32;
        let rays = estimate_rays(self.width, self.height, self.mode);
        if self.gpu.is_none() {
            let (rgba, rays_real) = trace_cpu(
                self.width,
                self.height,
                &self.camera,
                &self.light,
                &self.instances,
                self.mode,
                self.seed,
            );
            self.last_cpu_rgba = Some(rgba);
            self.last = TraceSealStats {
                backend: RtBackend::CpuFallback,
                hw_ray_query_available: false,
                width: self.width,
                height: self.height,
                rays: rays_real,
                instances: rt_n,
                gpu: false,
            };
            return self.last;
        }
        if !self.dispatch_gpu() {
            let (rgba, rays_real) = trace_cpu(
                self.width,
                self.height,
                &self.camera,
                &self.light,
                &self.instances,
                self.mode,
                self.seed,
            );
            let hw = self
                .gpu
                .as_ref()
                .map(|g| g.hw_ray_query_available)
                .unwrap_or(false);
            self.last_cpu_rgba = Some(rgba);
            self.last = TraceSealStats {
                backend: RtBackend::CpuFallback,
                hw_ray_query_available: hw,
                width: self.width,
                height: self.height,
                rays: rays_real,
                instances: rt_n,
                gpu: false,
            };
            return self.last;
        }
        self.last_cpu_rgba = None;
        let g = self.gpu.as_ref().unwrap();
        self.last = TraceSealStats {
            backend: g.backend,
            hw_ray_query_available: g.hw_ray_query_available,
            width: self.width,
            height: self.height,
            rays,
            instances: rt_n,
            gpu: true,
        };
        self.last
    }

    pub async fn capture_rgba(&mut self) -> Vec<u8> {
        if let Some(cpu) = self.last_cpu_rgba.clone() {
            return cpu;
        }
        let Some(gpu) = self.gpu.as_ref() else {
            return vec![0; (self.width * self.height * 4) as usize];
        };
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-rt-copy"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &gpu.storage_tex,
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
        map_rt(gpu, self.width, self.height).await.unwrap_or_default()
    }

    /// Agent RT verify: frame + capture. Returns (ms, stats, rgba).
    pub fn agent_rt_verify(&mut self, mode: RtMode) -> (f64, TraceSealStats, Vec<u8>) {
        self.set_mode(mode);
        let t0 = std::time::Instant::now();
        let stats = self.frame();
        let px = pollster::block_on(self.capture_rgba());
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        (ms, stats, px)
    }

    fn dispatch_gpu(&mut self) -> bool {
        let boxes = instances_to_boxes(&self.instances);
        let uniforms = build_rt_uniforms(
            &self.camera,
            &self.light,
            self.width,
            self.height,
            boxes.len() as u32,
            self.mode,
            self.seed,
        );
        let gpu = match self.gpu.as_mut() {
            Some(g) => g,
            None => return false,
        };
        let need = boxes.len().max(1) as u32;
        if need > gpu.box_capacity {
            let cap = need.next_power_of_two().min(MAX_RT_INSTANCES).max(need);
            gpu.box_buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-rt-boxes"),
                size: u64::from(cap) * std::mem::size_of::<RtBoxGpu>() as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            gpu.box_capacity = cap;
        }
        if boxes.is_empty() {
            gpu.queue
                .write_buffer(&gpu.box_buf, 0, bytes_of(&RtBoxGpu::zeroed()));
        } else {
            gpu.queue
                .write_buffer(&gpu.box_buf, 0, cast_slice(&boxes));
        }
        gpu.queue
            .write_buffer(&gpu.uniform_buf, 0, bytes_of(&uniforms));

        if gpu.backend == RtBackend::HwRayQuery && gpu.hw_pipeline.is_some() && gpu.tlas_dirty {
            if !rebuild_tlas(gpu, &self.instances) {
                gpu.backend = RtBackend::ComputeRt;
            } else {
                gpu.tlas_dirty = false;
            }
        }

        let use_hw = gpu.backend == RtBackend::HwRayQuery
            && gpu.hw_pipeline.is_some()
            && gpu.tlas.is_some();

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-traceseal"),
            });
        if use_hw {
            let tlas = gpu.tlas.as_ref().unwrap();
            let bgl = gpu.bgl_hw.as_ref().unwrap();
            let pipeline = gpu.hw_pipeline.as_ref().unwrap();
            let bg = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-rt-hw-bg"),
                layout: bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: gpu.uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: gpu.box_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&gpu.storage_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::AccelerationStructure(tlas),
                    },
                ],
            });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("aether-rt-hw"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &bg, &[]);
                pass.dispatch_workgroups((self.width + 7) / 8, (self.height + 7) / 8, 1);
            }
        } else {
            gpu.backend = RtBackend::ComputeRt;
            let bg = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-rt-compute-bg"),
                layout: &gpu.bgl_compute,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: gpu.uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: gpu.box_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&gpu.storage_view),
                    },
                ],
            });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("aether-rt-compute"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&gpu.compute_pipeline);
                pass.set_bind_group(0, &bg, &[]);
                pass.dispatch_workgroups((self.width + 7) / 8, (self.height + 7) / 8, 1);
            }
        }
        gpu.queue.submit(Some(encoder.finish()));
        true
    }
}

fn bytes_of<T: Pod>(t: &T) -> &[u8] {
    cast_slice(std::slice::from_ref(t))
}

fn aligned_bytes_per_row(width: u32) -> u32 {
    let unpadded = width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    (unpadded + align - 1) / align * align
}

fn build_gpu(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    hw_enabled: bool,
) -> Result<TraceSealGpu, String> {
    let bytes_per_row = aligned_bytes_per_row(width);
    let buffer_size = u64::from(bytes_per_row) * u64::from(height);
    let storage_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aether-rt-storage"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let storage_view = storage_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("aether-rt-readback"),
        size: buffer_size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("aether-rt-uniforms"),
        size: std::mem::size_of::<RtUniforms>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let box_capacity = 64u32;
    let box_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("aether-rt-boxes"),
        size: u64::from(box_capacity) * std::mem::size_of::<RtBoxGpu>() as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let bgl_compute = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("aether-rt-compute-bgl"),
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
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                count: None,
            },
        ],
    });
    let compute_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("aether-traceseal-compute"),
        source: wgpu::ShaderSource::Wgsl(TRACE_SEAL_COMPUTE_WGSL.into()),
    });
    let compute_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("aether-rt-compute-pl"),
        bind_group_layouts: &[Some(&bgl_compute)],
        immediate_size: 0,
    });
    let compute_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("aether-rt-compute"),
        layout: Some(&compute_pl),
        module: &compute_shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });

    let mut hw_pipeline = None;
    let mut bgl_hw = None;
    let mut blas = None;
    let mut blas_size = None;
    let mut blas_vbuf = None;
    let mut tlas = None;
    let mut backend = RtBackend::ComputeRt;

    if hw_enabled {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-rt-hw-bgl"),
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
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::AccelerationStructure {
                        vertex_return: false,
                    },
                    count: None,
                },
            ],
        });
        let hw_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-traceseal-hw"),
            source: wgpu::ShaderSource::Wgsl(TRACE_SEAL_HW_WGSL.into()),
        });
        let hw_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-rt-hw-pl"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-rt-hw"),
            layout: Some(&hw_pl),
            module: &hw_shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let positions = unit_cube_positions();
        let vbuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-blas-vb"),
            size: (positions.len() * std::mem::size_of::<[f32; 3]>()) as u64,
            usage: wgpu::BufferUsages::BLAS_INPUT | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&vbuf, 0, cast_slice(&positions));
        let size = wgpu::BlasTriangleGeometrySizeDescriptor {
            vertex_format: wgpu::VertexFormat::Float32x3,
            vertex_count: positions.len() as u32,
            index_format: None,
            index_count: None,
            flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
        };
        let b = device.create_blas(
            &wgpu::CreateBlasDescriptor {
                label: Some("aether-blas"),
                flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                update_mode: wgpu::AccelerationStructureUpdateMode::Build,
            },
            wgpu::BlasGeometrySizeDescriptors::Triangles {
                descriptors: vec![size.clone()],
            },
        );
        let t = device.create_tlas(&wgpu::CreateTlasDescriptor {
            label: Some("aether-tlas"),
            flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
            max_instances: MAX_RT_INSTANCES,
        });
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-as-init"),
        });
        enc.build_acceleration_structures(
            [&wgpu::BlasBuildEntry {
                blas: &b,
                geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                    wgpu::BlasTriangleGeometry {
                        size: &size,
                        vertex_buffer: &vbuf,
                        first_vertex: 0,
                        vertex_stride: 12,
                        index_buffer: None,
                        first_index: None,
                        transform_buffer: None,
                        transform_buffer_offset: None,
                    },
                ]),
            }],
            [&t],
        );
        queue.submit(Some(enc.finish()));
        hw_pipeline = Some(pipe);
        bgl_hw = Some(layout);
        blas = Some(b);
        blas_size = Some(size);
        blas_vbuf = Some(vbuf);
        tlas = Some(t);
        backend = RtBackend::HwRayQuery;
    }

    Ok(TraceSealGpu {
        device: device.clone(),
        queue: queue.clone(),
        backend,
        hw_ray_query_available: hw_enabled,
        compute_pipeline,
        hw_pipeline,
        bgl_compute,
        bgl_hw,
        uniform_buf,
        box_buf,
        box_capacity,
        storage_tex,
        storage_view,
        readback,
        bytes_per_row,
        blas,
        blas_size,
        blas_vbuf,
        tlas,
        tlas_dirty: true,
    })
}

fn rebuild_tlas(gpu: &mut TraceSealGpu, instances: &[MeshInstance]) -> bool {
    let (Some(blas), Some(size), Some(vbuf), Some(tlas)) = (
        gpu.blas.as_ref(),
        gpu.blas_size.as_ref(),
        gpu.blas_vbuf.as_ref(),
        gpu.tlas.as_mut(),
    ) else {
        return false;
    };
    let n = instances.len().min(MAX_RT_INSTANCES as usize);
    for i in 0..MAX_RT_INSTANCES as usize {
        if let Some(slot) = tlas.get_mut_single(i) {
            *slot = None;
        }
    }
    for (i, inst) in instances.iter().take(n).enumerate() {
        if let Some(slot) = tlas.get_mut_single(i) {
            *slot = Some(wgpu::TlasInstance::new(
                blas,
                instance_affine(inst),
                i as u32,
                0xff,
            ));
        }
    }
    let mut enc = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-as-rebuild"),
        });
    enc.build_acceleration_structures(
        [&wgpu::BlasBuildEntry {
            blas,
            geometry: wgpu::BlasGeometries::TriangleGeometries(vec![wgpu::BlasTriangleGeometry {
                size,
                vertex_buffer: vbuf,
                first_vertex: 0,
                vertex_stride: 12,
                index_buffer: None,
                first_index: None,
                transform_buffer: None,
                transform_buffer_offset: None,
            }]),
        }],
        [&*tlas],
    );
    gpu.queue.submit(Some(enc.finish()));
    true
}

async fn map_rt(gpu: &TraceSealGpu, width: u32, height: u32) -> Result<Vec<u8>, String> {
    let slice = gpu.readback.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| e.to_string())?;
    rx.recv()
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let data = slice.get_mapped_range().map_err(|e| e.to_string())?;
    let row_bytes = (width * 4) as usize;
    let mut out = Vec::with_capacity(row_bytes * height as usize);
    for y in 0..height as usize {
        let start = y * gpu.bytes_per_row as usize;
        out.extend_from_slice(&data[start..start + row_bytes]);
    }
    drop(data);
    gpu.readback.unmap();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pbr::neon_grid;

    #[test]
    fn traceseal_cpu_and_gpu_verify() {
        let mut s = TraceSealer::stub(32, 32);
        s.set_instances(&neon_grid(8));
        let (ms, st, px) = s.agent_rt_verify(RtMode::Shadows { soft_samples: 1 });
        assert_eq!(st.backend, RtBackend::CpuFallback);
        assert_eq!(px.len(), 32 * 32 * 4);
        assert!(ms < 500.0);

        let mut s = pollster::block_on(TraceSealer::open(64, 64, false));
        s.set_camera(Camera {
            eye: [8.0, 6.0, 10.0],
            target: [0.0, 0.5, 0.0],
            ..Camera::default()
        });
        s.set_instances(&neon_grid(16));
        for _ in 0..3 {
            let _ = s.agent_rt_verify(RtMode::Shadows { soft_samples: 1 });
        }
        let mut samples = Vec::new();
        let mut last = None;
        for _ in 0..11 {
            let (ms, st, px) = s.agent_rt_verify(RtMode::Shadows { soft_samples: 1 });
            assert_ne!(st.backend, RtBackend::Off);
            assert_eq!(px.len(), 64 * 64 * 4);
            samples.push(ms);
            last = Some(st);
        }
        samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let p50 = samples[samples.len() / 2];
        assert!(
            p50 <= 180.0,
            "TraceSeal p50={p50:.3} ms exceeds the local 180 ms smoke ceiling (backend={:?})",
            last.unwrap().backend
        );
        println!(
            "traceseal p50_ms={p50:.3} backend={}",
            last.unwrap().backend.as_str()
        );
    }
}
