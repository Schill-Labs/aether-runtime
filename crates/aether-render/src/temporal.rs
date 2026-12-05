use crate::pbr::{grown_capacity, INITIAL_INSTANCES};
use crate::{Camera, InstanceGpu, MeshInstance, RenderError};
use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use std::collections::{HashMap, HashSet};

pub(crate) fn disabled() -> RenderError {
    RenderError::Temporal("renderer was opened without temporal inputs".into())
}

/// Stable object identity across temporal frames. Do not reuse a removed ID for a new object.
#[derive(Clone, Copy, Debug)]
pub struct TemporalInstance {
    pub id: u64,
    pub mesh: MeshInstance,
}

/// Render inputs owned by this renderer, valid for the duration of the render callback.
pub struct TemporalFrame<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    /// RGBA16F scene-linear PBR radiance before tone mapping and screen-space post.
    pub color: &'a wgpu::Texture,
    /// Depth32Float, forward depth in [0, 1], with 1 at the clear/far plane.
    pub depth: &'a wgpu::Texture,
    /// RG16F previous minus current, unjittered, in render pixels. X right, Y down.
    pub motion_vectors: &'a wgpu::Texture,
    pub width: u32,
    pub height: u32,
    pub camera: Camera,
    /// Raster projection offset in render pixels. X right, Y down.
    pub jitter: [f32; 2],
    pub reset: bool,
}

type Model = [[f32; 4]; 4];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PriorInstance {
    model: Model,
    valid: f32,
}

pub(crate) const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub(crate) const MOTION_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;

pub(crate) struct TemporalGpu {
    pub color: wgpu::Texture,
    pub color_view: wgpu::TextureView,
    pub motion: wgpu::Texture,
    pub motion_view: wgpu::TextureView,
    pub prior_buffer: wgpu::Buffer,
    /// Instances `prior_buffer` holds; the ground's entry sits after them.
    capacity: u32,
    pub previous_view_proj: Option<Mat4>,
    pub jitter: [f32; 2],
    pub reset: bool,
    object_ids: Vec<u64>,
    pub(crate) models: HashMap<u64, Model>,
    prior: Vec<PriorInstance>,
}

impl TemporalGpu {
    fn ground_offset(capacity: u32) -> u64 {
        u64::from(capacity) * size_of::<PriorInstance>() as u64
    }

    fn create_prior(device: &wgpu::Device, capacity: u32) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-temporal-prior-instances"),
            size: Self::ground_offset(capacity) + size_of::<PriorInstance>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub fn new(device: &wgpu::Device, size: wgpu::Extent3d) -> Self {
        let texture = |label, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let color = texture("aether-temporal-hdr", HDR_FORMAT);
        let motion = texture("aether-temporal-motion", MOTION_FORMAT);
        Self {
            color_view: color.create_view(&Default::default()),
            motion_view: motion.create_view(&Default::default()),
            color,
            motion,
            prior_buffer: Self::create_prior(device, INITIAL_INSTANCES),
            capacity: INITIAL_INSTANCES,
            previous_view_proj: None,
            jitter: [0.0; 2],
            reset: true,
            object_ids: Vec::new(),
            models: HashMap::new(),
            prior: Vec::new(),
        }
    }

    pub fn set_ids(&mut self, instances: &[TemporalInstance]) -> Result<(), RenderError> {
        let mut ids = HashSet::with_capacity(instances.len());
        if instances.iter().any(|i| !ids.insert(i.id)) {
            return Err(RenderError::Temporal("duplicate object ID".into()));
        }
        self.object_ids.clear();
        self.object_ids.extend(instances.iter().map(|i| i.id));
        Ok(())
    }

    pub fn reset(&mut self) {
        self.previous_view_proj = None;
        self.models.clear();
    }

    /// Create a resized `TemporalGpu` at `size` while preserving tracked `object_ids`
    /// (with cleared history so the first post-resize frame resets cleanly).
    pub fn resized(&self, device: &wgpu::Device, size: wgpu::Extent3d) -> Self {
        let mut next = Self::new(device, size);
        next.object_ids = self.object_ids.clone();
        next
    }

    #[cfg(test)]
    pub(crate) fn object_ids(&self) -> &[u64] {
        &self.object_ids
    }

    pub fn set_ordered_ids(&mut self, count: usize) {
        self.object_ids.clear();
        self.object_ids.extend(0..count as u64);
        self.reset();
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        current: &[InstanceGpu],
        vp: Mat4,
    ) {
        if current.len() as u32 > self.capacity {
            self.capacity = grown_capacity(current.len() as u32);
            self.prior_buffer = Self::create_prior(device, self.capacity);
        }
        self.reset = self.previous_view_proj.is_none();
        let ground = PriorInstance {
            model: Mat4::IDENTITY.to_cols_array_2d(),
            valid: if self.reset { 0.0 } else { 1.0 },
        };
        queue.write_buffer(
            &self.prior_buffer,
            Self::ground_offset(self.capacity),
            bytemuck::bytes_of(&ground),
        );

        self.prior.clear();
        self.prior
            .extend(current.iter().enumerate().map(|(index, instance)| {
                let previous = self
                    .object_ids
                    .get(index)
                    .and_then(|id| self.models.get(id));
                PriorInstance {
                    model: previous.copied().unwrap_or(instance.model),
                    valid: if previous.is_some() { 1.0 } else { 0.0 },
                }
            }));
        if !self.prior.is_empty() {
            queue.write_buffer(&self.prior_buffer, 0, bytemuck::cast_slice(&self.prior));
        }
        self.models.clear();
        self.models.extend(
            self.object_ids
                .iter()
                .copied()
                .zip(current.iter().map(|i| i.model)),
        );
        self.previous_view_proj = Some(vp);
    }

    pub fn ground(&self) -> wgpu::BufferSlice<'_> {
        self.prior_buffer.slice(Self::ground_offset(self.capacity)..)
    }
}

pub(crate) fn prior_instance_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![8 => Float32x4, 9 => Float32x4, 10 => Float32x4, 11 => Float32x4, 12 => Float32];
    wgpu::VertexBufferLayout {
        array_stride: size_of::<PriorInstance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &ATTRIBUTES,
    }
}
