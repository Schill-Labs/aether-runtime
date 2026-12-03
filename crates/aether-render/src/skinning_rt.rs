//! Live GPU skeletal skinning + 52 ARKit blendshapes compute pipeline.
//!
//! Packs per-vertex sparse morph target deltas into a Compressed Sparse Row (CSR)
//! representation, executes `@workgroup_size(64, 1, 1)` compute skinning + morph
//! accumulation on GPU, and writes tightly packed 48-byte `DrawVertex` (`12 * f32`)
//! directly into `VERTEX | STORAGE | COPY_SRC | BLAS_INPUT` buffers with zero
//! per-frame CPU vertex staging.

use crate::pbr::{DrawVertex, Vertex};
use crate::RenderError;
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

pub const MAX_ARKIT_MORPHS: usize = 52;
pub const MAX_SKINNING_BONES: usize = 256;
const DRAW_VERTEX_STRIDE_BYTES: u64 = std::mem::size_of::<DrawVertex>() as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SkinnedMeshHandle(pub u32);

/// Sparse morph delta targeting a single vertex on one of the 52 ARKit blendshape channels (`0..52`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MorphTargetDelta {
    pub channel: u16,
    pub vertex_index: u32,
    pub pos_delta: [f32; 3],
    pub normal_delta: [f32; 3],
}

/// Static bind-pose mesh registration descriptor for GPU skeletal skinning + 52 ARKit morphs.
#[derive(Clone, Debug)]
pub struct SkinnedMeshDesc {
    pub entity_id: u64,
    /// Optional target draw index in `Renderer::set_indexed_meshes` (legacy path),
    /// or `None` to bind to `entity_id` in `RenderSceneSnapshot` / standalone skinned RT.
    pub indexed_draw_index: Option<usize>,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub tangents: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    /// 4 bone joint indices per vertex (unused joints must have weight `0.0`).
    pub joints: Vec<[u16; 4]>,
    /// 4 bone weights per vertex.
    pub weights: Vec<[f32; 4]>,
    /// Sparse morph deltas across up to 52 ARKit channels.
    pub morph_deltas: Vec<MorphTargetDelta>,
}

/// Per-frame GPU skinning & 52 ARKit blendshape weights upload.
#[derive(Clone, Debug, PartialEq)]
pub struct SkinningUpload {
    pub entity_id: u64,
    pub bones: Vec<[[f32; 4]; 4]>,
    pub morph_weights: [f32; MAX_ARKIT_MORPHS],
}

/// Telemetry for GPU skeletal skinning & dynamic BLAS refit.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SkinningStats {
    pub active_skinned_meshes: u32,
    pub skinned_vertices: u32,
    pub skinning_dispatches: u64,
    pub blas_refit_count: u64,
    pub blas_refit_ms: f64,
    pub gpu_skin_ms: f64,
    pub vram_bytes: u64,
    pub skipped: bool,
    pub cpu_vertex_staging_bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkinParamsGpu {
    vertex_count: u32,
    bone_count: u32,
    _pad0: u32,
    _pad1: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BaseSkinnedVertexGpu {
    pos_uvx: [f32; 4],
    nrm_uvy: [f32; 4],
    tangent: [f32; 4],
    joints: [u32; 4],
    weights: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub(crate) struct MorphDeltaGpu {
    pub pos_channel: [f32; 4],
    pub nrm_pad: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MorphWeightsUniformGpu {
    weights: [[f32; 4]; 13],
    _pad: [u32; 12],
}

impl MorphWeightsUniformGpu {
    fn from_weights(w: &[f32; MAX_ARKIT_MORPHS]) -> Self {
        let mut out = [[0.0f32; 4]; 13];
        for (chunk_idx, chunk) in w.as_chunks::<4>().0.iter().enumerate() {
            out[chunk_idx] = *chunk;
        }
        Self {
            weights: out,
            _pad: [0; 12],
        }
    }

    fn from_sanitized_weights(w: &[f32; MAX_ARKIT_MORPHS]) -> Self {
        let mut out = [[0.0f32; 4]; 13];
        let mut i = 0usize;
        while i < 52 {
            let dst = &mut out[i >> 2];
            let a = w[i];
            let b = w[i + 1];
            let c = w[i + 2];
            let d = w[i + 3];
            dst[0] = if a.is_finite() { a.clamp(0.0, 1.0) } else { 0.0 };
            dst[1] = if b.is_finite() { b.clamp(0.0, 1.0) } else { 0.0 };
            dst[2] = if c.is_finite() { c.clamp(0.0, 1.0) } else { 0.0 };
            dst[3] = if d.is_finite() { d.clamp(0.0, 1.0) } else { 0.0 };
            i += 4;
        }
        Self {
            weights: out,
            _pad: [0; 12],
        }
    }
}

pub(crate) fn validate_skinned_mesh_desc(desc: &SkinnedMeshDesc) -> Result<(), RenderError> {
    let n = desc.positions.len();
    if n == 0 {
        return Err(RenderError::Geometry(
            "skinned mesh positions must not be empty",
        ));
    }
    if desc.normals.len() != n
        || desc.uvs.len() != n
        || desc.tangents.len() != n
        || desc.joints.len() != n
        || desc.weights.len() != n
    {
        return Err(RenderError::Geometry(
            "skinned mesh vertex attribute lengths must match positions",
        ));
    }
    if desc.indices.is_empty() || !desc.indices.len().is_multiple_of(3) {
        return Err(RenderError::Geometry(
            "skinned mesh indices must be a non-empty multiple of 3",
        ));
    }
    if desc.indices.iter().any(|&idx| (idx as usize) >= n) {
        return Err(RenderError::Geometry(
            "skinned mesh index out of vertex bounds",
        ));
    }
    for delta in &desc.morph_deltas {
        if usize::from(delta.channel) >= MAX_ARKIT_MORPHS {
            return Err(RenderError::Geometry(
                "ARKit morph target channel must be < 52",
            ));
        }
        if (delta.vertex_index as usize) >= n {
            return Err(RenderError::Geometry(
                "morph target vertex_index out of bounds",
            ));
        }
    }
    Ok(())
}

pub(crate) fn validate_skinning_upload(bones: &[[[f32; 4]; 4]]) -> Result<(), RenderError> {
    if bones.len() > MAX_SKINNING_BONES {
        return Err(RenderError::Geometry(
            "skinning bone count exceeds MAX_SKINNING_BONES (256)",
        ));
    }
    Ok(())
}

pub(crate) fn sanitize_morph_weights(weights: &[f32; MAX_ARKIT_MORPHS]) -> [f32; MAX_ARKIT_MORPHS] {
    let mut out = [0.0f32; MAX_ARKIT_MORPHS];
    for (dst, &src) in out.iter_mut().zip(weights.iter()) {
        *dst = if src.is_finite() {
            src.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }
    out
}

pub(crate) fn sanitize_bones(bones: &[[[f32; 4]; 4]]) -> Vec<[[f32; 4]; 4]> {
    bones
        .iter()
        .map(|m| {
            let mut out = [[0.0f32; 4]; 4];
            for c in 0..4 {
                for r in 0..4 {
                    let v = m[c][r];
                    out[c][r] = if v.is_finite() { v } else { 0.0 };
                }
            }
            out
        })
        .collect()
}

pub(crate) fn pack_csr_morphs(
    vertex_count: usize,
    deltas: &[MorphTargetDelta],
) -> (Vec<[u32; 2]>, Vec<MorphDeltaGpu>) {
    let mut counts = vec![0u32; vertex_count];
    for d in deltas {
        if (d.vertex_index as usize) < vertex_count {
            counts[d.vertex_index as usize] += 1;
        }
    }

    let mut ranges = vec![[0u32; 2]; vertex_count];
    let mut cursor = 0u32;
    for (i, &c) in counts.iter().enumerate() {
        ranges[i] = [cursor, c];
        cursor += c;
    }

    let total = cursor as usize;
    if total == 0 {
        return (ranges, vec![MorphDeltaGpu::default()]);
    }

    let mut offsets = vec![0u32; vertex_count];
    let mut packed = vec![MorphDeltaGpu::default(); total];
    for d in deltas {
        let vi = d.vertex_index as usize;
        if vi >= vertex_count {
            continue;
        }
        let slot = (ranges[vi][0] + offsets[vi]) as usize;
        offsets[vi] += 1;
        packed[slot] = MorphDeltaGpu {
            pos_channel: [
                d.pos_delta[0],
                d.pos_delta[1],
                d.pos_delta[2],
                f32::from_bits(u32::from(d.channel)),
            ],
            nrm_pad: [d.normal_delta[0], d.normal_delta[1], d.normal_delta[2], 0.0],
        };
    }
    (ranges, packed)
}

#[cfg(test)]
pub(crate) fn compute_skinning_cpu_reference(
    desc: &SkinnedMeshDesc,
    bones: &[[[f32; 4]; 4]],
    morph_weights: &[f32; MAX_ARKIT_MORPHS],
) -> Vec<DrawVertex> {
    let weights_clamped = sanitize_morph_weights(morph_weights);
    let bones_clean = sanitize_bones(bones);
    let (ranges, packed) = pack_csr_morphs(desc.positions.len(), &desc.morph_deltas);

    let mut out = Vec::with_capacity(desc.positions.len());
    for (vid, &[start, count]) in ranges.iter().enumerate() {
        let mut p = glam::Vec3::from_array(desc.positions[vid]);
        let mut n = glam::Vec3::from_array(desc.normals[vid]);
        let t = glam::Vec4::from_array(desc.tangents[vid]);
        for delta in &packed[start as usize..(start + count) as usize] {
            let ch = delta.pos_channel[3].to_bits() as usize;
            let w = weights_clamped[ch];
            if w > 1.0e-6 {
                p += glam::Vec3::new(
                    delta.pos_channel[0],
                    delta.pos_channel[1],
                    delta.pos_channel[2],
                ) * w;
                n += glam::Vec3::new(delta.nrm_pad[0], delta.nrm_pad[1], delta.nrm_pad[2]) * w;
            }
        }
        if n.length_squared() > 1.0e-12 {
            n = n.normalize();
        }

        let j = desc.joints[vid];
        let bw = desc.weights[vid];
        let mut skin_mat = glam::Mat4::ZERO;
        let mut w_sum = 0.0f32;
        if !bones_clean.is_empty() {
            for k in 0..4 {
                let wk = if bw[k].is_finite() { bw[k] } else { 0.0 };
                let ji = usize::from(j[k]);
                if wk > 0.0 && ji < bones_clean.len() {
                    skin_mat += glam::Mat4::from_cols_array_2d(&bones_clean[ji]) * wk;
                    w_sum += wk;
                }
            }
        }
        if w_sum <= 1.0e-6 {
            skin_mat = glam::Mat4::IDENTITY;
        }

        let skinned_p = skin_mat.transform_point3(p);
        let c0 = skin_mat.x_axis.truncate();
        let c1 = skin_mat.y_axis.truncate();
        let c2 = skin_mat.z_axis.truncate();
        let cof0 = c1.cross(c2);
        let cof1 = c2.cross(c0);
        let cof2 = c0.cross(c1);
        let det = c0.dot(cof0);
        let mut cof = glam::Mat3::from_cols(cof0, cof1, cof2);
        if det < 0.0 {
            cof = -cof;
        }
        let skinned_n_raw = cof * n;
        let skinned_n = if skinned_n_raw.length_squared() > 1.0e-12 {
            skinned_n_raw.normalize()
        } else {
            glam::Vec3::Y
        };

        let t_xyz = t.truncate();
        let skinned_t_raw = glam::Mat3::from_cols(c0, c1, c2) * t_xyz;
        let skinned_t = if t_xyz.length_squared() <= 1.0e-12 {
            glam::Vec3::ZERO
        } else if skinned_t_raw.length_squared() > 1.0e-12 {
            skinned_t_raw.normalize()
        } else {
            glam::Vec3::X
        };

        out.push(DrawVertex {
            vertex: Vertex {
                position: skinned_p.to_array(),
                normal: skinned_n.to_array(),
            },
            uv: desc.uvs[vid],
            tangent: [skinned_t.x, skinned_t.y, skinned_t.z, t.w],
        });
    }
    out
}

fn identity_bones_padded() -> Vec<[[f32; 4]; 4]> {
    vec![glam::Mat4::IDENTITY.to_cols_array_2d(); MAX_SKINNING_BONES]
}

fn build_bind_pose_draw_vertices(desc: &SkinnedMeshDesc) -> Vec<DrawVertex> {
    (0..desc.positions.len())
        .map(|i| DrawVertex {
            vertex: Vertex {
                position: desc.positions[i],
                normal: desc.normals[i],
            },
            uv: desc.uvs[i],
            tangent: desc.tangents[i],
        })
        .collect()
}

/// CPU validation & telemetry mirror used when `Renderer` runs on `RenderBackend::Stub`.
#[derive(Default)]
pub(crate) struct SkinningCpuMirror {
    next_handle: u32,
    entries: HashMap<u64, (SkinnedMeshHandle, u32, Option<usize>, u64)>,
    stats: SkinningStats,
}

impl SkinningCpuMirror {
    pub fn register(&mut self, desc: &SkinnedMeshDesc) -> Result<SkinnedMeshHandle, RenderError> {
        validate_skinned_mesh_desc(desc)?;
        self.next_handle = self.next_handle.wrapping_add(1).max(1);
        let handle = SkinnedMeshHandle(self.next_handle);
        let n = desc.positions.len() as u32;
        let delta_bytes = (desc.morph_deltas.len().max(1) * std::mem::size_of::<MorphDeltaGpu>()) as u64;
        let vram = u64::from(n)
            * (std::mem::size_of::<BaseSkinnedVertexGpu>() as u64
                + 8
                + DRAW_VERTEX_STRIDE_BYTES)
            + delta_bytes
            + (desc.indices.len() * 4) as u64
            + (MAX_SKINNING_BONES * 64) as u64
            + 256;
        self.entries
            .insert(desc.entity_id, (handle, n, desc.indexed_draw_index, vram));
        self.refresh_summary();
        Ok(handle)
    }

    pub fn unregister(&mut self, entity_id: u64) -> bool {
        let removed = self.entries.remove(&entity_id).is_some();
        if removed {
            self.refresh_summary();
        }
        removed
    }

    pub fn upload(&mut self, upload: &SkinningUpload) -> Result<SkinningStats, RenderError> {
        if !self.entries.contains_key(&upload.entity_id) {
            return Err(RenderError::Geometry("unknown skinned entity_id"));
        }
        validate_skinning_upload(&upload.bones)?;
        let _ = sanitize_morph_weights(&upload.morph_weights);
        let _ = sanitize_bones(&upload.bones);
        self.stats.skinning_dispatches += 1;
        self.stats.skipped = true;
        self.stats.cpu_vertex_staging_bytes = 0;
        Ok(self.stats)
    }

    pub fn stats(&self) -> SkinningStats {
        self.stats
    }

    fn refresh_summary(&mut self) {
        self.stats.active_skinned_meshes = self.entries.len() as u32;
        self.stats.skinned_vertices = self.entries.values().map(|v| v.1).sum();
        self.stats.vram_bytes = self.entries.values().map(|v| v.3).sum();
    }
}

pub(crate) struct SkinnedMeshGpu {
    pub _handle: SkinnedMeshHandle,
    pub entity_id: u64,
    pub indexed_draw_index: Option<usize>,
    pub vertex_count: u32,
    pub index_count: u32,
    params_buf: wgpu::Buffer,
    _base_verts_buf: wgpu::Buffer,
    _morph_ranges_buf: wgpu::Buffer,
    _morph_deltas_buf: wgpu::Buffer,
    bones_buf: wgpu::Buffer,
    morph_weights_buf: wgpu::Buffer,
    pub deformed_vertex_buf: wgpu::Buffer,
    pub index_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    pub vram_bytes: u64,
    pub copy_pending: bool,
    last_bone_count: u32,
}

pub(crate) struct SkinningRtGpu {
    pipeline: wgpu::ComputePipeline,
    bgl: wgpu::BindGroupLayout,
    next_handle: u32,
    entries: HashMap<u64, SkinnedMeshGpu>,
    stats: SkinningStats,
}

impl SkinningRtGpu {
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-skinning-morph-cs"),
            source: wgpu::ShaderSource::Wgsl(SKINNING_MORPH_WGSL.into()),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-skinning-bgl"),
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
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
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
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-skinning-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-skinning-pipeline"),
            layout: Some(&pl),
            module: &shader,
            entry_point: Some("cs_skin_morph"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            pipeline,
            bgl,
            next_handle: 0,
            entries: HashMap::new(),
            stats: SkinningStats::default(),
        }
    }

    pub fn register(
        &mut self,
        device: &wgpu::Device,
        desc: &SkinnedMeshDesc,
        ray_shadows_enabled: bool,
    ) -> Result<SkinnedMeshHandle, RenderError> {
        validate_skinned_mesh_desc(desc)?;
        self.next_handle = self.next_handle.wrapping_add(1).max(1);
        let handle = SkinnedMeshHandle(self.next_handle);
        let vertex_count = desc.positions.len() as u32;
        let index_count = desc.indices.len() as u32;

        let base_verts: Vec<BaseSkinnedVertexGpu> = (0..desc.positions.len())
            .map(|i| BaseSkinnedVertexGpu {
                pos_uvx: [
                    desc.positions[i][0],
                    desc.positions[i][1],
                    desc.positions[i][2],
                    desc.uvs[i][0],
                ],
                nrm_uvy: [
                    desc.normals[i][0],
                    desc.normals[i][1],
                    desc.normals[i][2],
                    desc.uvs[i][1],
                ],
                tangent: desc.tangents[i],
                joints: [
                    u32::from(desc.joints[i][0]),
                    u32::from(desc.joints[i][1]),
                    u32::from(desc.joints[i][2]),
                    u32::from(desc.joints[i][3]),
                ],
                weights: desc.weights[i],
            })
            .collect();

        let (ranges, deltas) = pack_csr_morphs(desc.positions.len(), &desc.morph_deltas);
        let init_bones = identity_bones_padded();
        let init_weights = MorphWeightsUniformGpu::from_weights(&[0.0; MAX_ARKIT_MORPHS]);
        let init_params = SkinParamsGpu {
            vertex_count,
            bone_count: 0,
            _pad0: 0,
            _pad1: 0,
        };
        let bind_pose_verts = build_bind_pose_draw_vertices(desc);
        let blas_usage = if ray_shadows_enabled {
            wgpu::BufferUsages::BLAS_INPUT
        } else {
            wgpu::BufferUsages::empty()
        };

        let params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-skin-params"),
            contents: bytes_of(&init_params),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let base_verts_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-skin-base-verts"),
            contents: cast_slice(&base_verts),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let morph_ranges_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-skin-morph-ranges"),
            contents: cast_slice(&ranges),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let morph_deltas_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-skin-morph-deltas"),
            contents: cast_slice(&deltas),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let bones_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-skin-bones"),
            contents: cast_slice(&init_bones),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let morph_weights_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-skin-morph-weights"),
            contents: bytes_of(&init_weights),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let deformed_vertex_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-skin-deformed-verts"),
            contents: cast_slice(&bind_pose_verts),
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST
                | blas_usage,
        });
        let index_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-skin-indices"),
            contents: cast_slice(&desc.indices),
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST | blas_usage,
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-skin-bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: base_verts_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: morph_ranges_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: morph_deltas_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: bones_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: morph_weights_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: deformed_vertex_buf.as_entire_binding(),
                },
            ],
        });

        let vram_bytes = params_buf.size()
            + base_verts_buf.size()
            + morph_ranges_buf.size()
            + morph_deltas_buf.size()
            + bones_buf.size()
            + morph_weights_buf.size()
            + deformed_vertex_buf.size()
            + index_buf.size();

        self.entries.insert(
            desc.entity_id,
            SkinnedMeshGpu {
                _handle: handle,
                entity_id: desc.entity_id,
                indexed_draw_index: desc.indexed_draw_index,
                vertex_count,
                index_count,
                params_buf,
                _base_verts_buf: base_verts_buf,
                _morph_ranges_buf: morph_ranges_buf,
                _morph_deltas_buf: morph_deltas_buf,
                bones_buf,
                morph_weights_buf,
                deformed_vertex_buf,
                index_buf,
                bind_group,
                vram_bytes,
                copy_pending: false,
                last_bone_count: 0,
            },
        );
        self.refresh_summary();
        Ok(handle)
    }

    pub fn unregister(&mut self, entity_id: u64) -> bool {
        let removed = self.entries.remove(&entity_id).is_some();
        if removed {
            self.refresh_summary();
        }
        removed
    }

    pub fn get(&self, entity_id: u64) -> Option<&SkinnedMeshGpu> {
        self.entries.get(&entity_id)
    }

    pub fn entries(&self) -> &HashMap<u64, SkinnedMeshGpu> {
        &self.entries
    }

    pub fn has_indexed_bindings(&self) -> bool {
        self.entries
            .values()
            .any(|e| e.indexed_draw_index.is_some())
    }

    pub fn is_indexed_draw_skinned(&self, draw_index: usize) -> bool {
        self.entries
            .values()
            .any(|e| e.indexed_draw_index == Some(draw_index))
    }

    pub fn indexed_draw_indices(&self) -> Vec<usize> {
        self.entries
            .values()
            .filter_map(|e| e.indexed_draw_index)
            .collect()
    }

    pub fn mark_all_copy_pending(&mut self) {
        for entry in self.entries.values_mut() {
            entry.copy_pending = true;
        }
    }

    pub fn dispatch_upload(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        upload: &SkinningUpload,
    ) -> Result<(), RenderError> {
        validate_skinning_upload(&upload.bones)?;
        let entry = self
            .entries
            .get_mut(&upload.entity_id)
            .ok_or(RenderError::Geometry("unknown skinned entity_id"))?;

        let t0 = std::time::Instant::now();
        let bone_count = upload.bones.len() as u32;
        if entry.last_bone_count != bone_count {
            let params = SkinParamsGpu {
                vertex_count: entry.vertex_count,
                bone_count,
                _pad0: 0,
                _pad1: 0,
            };
            queue.write_buffer(&entry.params_buf, 0, bytes_of(&params));
            entry.last_bone_count = bone_count;
        }
        if !upload.bones.is_empty() {
            let floats: &[f32] = cast_slice(&upload.bones);
            let mut all_bones_finite = true;
            for &v in floats {
                all_bones_finite &= v.is_finite();
            }
            if all_bones_finite {
                queue.write_buffer(&entry.bones_buf, 0, cast_slice(&upload.bones));
            } else {
                let clean_bones = sanitize_bones(&upload.bones);
                queue.write_buffer(&entry.bones_buf, 0, cast_slice(&clean_bones));
            }
        }
        let weights_u = MorphWeightsUniformGpu::from_sanitized_weights(&upload.morph_weights);
        queue.write_buffer(&entry.morph_weights_buf, 0, bytes_of(&weights_u));

        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-skinning-morph-pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &entry.bind_group, &[]);
            pass.dispatch_workgroups(entry.vertex_count.div_ceil(64), 1, 1);
        }

        entry.copy_pending = true;
        self.stats.skinning_dispatches += 1;
        self.stats.skipped = false;
        self.stats.cpu_vertex_staging_bytes = 0;
        self.stats.gpu_skin_ms = t0.elapsed().as_secs_f64() * 1000.0;
        Ok(())
    }

    /// Encode GPU-to-GPU copies from deformed `DrawVertex` buffers into either
    /// `BindlessSceneGpu::vertex_buf` or `IndexedGeometry::vertices` (zero CPU staging).
    pub fn flush_pending_copies(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        snapshot_active: bool,
        bindless: Option<&crate::bindless::BindlessSceneGpu>,
        indexed: Option<&crate::IndexedGeometry>,
    ) {
        for entry in self.entries.values_mut() {
            if !entry.copy_pending {
                continue;
            }
            let src_bytes = u64::from(entry.vertex_count) * DRAW_VERTEX_STRIDE_BYTES;
            if snapshot_active {
                if let Some(b) = bindless {
                    let dst_buf = b.vertex_buf();
                    let mut copied = false;
                    for draw in b.draws() {
                        if draw.entity_id == entry.entity_id && draw.base_vertex >= 0 {
                            let dst_off = (draw.base_vertex as u64) * DRAW_VERTEX_STRIDE_BYTES;
                            if dst_off + src_bytes <= dst_buf.size() {
                                encoder.copy_buffer_to_buffer(
                                    &entry.deformed_vertex_buf,
                                    0,
                                    dst_buf,
                                    dst_off,
                                    src_bytes,
                                );
                                copied = true;
                            }
                        }
                    }
                    if copied {
                        entry.copy_pending = false;
                    }
                }
            } else if let (Some(draw_idx), Some(idx_geom)) = (entry.indexed_draw_index, indexed) {
                if let Some(draw) = idx_geom.draws.get(draw_idx) {
                    let draw_verts = draw.vertices.end.saturating_sub(draw.vertices.start);
                    if draw_verts == entry.vertex_count {
                        let dst_off = u64::from(draw.vertices.start) * DRAW_VERTEX_STRIDE_BYTES;
                        if dst_off + src_bytes <= idx_geom.vertices.size() {
                            encoder.copy_buffer_to_buffer(
                                &entry.deformed_vertex_buf,
                                0,
                                &idx_geom.vertices,
                                dst_off,
                                src_bytes,
                            );
                            entry.copy_pending = false;
                        }
                    }
                }
            }
        }
    }

    pub fn record_blas_refit(&mut self, count: u64, refit_ms: f64) {
        self.stats.blas_refit_count += count;
        self.stats.blas_refit_ms = refit_ms;
    }

    pub fn stats(&self) -> SkinningStats {
        self.stats
    }

    pub fn tracked_vram_bytes(&self) -> u64 {
        self.stats.vram_bytes
    }

    fn refresh_summary(&mut self) {
        self.stats.active_skinned_meshes = self.entries.len() as u32;
        self.stats.skinned_vertices = self.entries.values().map(|e| e.vertex_count).sum();
        self.stats.vram_bytes = self.entries.values().map(|e| e.vram_bytes).sum();
    }

    #[cfg(test)]
    pub fn read_deformed_vertices(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        entity_id: u64,
    ) -> Option<Vec<[f32; 12]>> {
        let entry = self.entries.get(&entity_id)?;
        let size = entry.deformed_vertex_buf.size();
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-skin-test-readback"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-skin-test-readback-enc"),
        });
        encoder.copy_buffer_to_buffer(&entry.deformed_vertex_buf, 0, &staging, 0, size);
        queue.submit([encoder.finish()]);

        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        rx.recv().ok()?.ok()?;
        let mapped = slice.get_mapped_range().ok()?;
        let floats: &[f32] = cast_slice(&mapped);
        let mut out = Vec::with_capacity(entry.vertex_count as usize);
        for chunk in floats.chunks_exact(12) {
            let mut v = [0.0f32; 12];
            v.copy_from_slice(chunk);
            out.push(v);
        }
        drop(mapped);
        staging.unmap();
        Some(out)
    }
}

const SKINNING_MORPH_WGSL: &str = r#"
struct SkinParams {
    vertex_count: u32,
    bone_count: u32,
    _pad0: u32,
    _pad1: u32,
};

struct BaseSkinnedVertex {
    pos_uvx: vec4<f32>,
    nrm_uvy: vec4<f32>,
    tangent: vec4<f32>,
    joints: vec4<u32>,
    weights: vec4<f32>,
};

struct MorphDelta {
    pos_channel: vec4<f32>,
    nrm_pad: vec4<f32>,
};

@group(0) @binding(0) var<uniform> params: SkinParams;
@group(0) @binding(1) var<storage, read> base_verts: array<BaseSkinnedVertex>;
@group(0) @binding(2) var<storage, read> morph_ranges: array<vec2<u32>>;
@group(0) @binding(3) var<storage, read> morph_deltas: array<MorphDelta>;
@group(0) @binding(4) var<storage, read> bone_matrices: array<mat4x4<f32>>;
@group(0) @binding(5) var<uniform> morph_weights: array<vec4<f32>, 13>;
@group(0) @binding(6) var<storage, read_write> out_draw_verts: array<f32>;

fn read_morph_weight(channel: u32) -> f32 {
    if channel >= 52u {
        return 0.0;
    }
    let pack = morph_weights[channel >> 2u];
    let lane = channel & 3u;
    var w = pack.x;
    if lane == 1u {
        w = pack.y;
    } else if lane == 2u {
        w = pack.z;
    } else if lane == 3u {
        w = pack.w;
    }
    return clamp(w, 0.0, 1.0);
}

@compute @workgroup_size(64, 1, 1)
fn cs_skin_morph(@builtin(global_invocation_id) gid: vec3<u32>) {
    let vid = gid.x;
    if vid >= params.vertex_count {
        return;
    }

    let base = base_verts[vid];
    var p = base.pos_uvx.xyz;
    var n = base.nrm_uvy.xyz;
    let t = base.tangent;

    let range = morph_ranges[vid];
    let start = range.x;
    let end = start + range.y;
    for (var k = start; k < end; k = k + 1u) {
        let delta = morph_deltas[k];
        let ch = bitcast<u32>(delta.pos_channel.w);
        let w = read_morph_weight(ch);
        if w > 1.0e-6 {
            p = p + delta.pos_channel.xyz * w;
            n = n + delta.nrm_pad.xyz * w;
        }
    }
    if dot(n, n) > 1.0e-12 {
        n = normalize(n);
    }

    var skin_mat = mat4x4<f32>(
        vec4<f32>(0.0, 0.0, 0.0, 0.0),
        vec4<f32>(0.0, 0.0, 0.0, 0.0),
        vec4<f32>(0.0, 0.0, 0.0, 0.0),
        vec4<f32>(0.0, 0.0, 0.0, 0.0),
    );
    var w_sum = 0.0;
    if params.bone_count > 0u {
        for (var b = 0u; b < 4u; b = b + 1u) {
            let bw = base.weights[b];
            let bi = base.joints[b];
            if bw > 0.0 && bi < params.bone_count {
                skin_mat = skin_mat + bone_matrices[bi] * bw;
                w_sum = w_sum + bw;
            }
        }
    }
    if w_sum <= 1.0e-6 {
        skin_mat = mat4x4<f32>(
            vec4<f32>(1.0, 0.0, 0.0, 0.0),
            vec4<f32>(0.0, 1.0, 0.0, 0.0),
            vec4<f32>(0.0, 0.0, 1.0, 0.0),
            vec4<f32>(0.0, 0.0, 0.0, 1.0),
        );
    }

    let skinned_p = (skin_mat * vec4<f32>(p, 1.0)).xyz;
    let c0 = skin_mat[0].xyz;
    let c1 = skin_mat[1].xyz;
    let c2 = skin_mat[2].xyz;
    let cof0 = cross(c1, c2);
    let cof1 = cross(c2, c0);
    let cof2 = cross(c0, c1);
    let det = dot(c0, cof0);
    let cof = mat3x3<f32>(cof0, cof1, cof2);
    var skinned_n_raw = cof * n;
    if det < 0.0 {
        skinned_n_raw = -skinned_n_raw;
    }
    let skinned_n = select(
        vec3<f32>(0.0, 1.0, 0.0),
        normalize(skinned_n_raw),
        dot(skinned_n_raw, skinned_n_raw) > 1.0e-12
    );

    let m3 = mat3x3<f32>(c0, c1, c2);
    let t_xyz = t.xyz;
    let skinned_t_raw = m3 * t_xyz;
    var skinned_t = vec3<f32>(0.0, 0.0, 0.0);
    if dot(t_xyz, t_xyz) > 1.0e-12 {
        skinned_t = select(
            vec3<f32>(1.0, 0.0, 0.0),
            normalize(skinned_t_raw),
            dot(skinned_t_raw, skinned_t_raw) > 1.0e-12
        );
    }

    let out_base = vid * 12u;
    out_draw_verts[out_base + 0u] = skinned_p.x;
    out_draw_verts[out_base + 1u] = skinned_p.y;
    out_draw_verts[out_base + 2u] = skinned_p.z;
    out_draw_verts[out_base + 3u] = skinned_n.x;
    out_draw_verts[out_base + 4u] = skinned_n.y;
    out_draw_verts[out_base + 5u] = skinned_n.z;
    out_draw_verts[out_base + 6u] = base.pos_uvx.w;
    out_draw_verts[out_base + 7u] = base.nrm_uvy.w;
    out_draw_verts[out_base + 8u] = skinned_t.x;
    out_draw_verts[out_base + 9u] = skinned_t.y;
    out_draw_verts[out_base + 10u] = skinned_t.z;
    out_draw_verts[out_base + 11u] = t.w;
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_quad_desc() -> SkinnedMeshDesc {
        SkinnedMeshDesc {
            entity_id: 77,
            indexed_draw_index: None,
            positions: vec![
                [-0.5, 0.0, 0.0],
                [0.5, 0.0, 0.0],
                [0.5, 1.0, 0.0],
                [-0.5, 1.0, 0.0],
            ],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            joints: vec![[0, 1, 0, 0]; 4],
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 4],
            morph_deltas: vec![
                MorphTargetDelta {
                    channel: 0,
                    vertex_index: 2,
                    pos_delta: [0.0, 0.25, 0.0],
                    normal_delta: [0.0, 0.1, 0.0],
                },
                MorphTargetDelta {
                    channel: 51,
                    vertex_index: 2,
                    pos_delta: [0.1, 0.0, 0.2],
                    normal_delta: [0.0, 0.0, 0.0],
                },
                MorphTargetDelta {
                    channel: 24,
                    vertex_index: 3,
                    pos_delta: [0.0, -0.1, 0.0],
                    normal_delta: [0.0, 0.0, 0.0],
                },
            ],
        }
    }

    #[test]
    fn skinning_desc_validation_rejects_bad_lengths_and_oob_channels() {
        let mut bad_normals = sample_quad_desc();
        bad_normals.normals.pop();
        assert!(validate_skinned_mesh_desc(&bad_normals).is_err());

        let mut bad_channel = sample_quad_desc();
        bad_channel.morph_deltas[0].channel = 52;
        assert!(validate_skinned_mesh_desc(&bad_channel).is_err());

        let mut bad_vidx = sample_quad_desc();
        bad_vidx.morph_deltas[0].vertex_index = 99;
        assert!(validate_skinned_mesh_desc(&bad_vidx).is_err());

        let mut bad_idx = sample_quad_desc();
        bad_idx.indices.push(0);
        assert!(validate_skinned_mesh_desc(&bad_idx).is_err());

        let too_many_bones = vec![glam::Mat4::IDENTITY.to_cols_array_2d(); MAX_SKINNING_BONES + 1];
        assert!(validate_skinning_upload(&too_many_bones).is_err());
    }

    #[test]
    fn skinning_csr_packing_and_morph_weight_clamping() {
        let desc = sample_quad_desc();
        let (ranges, packed) = pack_csr_morphs(desc.positions.len(), &desc.morph_deltas);
        assert_eq!(ranges, vec![[0, 0], [0, 0], [0, 2], [2, 1]]);
        assert_eq!(packed.len(), 3);
        assert_eq!(packed[0].pos_channel[3].to_bits(), 0);
        assert_eq!(packed[1].pos_channel[3].to_bits(), 51);
        assert_eq!(packed[2].pos_channel[3].to_bits(), 24);

        let mut raw_weights = [0.0f32; MAX_ARKIT_MORPHS];
        raw_weights[0] = 2.5;
        raw_weights[24] = -0.4;
        raw_weights[51] = f32::NAN;
        let clamped = sanitize_morph_weights(&raw_weights);
        assert_eq!(clamped[0], 1.0);
        assert_eq!(clamped[24], 0.0);
        assert_eq!(clamped[51], 0.0);
    }

    #[test]
    fn cpu_reference_handles_zero_scale_degenerate_bone_without_nan() {
        let desc = sample_quad_desc();
        let zero_scale = [[0.0f32; 4], [0.0; 4], [0.0; 4], [0.0, 0.0, 0.0, 1.0]];
        let verts = compute_skinning_cpu_reference(&desc, &[zero_scale], &[0.0; MAX_ARKIT_MORPHS]);
        for v in &verts {
            assert!(v.vertex.position.iter().all(|x| x.is_finite()));
            assert!(v.vertex.normal.iter().all(|x| x.is_finite()));
            assert_eq!(v.vertex.normal, [0.0, 1.0, 0.0]);
            assert!(v.tangent.iter().all(|x| x.is_finite()));
        }
    }
}
