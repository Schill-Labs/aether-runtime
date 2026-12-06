use crate::{
    bindless::BindlessSceneGpu,
    meshlet::{
        MeshletGpu, MeshletInstanceGpu, MicroMeshAssetVersion, MicroMeshGroupMeta,
        PreparedMicroMesh,
    },
    pbr::{DrawVertex, InstanceGpu},
    visbuffer::{VisIndexedMaterialSource, VisMaterialGpu},
    RenderEntityId, RenderMaterialDesc, RenderMeshAsset, RenderSceneSnapshot,
};
use bytemuck::{bytes_of, cast_slice, Pod};
use glam::Vec3;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};
use wgpu::BufferUsages as Usage;

/// Snapshot MicroMesh counters. Traffic and cook work are cumulative while the cache is enabled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnapshotMicroMeshStats {
    pub resident_assets: usize,
    /// Bytes occupied by unique resident vertices, indices and meshlet descriptors.
    pub geometry_bytes: u64,
    pub geometry_capacity_bytes: u64,
    pub instances: usize,
    /// Bytes allocated for cull transforms and per-instance job/material metadata.
    pub instance_capacity_bytes: u64,
    pub runtime_cooks: u64,
    pub runtime_cook_ns: u64,
    pub prepared_cache_hits: u64,
    pub geometry_upload_bytes: u64,
    /// Device-to-device copies when growing geometry buffers.
    pub geometry_copy_bytes: u64,
    pub instance_upload_bytes: u64,
}

struct Arena {
    buffer: wgpu::Buffer,
    stride: u64,
    end: u32,
    written_end: u64,
    free: Vec<Range<u32>>,
}

impl Arena {
    fn new(device: &wgpu::Device, label: &'static str, usage: Usage, stride: usize) -> Self {
        let stride = stride as u64;
        Self {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: stride,
                usage: usage | Usage::STORAGE | Usage::COPY_SRC | Usage::COPY_DST,
                mapped_at_creation: false,
            }),
            stride,
            end: 0,
            written_end: 0,
            free: Vec::new(),
        }
    }

    fn allocate(&mut self, length: usize, byte_limit: u64) -> Option<Range<u32>> {
        let length = u32::try_from(length).ok()?;
        if let Some(i) = self
            .free
            .iter()
            .position(|hole| hole.len() >= length as usize)
        {
            let start = self.free[i].start;
            self.free[i].start += length;
            if self.free[i].is_empty() {
                self.free.remove(i);
            }
            return Some(start..start + length);
        }
        let end = self.end.checked_add(length)?;
        if u64::from(end) * self.stride > byte_limit {
            return None;
        }
        let start = self.end;
        self.end = end;
        Some(start..end)
    }

    fn release(&mut self, mut span: Range<u32>) {
        let mut i = self.free.partition_point(|hole| hole.start < span.start);
        if i > 0 && self.free[i - 1].end == span.start {
            i -= 1;
            span.start = self.free.remove(i).start;
        }
        if self.free.get(i).is_some_and(|hole| hole.start == span.end) {
            span.end = self.free.remove(i).end;
        }
        if span.end == self.end {
            self.end = span.start;
        } else {
            self.free.insert(i, span);
        }
    }

    fn grow(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        byte_limit: u64,
    ) -> u64 {
        let needed = u64::from(self.end) * self.stride;
        if needed <= self.buffer.size() {
            return 0;
        }
        let capacity = needed.next_power_of_two().min(byte_limit);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-mm-geometry-arena"),
            size: capacity,
            usage: self.buffer.usage(),
            mapped_at_creation: false,
        });
        let copy_bytes = self.written_end;
        if copy_bytes != 0 {
            encoder.copy_buffer_to_buffer(&self.buffer, 0, &buffer, 0, copy_bytes);
        }
        self.buffer = buffer;
        copy_bytes
    }

    fn write(&mut self, queue: &wgpu::Queue, start: u32, bytes: &[u8]) {
        let offset = u64::from(start) * self.stride;
        queue.write_buffer(&self.buffer, offset, bytes);
        self.written_end = self.written_end.max(offset + bytes.len() as u64);
    }
}

struct ResidentAsset {
    spans: [Range<u32>; 3],
    lod0_triangles: u32,
    bytes: u64,
}

enum Asset {
    Invalid,
    Prepared(PreparedMicroMesh),
    Resident(ResidentAsset),
}

#[derive(Default)]
pub(crate) struct SnapshotFrame {
    pub ids: Vec<RenderEntityId>,
    pub raster_instances: Vec<InstanceGpu>,
    pub instances: Vec<MeshletInstanceGpu>,
    pub jobs: Vec<[u32; 4]>,
    pub groups: Vec<MicroMeshGroupMeta>,
    pub group_stride: u32,
    pub total_jobs: u32,
    pub lod0_triangles: u32,
}

pub(crate) struct SnapshotMicroMesh {
    assets: HashMap<MicroMeshAssetVersion, Asset>,
    arenas: [Arena; 3],
    members: Vec<RenderEntityId>,
    pub frame: SnapshotFrame,
    pub stats: SnapshotMicroMeshStats,
}

impl SnapshotMicroMesh {
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            assets: HashMap::new(),
            arenas: [
                Arena::new(
                    device,
                    "aether-mm-shared-vertices",
                    Usage::VERTEX,
                    size_of::<DrawVertex>(),
                ),
                Arena::new(
                    device,
                    "aether-mm-shared-indices",
                    Usage::INDEX,
                    size_of::<u32>(),
                ),
                Arena::new(
                    device,
                    "aether-mm-shared-meshlets",
                    Usage::empty(),
                    size_of::<MeshletGpu>(),
                ),
            ],
            members: Vec::new(),
            frame: SnapshotFrame::default(),
            stats: SnapshotMicroMeshStats {
                geometry_capacity_bytes: (size_of::<DrawVertex>()
                    + size_of::<u32>()
                    + size_of::<MeshletGpu>()) as u64,
                ..Default::default()
            },
        }
    }

    pub fn buffers(&self) -> [wgpu::Buffer; 3] {
        self.arenas.each_ref().map(|arena| arena.buffer.clone())
    }

    pub fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        snapshot: &RenderSceneSnapshot,
        bindless: Option<&BindlessSceneGpu>,
        prepared: &mut HashMap<MicroMeshAssetVersion, PreparedMicroMesh>,
        eligible: bool,
    ) -> Option<Vec<VisIndexedMaterialSource>> {
        let meshes: HashMap<_, _> = snapshot.meshes.iter().map(|m| (m.handle, m)).collect();
        self.assets.retain(|version, asset| {
            if meshes
                .get(&version.mesh)
                .is_some_and(|mesh| mesh.generation == version.generation)
            {
                return true;
            }
            if let Asset::Resident(asset) = asset {
                for (arena, span) in self.arenas.iter_mut().zip(&asset.spans) {
                    arena.release(span.clone());
                }
                self.stats.geometry_bytes -= asset.bytes;
                self.stats.resident_assets -= 1;
            }
            false
        });

        let mut frame = std::mem::take(&mut self.frame);
        frame.ids.clear();
        frame.raster_instances.clear();
        frame.instances.clear();
        frame.jobs.clear();
        frame.groups.clear();
        frame.total_jobs = 0;
        frame.lod0_triangles = 0;
        self.stats.instances = 0;
        if !eligible {
            self.frame = frame;
            return Some(Vec::new());
        }
        let visible: HashMap<_, _> = snapshot
            .entities
            .iter()
            .filter(|ent| ent.visible)
            .map(|ent| (ent.id, ent))
            .collect();
        sync_members(
            &mut self.members,
            &visible,
            snapshot.entities.iter().map(|ent| ent.id),
        );
        let materials: HashMap<_, _> = snapshot.materials.iter().map(|m| (m.handle, m)).collect();
        let mut sources = Vec::new();
        let mut material_slots = HashMap::new();
        let mut group_slots = HashMap::new();
        let mut group_jobs = Vec::<u32>::new();
        let limits = device.limits();
        let byte_limit = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size)
            & !3;
        for &id in &self.members {
            let ent = visible[&id];
            let Some(mesh) = meshes.get(&ent.mesh) else {
                continue;
            };
            let asset = get_asset(
                &mut self.assets,
                &mut self.arenas,
                &mut self.stats,
                device,
                queue,
                byte_limit,
                mesh,
                prepared,
            )?;
            let Asset::Resident(asset) = asset else {
                continue;
            };
            let mat = materials.get(&ent.material).copied();
            let double_sided = mat.is_some_and(|m| m.double_sided);
            let raw_cutoff = mat.map_or(0.0, |m| m.alpha_cutoff);
            let alpha_masked = raw_cutoff > 0.0
                && mat.is_some_and(|m| {
                    m.base_color_tex.is_some() || m.base_color_factor[3] < raw_cutoff
                });
            let alpha_blend = mat.is_some_and(|m| m.alpha_blend);
            let group = *group_slots
                .entry((double_sided, alpha_masked, alpha_blend))
                .or_insert_with(|| {
                    let slot = frame.groups.len() as u32;
                    frame.groups.push(MicroMeshGroupMeta {
                        material: None,
                        double_sided,
                        alpha_masked,
                        alpha_blend,
                    });
                    group_jobs.push(0);
                    slot
                });
            let material_slot = *material_slots
                .entry(mat.map(|m| m.handle))
                .or_insert_with(|| {
                    let slot = sources.len() as u32;
                    sources.push(material_source(
                        mat,
                        bindless,
                        if alpha_masked { raw_cutoff } else { 0.0 },
                    ));
                    slot
                });
            let count = asset.spans[2].end - asset.spans[2].start;
            frame.jobs.push([
                frame.total_jobs,
                asset.spans[2].start,
                material_slot,
                u32::from(double_sided),
            ]);
            frame.total_jobs = frame.total_jobs.checked_add(count)?;
            group_jobs[group as usize] += count;
            frame.lod0_triangles = frame.lod0_triangles.saturating_add(asset.lod0_triangles);
            frame.ids.push(id);

            let model = ent.transform;
            let base = mat.map_or([1.0; 4], |m| m.base_color_factor);
            let metal = mat.map_or(0.0, |m| m.metallic);
            let roughness = mat.map_or(0.5, |m| m.roughness);
            let emission = Vec3::from_array(mat.map_or([0.0; 3], |m| m.emissive_factor))
                + Vec3::from_array(mesh.emission);
            let scale = Vec3::from_slice(&model[0])
                .length()
                .max(Vec3::from_slice(&model[1]).length())
                .max(Vec3::from_slice(&model[2]).length())
                .max(1e-4);
            let albedo_metallic = [base[0], base[1], base[2], metal];
            frame.instances.push(MeshletInstanceGpu {
                model,
                albedo_metallic,
                roughness_scale: [roughness, scale, 1.0, group as f32],
            });
            frame.raster_instances.push(InstanceGpu {
                model,
                albedo_metallic,
                roughness_pad: [roughness, emission.x, emission.y, emission.z],
            });
        }

        if frame.ids.is_empty() {
            self.frame = frame;
            return Some(sources);
        }
        // Bound both Hi-Z dispatches and the Visibility Buffer's packed draw slot.
        if frame.total_jobs.div_ceil(64) > limits.max_compute_workgroups_per_dimension {
            return None;
        }
        let instance_capacity = frame.ids.len().checked_next_power_of_two()? as u64;
        if instance_capacity * size_of::<MeshletInstanceGpu>() as u64 > byte_limit {
            return None;
        }
        let stride = group_jobs.into_iter().max()?.checked_next_power_of_two()?;
        let indirect_slots = u64::from(stride) * frame.groups.len() as u64 * 2;
        if indirect_slots >= (1 << 25) || indirect_slots * 20 > byte_limit {
            return None;
        }
        frame.group_stride = stride;
        self.stats.instances = frame.ids.len();
        self.frame = frame;
        Some(sources)
    }
}

fn sync_members<T>(
    members: &mut Vec<RenderEntityId>,
    visible: &HashMap<RenderEntityId, T>,
    snapshot_order: impl Iterator<Item = RenderEntityId>,
) {
    let mut i = 0;
    while i < members.len() {
        if visible.contains_key(&members[i]) {
            i += 1;
        } else {
            members.swap_remove(i);
        }
    }
    let mut existing: HashSet<_> = members.iter().copied().collect();
    members.extend(snapshot_order.filter(|id| visible.contains_key(id) && existing.insert(*id)));
}

#[allow(clippy::too_many_arguments)]
fn get_asset<'a>(
    assets: &'a mut HashMap<MicroMeshAssetVersion, Asset>,
    arenas: &mut [Arena; 3],
    stats: &mut SnapshotMicroMeshStats,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    byte_limit: u64,
    mesh: &RenderMeshAsset,
    prepared: &mut HashMap<MicroMeshAssetVersion, PreparedMicroMesh>,
) -> Option<&'a Asset> {
    let version = MicroMeshAssetVersion {
        mesh: mesh.handle,
        generation: mesh.generation,
    };
    let asset = assets.entry(version).or_insert_with(|| {
        if let Some(prepared) = prepared.remove(&version) {
            stats.prepared_cache_hits += 1;
            return Asset::Prepared(prepared);
        }
        let started = std::time::Instant::now();
        let cooked = PreparedMicroMesh::cook(mesh);
        stats.runtime_cooks += 1;
        stats.runtime_cook_ns += started.elapsed().as_nanos() as u64;
        cooked.map_or(Asset::Invalid, Asset::Prepared)
    });
    if let Asset::Prepared(cooked) = asset {
        let lengths = [
            cooked.vertices.len(),
            cooked.indices.len(),
            cooked.meshlets.len(),
        ];
        let mut spans = std::array::from_fn(|_| 0..0);
        for (i, length) in lengths.into_iter().enumerate() {
            let Some(span) = arenas[i].allocate(length, byte_limit) else {
                for (arena, span) in arenas.iter_mut().zip(spans).take(i) {
                    arena.release(span);
                }
                return None;
            };
            spans[i] = span;
        }
        if arenas
            .iter()
            .any(|arena| u64::from(arena.end) * arena.stride > arena.buffer.size())
        {
            let mut encoder = device.create_command_encoder(&Default::default());
            let copied: u64 = arenas
                .iter_mut()
                .map(|arena| arena.grow(device, &mut encoder, byte_limit))
                .sum();
            if copied != 0 {
                queue.submit([encoder.finish()]);
                stats.geometry_copy_bytes += copied;
            }
        }
        // Queue writes are ordered after already submitted draws, so reused spans cannot
        // overwrite in-flight reads. wgpu retains replaced buffers for those submissions.
        for meshlet in &mut cooked.meshlets {
            meshlet.draw_info[0] += spans[1].start;
            meshlet.draw_info[2] += spans[0].start;
        }
        let payloads = [
            cast_slice(&cooked.vertices),
            cast_slice(&cooked.indices),
            cast_slice(&cooked.meshlets),
        ];
        for ((arena, span), bytes) in arenas.iter_mut().zip(&spans).zip(payloads) {
            arena.write(queue, span.start, bytes);
            stats.geometry_upload_bytes += bytes.len() as u64;
        }
        let bytes = payloads.iter().map(|bytes| bytes.len() as u64).sum::<u64>();
        stats.geometry_bytes += bytes;
        stats.geometry_capacity_bytes = arenas.iter().map(|arena| arena.buffer.size()).sum();
        stats.resident_assets += 1;
        *asset = Asset::Resident(ResidentAsset {
            spans,
            bytes,
            lod0_triangles: cooked.lod0_triangles,
        });
    }
    Some(asset)
}

fn material_source(
    mat: Option<&RenderMaterialDesc>,
    bindless: Option<&BindlessSceneGpu>,
    cutoff: f32,
) -> VisIndexedMaterialSource {
    let mat = mat.copied().unwrap_or_default();
    let extras = mat.extras;
    let base = mat.base_color_factor;
    let emissive = mat.emissive_factor;
    let lookup = |handle| bindless?.get_texture_view(handle?);
    VisIndexedMaterialSource {
        gpu: VisMaterialGpu {
            base_color_metallic: [base[0], base[1], base[2], mat.metallic],
            emissive_roughness: [emissive[0], emissive[1], emissive[2], mat.roughness],
            normal_alpha_flags: [
                mat.normal_scale,
                cutoff,
                f32::from(mat.double_sided),
                f32::from(mat.alpha_blend),
            ],
            sss_color_strength: [
                extras.sss_color[0],
                extras.sss_color[1],
                extras.sss_color[2],
                extras.sss_strength,
            ],
            coat_ior_aniso: [
                extras.clearcoat,
                extras.clearcoat_roughness,
                extras.ior,
                extras.sss_wrap,
            ],
            ..Default::default()
        },
        base_color_view: lookup(mat.base_color_tex),
        mr_view: lookup(mat.metallic_roughness_tex),
        emissive_view: lookup(mat.emissive_tex),
        normal_view: lookup(mat.normal_tex),
    }
}

pub(crate) fn write_changes<T: Pod>(
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    previous: &mut Vec<T>,
    next: &[T],
    replaced: bool,
) -> u64 {
    if replaced {
        previous.clear();
    }
    let dirty = |i: usize| {
        previous
            .get(i)
            .is_none_or(|old| bytes_of(old) != bytes_of(&next[i]))
    };
    let mut i = 0;
    let mut written = 0;
    while i < next.len() {
        if !dirty(i) {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < next.len() && dirty(i) {
            i += 1;
        }
        let bytes = cast_slice(&next[start..i]);
        queue.write_buffer(buffer, (start * size_of::<T>()) as u64, bytes);
        written += bytes.len() as u64;
    }
    previous.clear();
    previous.extend_from_slice(next);
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dense_members_follow_entity_ids_across_reordering_and_visibility() {
        let mut members = vec![10, 20, 30];
        let visible = HashMap::from([(10, ()), (20, ()), (30, ())]);
        sync_members(&mut members, &visible, [30, 20, 10].into_iter());
        assert_eq!(members, [10, 20, 30]);
        let visible = HashMap::from([(10, ()), (30, ()), (40, ())]);
        sync_members(&mut members, &visible, [30, 40, 10, 20].into_iter());
        assert_eq!(members, [10, 30, 40]);
        let visible = HashMap::from([(10, ()), (20, ()), (30, ()), (40, ())]);
        sync_members(&mut members, &visible, [40, 30, 20, 10].into_iter());
        assert_eq!(members, [10, 30, 40, 20]);
    }

    #[test]
    fn offline_cook_round_trips_and_validates_asset_local_draws() {
        let (vertices, indices) = crate::meshlet::generate_displaced_icosphere(8, 16, 1.0, 0.01);
        let mut mesh = RenderMeshAsset {
            handle: crate::RenderMeshHandle(2),
            generation: 10,
            vertices,
            indices,
            texcoords: vec![[0.5, 1.0]; 1],
            tangents: vec![],
            emission: [0.0; 3],
        };
        let cooked = PreparedMicroMesh::cook(&mesh).unwrap();
        let version = cooked.version();
        let original = cooked.to_cooked_bytes();
        let loaded = PreparedMicroMesh::from_cooked_bytes(version, &original).unwrap();
        assert_eq!(loaded.to_cooked_bytes(), original);
        assert_eq!(loaded.lod0_triangles as usize, mesh.indices.len() / 3);
        let next = MicroMeshAssetVersion {
            generation: 11,
            ..version
        };
        assert_ne!(version.page(0), next.page(0));
        assert_ne!(version.page(0), version.page(1));
        assert!(PreparedMicroMesh::from_cooked_bytes(next, &original).is_none());
        assert!(
            PreparedMicroMesh::from_cooked_bytes(version, &original[..original.len() - 1])
                .is_none()
        );
        let mut malformed = original;
        let start = 40 + cooked.vertices.len() * size_of::<DrawVertex>();
        malformed[start..start + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(PreparedMicroMesh::from_cooked_bytes(version, &malformed).is_none());
        mesh.indices[0] = mesh.vertices.len() as u32;
        assert!(PreparedMicroMesh::cook(&mesh).is_none());
    }
}
