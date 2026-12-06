//! Cooked MicroMesh pages and the integrated renderer's geometry cache.

use crate::meshlet::{MeshletGpu, MeshletInstanceGpu, append_mesh_dag, spatial_triangle_order};
use crate::{RenderMeshAsset, pbr::DrawVertex};
use bytemuck::{Pod, Zeroable, bytes_of, cast_slice};
use glam::{Mat4, Vec3};
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use wgpu::util::DeviceExt;

pub const MESHLET_PAGE_MAGIC: [u8; 4] = *b"AMLP";
pub const MESHLET_PAGE_TARGET_BYTES: usize = 64 * 1024;
const VERSION: u32 = 2;
const DIRECTORY_START: usize = 64;
const NO_PARENT: u32 = u32::MAX;
const MAX_LEVELS: u32 = 4;
const TRIANGLES_PER_REGION: usize = 256;
const MAX_ARCHIVE_PAGES: usize = 1_048_576;

/// Header of one physical page. Indices, vertices and descriptors are page local.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct MeshletPageHeader {
    pub parent: u32,
    pub lod_level: u32,
    pub vertex_count: u32,
    pub index_count: u32,
    pub cluster_count: u32,
    checksum: u32,
    pub error: f32,
    pub parent_error: f32,
    /// The same conservative bounds for every level of this refinement region.
    pub sphere: [f32; 4],
    reserved: [u32; 4],
}

impl MeshletPageHeader {
    fn counts(self) -> [u32; 3] {
        [self.vertex_count, self.index_count, self.cluster_count]
    }

    fn len(self) -> usize {
        self.counts()
            .into_iter()
            .zip(STRIDES)
            .map(|(n, s)| n as usize * s)
            .sum()
    }
}

const STRIDES: [usize; 3] = [
    size_of::<DrawVertex>(),
    size_of::<u32>(),
    size_of::<MeshletGpu>(),
];
const _: () = {
    assert!(STRIDES[0] == 48 && STRIDES[1] == 4 && STRIDES[2] == 80);
    assert!(size_of::<MeshletPageHeader>() == 64);
    assert!(
        TRIANGLES_PER_REGION * (3 * STRIDES[0] + 3 * STRIDES[1] + STRIDES[2])
            <= MESHLET_PAGE_TARGET_BYTES
    );
};

enum PageSource {
    Memory(Vec<Vec<u8>>),
    File { file: Mutex<File>, start: u64 },
}

/// Versioned geometry for one asset generation. Page indices are stable within the generation.
pub struct CookedMeshletAsset {
    asset_id: u64,
    generation: u64,
    pages: Vec<MeshletPageHeader>,
    source: PageSource,
}

impl CookedMeshletAsset {
    /// Cook from the same vertex, UV and tangent data used by snapshot rendering.
    pub fn cook(mesh: &RenderMeshAsset) -> io::Result<Self> {
        let vertices: Vec<_> = mesh
            .vertices
            .iter()
            .enumerate()
            .map(|(i, vertex)| DrawVertex {
                vertex: *vertex,
                uv: mesh.texcoords.get(i).copied().unwrap_or_default(),
                tangent: mesh.tangents.get(i).copied().unwrap_or_default(),
            })
            .collect();
        Self::cook_indexed(
            u64::from(mesh.handle.0),
            mesh.generation,
            &vertices,
            &mesh.indices,
        )
    }

    pub(crate) fn cook_indexed(
        asset_id: u64,
        generation: u64,
        vertices: &[DrawVertex],
        indices: &[u32],
    ) -> io::Result<Self> {
        if indices.is_empty()
            || !indices.len().is_multiple_of(3)
            || indices.iter().any(|&i| i as usize >= vertices.len())
            || cast_slice::<_, f32>(vertices)
                .iter()
                .any(|x| !x.is_finite())
        {
            return Err(invalid("invalid MicroMesh source geometry"));
        }
        let order = spatial_triangle_order(vertices, indices);
        let mut pages = Vec::new();
        let mut payloads = Vec::new();
        for region in order.chunks(TRIANGLES_PER_REGION) {
            let mut remap = std::collections::HashMap::new();
            let mut region_vertices = Vec::new();
            let mut region_indices = Vec::with_capacity(region.len() * 3);
            for &(_, tri) in region {
                for &index in &indices[tri * 3..tri * 3 + 3] {
                    let local = *remap.entry(index).or_insert_with(|| {
                        let local = region_vertices.len() as u32;
                        region_vertices.push(vertices[index as usize]);
                        local
                    });
                    region_indices.push(local);
                }
            }
            let (mut verts, mut inds, mut meshlets) = (Vec::new(), Vec::new(), Vec::new());
            append_mesh_dag(
                &region_vertices,
                &region_indices,
                MAX_LEVELS,
                0.0,
                false,
                &mut verts,
                &mut inds,
                &mut meshlets,
            );
            // A shared projection bound makes the LOD cut identical for every cluster in the region.
            let (lo, hi) = verts
                .iter()
                .map(|v| Vec3::from_array(v.vertex.position))
                .fold(
                    (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
                    |(lo, hi), v| (lo.min(v), hi.max(v)),
                );
            let center = lo * 0.5 + hi * 0.5;
            let sphere = center.extend((hi - center).length()).to_array();
            let mut end = meshlets.len();
            let mut ends = [verts.len(), inds.len(), end];
            let mut parent = NO_PARENT;
            while end > 0 {
                let lod = meshlets[end - 1].error_lod[2];
                let begin = meshlets[..end].partition_point(|m| m.error_lod[2] < lod);
                let starts = [
                    meshlets[begin].draw_info[2] as usize,
                    meshlets[begin].draw_info[0] as usize,
                    begin,
                ];
                for meshlet in &mut meshlets[begin..end] {
                    meshlet.draw_info[0] -= starts[1] as u32;
                    meshlet.draw_info[2] -= starts[0] as u32;
                    meshlet.parent_sphere = sphere;
                }
                let mut payload = Vec::new();
                payload.extend_from_slice(cast_slice(&verts[starts[0]..ends[0]]));
                payload.extend_from_slice(cast_slice(&inds[starts[1]..ends[1]]));
                payload.extend_from_slice(cast_slice(&meshlets[begin..end]));
                let page = MeshletPageHeader {
                    parent,
                    lod_level: lod as u32,
                    vertex_count: (ends[0] - starts[0]) as u32,
                    index_count: (ends[1] - starts[1]) as u32,
                    cluster_count: (end - begin) as u32,
                    checksum: checksum(&payload),
                    error: meshlets[begin].error_lod[0],
                    parent_error: meshlets[begin].error_lod[1],
                    sphere,
                    reserved: [0; 4],
                };
                if !valid_header(page, &pages) {
                    return Err(invalid("invalid cooked MicroMesh page"));
                }
                parent = pages.len() as u32;
                pages.push(page);
                payloads.push(payload);
                if pages.len() > MAX_ARCHIVE_PAGES {
                    return Err(invalid("too many AMLP pages"));
                }
                end = begin;
                ends = starts;
            }
        }
        Ok(Self {
            asset_id,
            generation,
            pages,
            source: PageSource::Memory(payloads),
        })
    }

    pub fn asset_id(&self) -> u64 {
        self.asset_id
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn pages(&self) -> &[MeshletPageHeader] {
        &self.pages
    }

    pub(crate) fn draw_capacity(&self) -> (u32, u32) {
        let mut lod0 = 0;
        let mut capacity = 0;
        let mut region = 0;
        for page in &self.pages {
            if page.parent == NO_PARENT {
                capacity += region;
                region = 0;
            }
            region = region.max(page.cluster_count);
            if page.lod_level == 0 {
                lod0 += page.index_count / 3;
            }
        }
        (lod0, capacity + region)
    }

    /// Open the directory. Payloads stay on disk until their pages are requested.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let mut header = [0; DIRECTORY_START];
        file.read_exact(&mut header)?;
        if header[..4] != MESHLET_PAGE_MAGIC
            || u32::from_le_bytes(header[4..8].try_into().unwrap()) != VERSION
            || header[32..].iter().any(|&b| b != 0)
        {
            return Err(invalid("unsupported AMLP header"));
        }
        let asset_id = u64::from_le_bytes(header[8..16].try_into().unwrap());
        let generation = u64::from_le_bytes(header[16..24].try_into().unwrap());
        let count = u32::from_le_bytes(header[24..28].try_into().unwrap()) as usize;
        let directory_checksum = u32::from_le_bytes(header[28..32].try_into().unwrap());
        let start = payload_start(count);
        // The integrated GPU dispatch and visibility-buffer slot limits are lower than this.
        if count == 0
            || count > MAX_ARCHIVE_PAGES
            || file.metadata()?.len() != start + count as u64 * MESHLET_PAGE_TARGET_BYTES as u64
        {
            return Err(invalid("invalid AMLP page count or file length"));
        }
        let mut pages = Vec::with_capacity(count);
        let mut record = [0; size_of::<MeshletPageHeader>()];
        for _ in 0..count {
            file.read_exact(&mut record)?;
            let page = bytemuck::pod_read_unaligned(&record);
            if !valid_header(page, &pages) {
                return Err(invalid("invalid AMLP page directory"));
            }
            pages.push(page);
        }
        if pages.last().is_none_or(|p| p.lod_level != 0)
            || checksum(cast_slice(&pages)) != directory_checksum
        {
            return Err(invalid("corrupt AMLP page directory"));
        }
        Ok(Self {
            asset_id,
            generation,
            pages,
            source: PageSource::File {
                file: Mutex::new(file),
                start,
            },
        })
    }

    /// Write an AMLP archive to a new stream positioned at byte zero.
    pub fn write(&self, mut out: impl Write) -> io::Result<()> {
        let count = self.pages.len();
        out.write_all(&MESHLET_PAGE_MAGIC)?;
        out.write_all(&VERSION.to_le_bytes())?;
        out.write_all(&self.asset_id.to_le_bytes())?;
        out.write_all(&self.generation.to_le_bytes())?;
        out.write_all(&(count as u32).to_le_bytes())?;
        let directory = cast_slice(&self.pages);
        out.write_all(&checksum(directory).to_le_bytes())?;
        out.write_all(&[0; DIRECTORY_START - 32])?;
        out.write_all(directory)?;
        let zero = [0; MESHLET_PAGE_TARGET_BYTES];
        out.write_all(
            &zero[..payload_start(count) as usize
                - DIRECTORY_START
                - size_of_val(self.pages.as_slice())],
        )?;
        for id in 0..count {
            let bytes = self.read_page(id)?;
            out.write_all(&bytes)?;
            out.write_all(&zero[..MESHLET_PAGE_TARGET_BYTES - bytes.len()])?;
        }
        Ok(())
    }

    fn read_page(&self, id: usize) -> io::Result<Vec<u8>> {
        let page = self.pages[id];
        let bytes = match &self.source {
            PageSource::Memory(pages) => pages[id].clone(),
            PageSource::File { file, start } => {
                let mut file = file
                    .lock()
                    .map_err(|_| io::Error::other("AMLP source lock poisoned"))?;
                file.seek(SeekFrom::Start(
                    start + id as u64 * MESHLET_PAGE_TARGET_BYTES as u64,
                ))?;
                let mut bytes = vec![0; page.len()];
                file.read_exact(&mut bytes)?;
                bytes
            }
        };
        if checksum(&bytes) != page.checksum || !valid_payload(page, &bytes) {
            return Err(invalid("corrupt AMLP geometry payload"));
        }
        Ok(bytes)
    }
}

fn payload_start(count: usize) -> u64 {
    let bytes = DIRECTORY_START as u64 + count as u64 * size_of::<MeshletPageHeader>() as u64;
    bytes.div_ceil(MESHLET_PAGE_TARGET_BYTES as u64) * MESHLET_PAGE_TARGET_BYTES as u64
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn checksum(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c9dc5u32, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x01000193)
    })
}

fn valid_header(page: MeshletPageHeader, previous: &[MeshletPageHeader]) -> bool {
    let counts = page.counts();
    let limit = MESHLET_PAGE_TARGET_BYTES as u32;
    counts.iter().all(|&n| n > 0 && n <= limit)
        && page.len() <= limit as usize
        && page.lod_level < MAX_LEVELS
        && page.reserved == [0; 4]
        && page.sphere.iter().all(|x| x.is_finite())
        && page.sphere[3] >= 0.0
        && page.error.is_finite()
        && page.error >= 0.0
        && if page.parent == NO_PARENT {
            page.parent_error == 1.0e20 && previous.last().is_none_or(|p| p.lod_level == 0)
        } else {
            previous.last().is_some_and(|p| {
                page.parent as usize + 1 == previous.len()
                    && p.lod_level == page.lod_level + 1
                    && p.error == page.parent_error
                    && page.error < p.error
                    && p.sphere == page.sphere
            })
        }
}

fn split_payload(page: MeshletPageHeader, bytes: &[u8]) -> [&[u8]; 3] {
    let (verts, rest) = bytes.split_at(page.vertex_count as usize * STRIDES[0]);
    let (indices, meshlets) = rest.split_at(page.index_count as usize * STRIDES[1]);
    [verts, indices, meshlets]
}

fn valid_payload(page: MeshletPageHeader, bytes: &[u8]) -> bool {
    let [verts, indices, meshlets] = split_payload(page, bytes);
    if !verts
        .as_chunks::<4>()
        .0
        .iter()
        .all(|b| f32::from_le_bytes(*b).is_finite())
    {
        return false;
    }
    let mut descriptors = meshlets
        .as_chunks::<{ STRIDES[2] }>()
        .0
        .iter()
        .map(|b| bytemuck::pod_read_unaligned::<MeshletGpu>(b))
        .peekable();
    let (mut index_start, mut vertex_start) = (0, 0);
    while let Some(m) = descriptors.next() {
        let [first_index, index_count, base_vertex, triangles] = m.draw_info;
        let vertex_end = descriptors
            .peek()
            .map_or(page.vertex_count, |next| next.draw_info[2]);
        if triangles == 0
            || triangles > crate::meshlet::MAX_MESHLET_TRIANGLES as u32
            || index_count != triangles * 3
            || first_index != index_start
            || base_vertex != vertex_start
            || vertex_end <= vertex_start
            || vertex_end > page.vertex_count
            || vertex_end - vertex_start > crate::meshlet::MAX_MESHLET_VERTICES as u32
            || index_start + index_count > page.index_count
            || !m.sphere.into_iter().chain(m.cone).all(f32::is_finite)
            || m.sphere[3] < 0.0
            || m.parent_sphere != page.sphere
            || m.error_lod != [page.error, page.parent_error, page.lod_level as f32, 0.0]
        {
            return false;
        }
        let range = first_index as usize * 4..(first_index + index_count) as usize * 4;
        if !indices[range]
            .as_chunks::<4>()
            .0
            .iter()
            .all(|b| u32::from_le_bytes(*b) < vertex_end - vertex_start)
        {
            return false;
        }
        index_start += index_count;
        vertex_start = vertex_end;
    }
    index_start == page.index_count
}

const PAGES_PER_FRAME: usize = 4;
const RETRY_FRAMES: u64 = 30;
const PREFETCH_RATIO: f32 = 0.75;
const RETAIN_RATIO: f32 = 0.65;
const RESIDENT_BIAS: f32 = 1.125;
pub(crate) const DEFAULT_BUDGET: u64 = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshletStreamingFallback {
    AdapterUnsupported,
    CoarseBudget,
    CoarseRead,
    DeviceLimits,
    InvalidSource,
}

/// Byte counts use wgpu buffer sizes and uploaded bytes. Driver heap overhead is external.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshletStreamingStats {
    pub budget_bytes: u64,
    /// Bytes of validated payloads currently mapped into the GPU arena.
    pub resident_bytes: u64,
    /// Allocated arena size, including empty slots and internal fragmentation.
    pub allocated_bytes: u64,
    pub minimum_budget_bytes: u64,
    pub gpu_metadata_bytes: u64,
    pub conventional_geometry_bytes: u64,
    pub cpu_directory_bytes: u64,
    pub cpu_backing_payload_bytes: u64,
    pub staging_bytes: u64,
    pub staging_limit_bytes: u64,
    pub startup_staging_limit_bytes: u64,
    pub startup_cpu_payload_limit_bytes: u64,
    pub read_limit_bytes: u64,
    pub total_payload_bytes: u64,
    pub total_pages: u32,
    pub resident_pages: u32,
    /// Descriptor count in mapped pages, including pinned levels.
    pub active_lod_clusters: u32,
    pub pages_streamed_total: u64,
    pub evictions_total: u64,
    pub page_misses_total: u64,
    pub bytes_uploaded_total: u64,
    pub failed_reads_total: u64,
    pub corrupt_pages_total: u64,
    pub canceled_reads_total: u64,
    pub fallback: Option<MeshletStreamingFallback>,
}

struct ReadRequest {
    id: usize,
    page: usize,
    asset: Weak<CookedMeshletAsset>,
    canceled: Arc<AtomicBool>,
    reply: mpsc::Sender<ReadResult>,
}

struct ReadResult {
    id: usize,
    result: Option<io::Result<Vec<u8>>>,
}

pub(crate) struct PageIo(Option<mpsc::SyncSender<ReadRequest>>);

impl PageIo {
    pub fn new() -> Self {
        let (send, recv) = mpsc::sync_channel::<ReadRequest>(PAGES_PER_FRAME);
        let worker = std::thread::Builder::new()
            .name("aether-geometry-pages".into())
            .spawn(move || {
                for job in recv {
                    let result = if job.canceled.load(Ordering::Relaxed) {
                        None
                    } else {
                        job.asset.upgrade().map(|asset| asset.read_page(job.page))
                    };
                    let result = result.filter(|_| !job.canceled.load(Ordering::Relaxed));
                    let _ = job.reply.send(ReadResult { id: job.id, result });
                }
            });
        Self(worker.ok().map(|_| send))
    }
}

#[derive(Clone, Copy)]
struct ScenePage {
    asset: usize,
    local: usize,
    header: MeshletPageHeader,
    parent: Option<usize>,
    child: Option<usize>,
    slot: Option<u32>,
    retry_at: u64,
}

enum PendingRead {
    Reading(Arc<AtomicBool>),
    Ready(Vec<u8>),
}

pub(crate) struct MeshletPageStreamer {
    assets: Vec<Arc<CookedMeshletAsset>>,
    pages: Vec<ScenePage>,
    instances: Vec<std::ops::Range<usize>>,
    pub geometry: [wgpu::Buffer; 3],
    pub table: wgpu::Buffer,
    table_start: u64,
    mappings: Vec<[u32; 4]>,
    slot_counts: [u32; 3],
    root_counts: [u32; 3],
    free_slots: Vec<u32>,
    slot_capacity: usize,
    priorities: Vec<f32>,
    ranked: Vec<usize>,
    targeted: Vec<bool>,
    reads: HashMap<usize, PendingRead>,
    send: mpsc::Sender<ReadResult>,
    recv: mpsc::Receiver<ReadResult>,
    staging: Arc<AtomicBool>,
    clock: u64,
    stats: MeshletStreamingStats,
}

impl Drop for MeshletPageStreamer {
    fn drop(&mut self) {
        for read in self.reads.values() {
            if let PendingRead::Reading(canceled) = read {
                canceled.store(true, Ordering::Relaxed);
            }
        }
    }
}

fn bytes_for(counts: [u32; 3]) -> u64 {
    counts
        .into_iter()
        .zip(STRIDES)
        .map(|(n, s)| u64::from(n) * s as u64)
        .sum()
}

fn create_geometry(device: &wgpu::Device, counts: [u32; 3]) -> [wgpu::Buffer; 3] {
    let usage = [
        wgpu::BufferUsages::VERTEX,
        wgpu::BufferUsages::INDEX,
        wgpu::BufferUsages::empty(),
    ];
    std::array::from_fn(|i| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(
                [
                    "aether-page-vertices",
                    "aether-page-indices",
                    "aether-page-clusters",
                ][i],
            ),
            size: u64::from(counts[i]) * STRIDES[i] as u64,
            usage: usage[i] | wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    })
}

fn create_page_table(
    device: &wgpu::Device,
    mut jobs: Vec<[u32; 4]>,
    mappings: &[[u32; 4]],
) -> (wgpu::Buffer, u64) {
    let table_start = size_of_val(jobs.as_slice()) as u64;
    jobs.extend_from_slice(mappings);
    let table = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("aether-page-jobs-and-mappings"),
        contents: cast_slice(&jobs),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    });
    (table, table_start)
}

fn mapping(offsets: [u32; 3], child: Option<usize>) -> [u32; 4] {
    [
        offsets[2] + 1,
        offsets[1],
        offsets[0],
        child.map_or(NO_PARENT, |p| p as u32),
    ]
}

fn vacant(child: Option<usize>) -> [u32; 4] {
    [0, 0, 0, child.map_or(NO_PARENT, |p| p as u32)]
}

fn page_priority(error: f32, visible: bool, resident: bool) -> f32 {
    if visible && error >= 1.0 {
        2.0 + error.ln_1p()
    } else if error >= PREFETCH_RATIO || (resident && error >= RETAIN_RATIO) {
        error.min(1.0)
    } else {
        0.0
    }
}

impl MeshletPageStreamer {
    pub fn build(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        inputs: &[(Option<Arc<CookedMeshletAsset>>, bool)],
        stats: &mut MeshletStreamingStats,
        reuse: Option<Self>,
    ) -> Option<Self> {
        let unique: BTreeMap<_, _> = inputs
            .iter()
            .filter_map(|(asset, _)| {
                let asset = asset.as_ref()?;
                Some(((asset.asset_id, asset.generation), asset.clone()))
            })
            .collect();
        let assets: Vec<_> = unique.into_values().collect();
        let mut pages = Vec::new();
        let mut asset_ranges = HashMap::new();
        let mut roots = [0u32; 3];
        let mut slot = [0; 3];
        let mut detail_pages = 0;
        for (id, asset) in assets.iter().enumerate() {
            let start = pages.len();
            stats.cpu_directory_bytes += size_of_val(asset.pages.as_slice()) as u64;
            if let PageSource::Memory(payloads) = &asset.source {
                stats.cpu_backing_payload_bytes +=
                    payloads.iter().map(|p| p.len() as u64).sum::<u64>();
            }
            for (local, &header) in asset.pages.iter().enumerate() {
                let parent = (header.parent != NO_PARENT).then(|| start + header.parent as usize);
                let child = asset
                    .pages
                    .get(local + 1)
                    .is_some_and(|p| p.parent == local as u32)
                    .then_some(start + local + 1);
                if parent.is_none() {
                    for (n, count) in roots.iter_mut().zip(header.counts()) {
                        *n = n.saturating_add(count);
                    }
                } else {
                    detail_pages += 1;
                    for (n, count) in slot.iter_mut().zip(header.counts()) {
                        *n = (*n).max(count);
                    }
                }
                stats.total_payload_bytes += header.len() as u64;
                pages.push(ScenePage {
                    asset: id,
                    local,
                    header,
                    parent,
                    child,
                    slot: None,
                    retry_at: 0,
                });
            }
            asset_ranges.insert((asset.asset_id, asset.generation), start..pages.len());
        }
        let minimum = bytes_for(roots);
        stats.minimum_budget_bytes = minimum;
        stats.total_pages = pages.len() as u32;
        if minimum > stats.budget_bytes {
            stats.fallback = Some(MeshletStreamingFallback::CoarseBudget);
            return None;
        }
        let mut instances = Vec::with_capacity(inputs.len());
        let mut jobs = Vec::new();
        let limits = device.limits();
        let max_buffer = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size);
        for (instance, (asset, double_sided)) in inputs.iter().enumerate() {
            let range = asset
                .as_ref()
                .map_or(0..0, |a| asset_ranges[&(a.asset_id, a.generation)].clone());
            instances.push(range.clone());
            for page in range {
                for cluster in 0..pages[page].header.cluster_count {
                    jobs.push([
                        instance as u32,
                        page as u32,
                        cluster,
                        u32::from(*double_sided),
                    ]);
                }
                if (jobs.len() as u64 + pages.len() as u64) * 16 > max_buffer
                    || jobs.len() as u64
                        > u64::from(limits.max_compute_workgroups_per_dimension.min(65_535)) * 64
                {
                    stats.fallback = Some(MeshletStreamingFallback::DeviceLimits);
                    return None;
                }
            }
        }
        if jobs.is_empty() {
            return None;
        }
        let reuse = reuse.filter(|old| {
            old.stats.budget_bytes == stats.budget_bytes
                && old.assets.len() == assets.len()
                && old
                    .assets
                    .iter()
                    .zip(&assets)
                    .all(|(a, b)| Arc::ptr_eq(a, b))
        });
        if let Some(mut scene) = reuse {
            // Earlier draws have drained. Update instance jobs while keeping slot contents and request state.
            (scene.table, scene.table_start) = create_page_table(device, jobs, &scene.mappings);
            scene.instances = instances;
            scene.stats.startup_staging_limit_bytes = scene
                .stats
                .startup_staging_limit_bytes
                .max(scene.table.size());
            return Some(scene);
        }
        let mut slot_capacity = (stats.budget_bytes - minimum)
            .checked_div(bytes_for(slot))
            .unwrap_or(0)
            .min(detail_pages);
        for i in 0..3 {
            let limit = (max_buffer / STRIDES[i] as u64).min(i32::MAX as u64);
            if u64::from(roots[i]) > limit {
                stats.fallback = Some(MeshletStreamingFallback::DeviceLimits);
                return None;
            }
            if slot[i] != 0 {
                slot_capacity =
                    slot_capacity.min((limit - u64::from(roots[i])) / u64::from(slot[i]));
            }
        }
        let counts = std::array::from_fn(|i| roots[i] + slot[i] * slot_capacity as u32);
        // Validate every pinned page before issuing any GPU writes for this scene.
        let pinned: Vec<_> = pages
            .iter()
            .enumerate()
            .filter(|(_, p)| p.parent.is_none())
            .map(|(id, p)| assets[p.asset].read_page(p.local).map(|bytes| (id, bytes)))
            .collect::<io::Result<_>>()
            .map_err(|_| {
                stats.fallback = Some(MeshletStreamingFallback::CoarseRead);
            })
            .ok()?;
        let geometry = create_geometry(device, counts);
        let mut mappings: Vec<_> = pages.iter().map(|p| vacant(p.child)).collect();
        let mut offsets = [0; 3];
        for (id, bytes) in pinned {
            let p = pages[id];
            for (i, part) in split_payload(p.header, &bytes).into_iter().enumerate() {
                queue.write_buffer(
                    &geometry[i],
                    u64::from(offsets[i]) * STRIDES[i] as u64,
                    part,
                );
            }
            mappings[id] = mapping(offsets, p.child);
            for (n, count) in offsets.iter_mut().zip(p.header.counts()) {
                *n += count;
            }
            stats.resident_pages += 1;
            stats.active_lod_clusters += p.header.cluster_count;
        }
        let (table, table_start) = create_page_table(device, jobs, &mappings);
        let startup = queue.submit([]);
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: Some(startup),
            timeout: None,
        });
        stats.gpu_metadata_bytes = table.size();
        stats.allocated_bytes = bytes_for(counts);
        stats.resident_bytes = minimum;
        stats.bytes_uploaded_total = minimum;
        stats.startup_staging_limit_bytes = minimum + table.size();
        stats.startup_cpu_payload_limit_bytes = minimum;
        stats.staging_limit_bytes = (PAGES_PER_FRAME * (MESHLET_PAGE_TARGET_BYTES + 32)) as u64;
        stats.read_limit_bytes = ((2 * PAGES_PER_FRAME + 1) * MESHLET_PAGE_TARGET_BYTES) as u64;
        let (send, recv) = mpsc::channel();
        let len = pages.len();
        Some(Self {
            assets,
            pages,
            instances,
            geometry,
            table,
            table_start,
            mappings,
            slot_counts: slot,
            root_counts: roots,
            free_slots: (0..slot_capacity as u32).rev().collect(),
            slot_capacity: slot_capacity as usize,
            priorities: vec![0.0; len],
            ranked: Vec::new(),
            targeted: vec![false; len],
            reads: HashMap::new(),
            send,
            recv,
            staging: Arc::new(AtomicBool::new(false)),
            clock: 0,
            stats: *stats,
        })
    }

    pub fn job_count(&self) -> u32 {
        (self.table_start / 16) as u32
    }

    pub fn set_scene_metadata_bytes(&mut self, bytes: u64) {
        self.stats.gpu_metadata_bytes = self.table.size() + bytes;
    }

    pub fn stats(&self) -> MeshletStreamingStats {
        MeshletStreamingStats {
            staging_bytes: if self.staging.load(Ordering::Acquire) {
                self.stats.staging_bytes
            } else {
                0
            },
            ..self.stats
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        io: &PageIo,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        planes: [[f32; 4]; 6],
        eye: Vec3,
        projection: f32,
        znear: f32,
        instances: &[MeshletInstanceGpu],
        threshold: f32,
    ) {
        if self.slot_capacity == 0 {
            return;
        }
        self.clock += 1;
        self.priorities.fill(0.0);
        let planes = planes.map(glam::Vec4::from_array);
        for (range, inst) in self.instances.iter().zip(instances) {
            let model = Mat4::from_cols_array_2d(&inst.model);
            let scale = inst.roughness_scale[1].abs().max(1.0e-4);
            let threshold = (threshold.max(0.1) * inst.roughness_scale[2].max(0.1)).max(0.05);
            let mut ratio = 0.0;
            let mut visible = false;
            for id in range.clone() {
                let p = self.pages[id];
                if p.parent.is_none() {
                    let sphere = glam::Vec4::from_array(p.header.sphere);
                    let center = model.transform_point3(sphere.truncate());
                    let radius = sphere.w * scale;
                    let plane_dist = planes
                        .iter()
                        .map(|plane| plane.dot(center.extend(1.0)))
                        .fold(f32::INFINITY, f32::min);
                    visible = plane_dist >= -radius;
                    ratio = if plane_dist < -radius * 1.25 {
                        0.0
                    } else {
                        scale * projection / (center.distance(eye) - radius).max(znear)
                    };
                    continue;
                }
                let error = (p.header.parent_error * ratio / threshold).min(1.0e6);
                let resident = self.mappings[id][0] != 0;
                let score = page_priority(error, visible, resident);
                self.priorities[id] = self.priorities[id].max(score);
            }
        }
        self.select_targets();
        self.collect_reads();
        if !self.staging.load(Ordering::Acquire) {
            self.upload_ready(device, encoder);
        }
        self.request_pages(io);
    }

    fn select_targets(&mut self) {
        // Parent projection error is monotonic. A child can only compete through an eligible parent.
        for id in 0..self.pages.len() {
            let p = self.pages[id];
            if let Some(parent) = p.parent {
                if p.retry_at > self.clock
                    || (self.pages[parent].parent.is_some() && self.priorities[parent] == 0.0)
                {
                    self.priorities[id] = 0.0;
                } else if self.mappings[id][0] != 0 {
                    // Keep demand and prefetch in separate priority bands.
                    let score = self.priorities[id];
                    self.priorities[id] = if score >= 2.0 {
                        score * RESIDENT_BIAS
                    } else {
                        (score * RESIDENT_BIAS).min(1.99)
                    };
                }
            }
        }
        self.ranked.clear();
        self.ranked
            .extend((0..self.pages.len()).filter(|&id| self.priorities[id] > 0.0));
        self.ranked.sort_unstable_by(|&a, &b| {
            self.priorities[b]
                .total_cmp(&self.priorities[a])
                .then(a.cmp(&b))
        });
        self.ranked.truncate(self.slot_capacity);
        self.targeted.fill(false);
        for &id in &self.ranked {
            self.targeted[id] = true;
        }
    }

    fn collect_reads(&mut self) {
        while let Ok(ReadResult { id, result }) = self.recv.try_recv() {
            if matches!(self.reads.remove(&id), Some(PendingRead::Reading(canceled)) if canceled.load(Ordering::Relaxed))
            {
                self.stats.canceled_reads_total += 1;
                continue;
            }
            match result {
                Some(Ok(bytes)) if self.targeted[id] => {
                    self.reads.insert(id, PendingRead::Ready(bytes));
                }
                Some(Err(e)) if e.kind() == io::ErrorKind::InvalidData => {
                    self.pages[id].retry_at = u64::MAX;
                    self.stats.corrupt_pages_total += 1;
                }
                Some(Err(_)) => {
                    self.pages[id].retry_at = self.clock + RETRY_FRAMES;
                    self.stats.failed_reads_total += 1;
                }
                _ => self.stats.canceled_reads_total += 1,
            }
        }
        self.reads.retain(|&id, read| {
            if self.targeted[id] {
                return true;
            }
            if let PendingRead::Reading(canceled) = read {
                canceled.store(true, Ordering::Relaxed);
                true
            } else {
                self.stats.canceled_reads_total += 1;
                false
            }
        });
    }

    fn request_pages(&mut self, io: &PageIo) {
        let Some(worker) = &io.0 else {
            return;
        };
        for &id in &self.ranked {
            if self.reads.len() == PAGES_PER_FRAME {
                break;
            }
            let p = self.pages[id];
            if p.slot.is_some()
                || self.reads.contains_key(&id)
                || p.retry_at > self.clock
                || !p.parent.is_some_and(|parent| self.mappings[parent][0] != 0)
            {
                continue;
            }
            let canceled = Arc::new(AtomicBool::new(false));
            if worker
                .try_send(ReadRequest {
                    id,
                    page: p.local,
                    asset: Arc::downgrade(&self.assets[p.asset]),
                    canceled: canceled.clone(),
                    reply: self.send.clone(),
                })
                .is_err()
            {
                break;
            }
            self.reads.insert(id, PendingRead::Reading(canceled));
            self.stats.page_misses_total += 1;
        }
    }

    fn take_slot(&mut self, updates: &mut Vec<usize>) -> Option<u32> {
        if let Some(slot) = self.free_slots.pop() {
            return Some(slot);
        }
        let (id, _) = self
            .pages
            .iter()
            .enumerate()
            .filter(|&(id, p)| {
                !self.targeted[id]
                    && p.slot.is_some()
                    && p.child.is_none_or(|child| self.mappings[child][0] == 0)
            })
            .min_by(|(a, _), (b, _)| {
                self.priorities[*a]
                    .total_cmp(&self.priorities[*b])
                    .then(a.cmp(b))
            })?;
        let p = &mut self.pages[id];
        self.stats.evictions_total += 1;
        self.stats.resident_bytes -= p.header.len() as u64;
        self.stats.resident_pages -= 1;
        self.stats.active_lod_clusters -= p.header.cluster_count;
        self.mappings[id] = vacant(p.child);
        updates.push(id);
        p.slot.take()
    }

    fn upload_ready(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) {
        let mut updates = Vec::new();
        let mut uploads = Vec::new();
        for index in 0..self.ranked.len() {
            let id = self.ranked[index];
            let p = self.pages[id];
            if !matches!(self.reads.get(&id), Some(PendingRead::Ready(_)))
                || !p.parent.is_some_and(|parent| self.mappings[parent][0] != 0)
            {
                continue;
            }
            let Some(slot) = self.take_slot(&mut updates) else {
                break;
            };
            let Some(PendingRead::Ready(bytes)) = self.reads.remove(&id) else {
                unreachable!()
            };
            let offsets = std::array::from_fn(|i| self.root_counts[i] + slot * self.slot_counts[i]);
            self.mappings[id] = mapping(offsets, p.child);
            self.pages[id].slot = Some(slot);
            updates.push(id);
            uploads.push((p.header, bytes, offsets));
            self.stats.resident_bytes += p.header.len() as u64;
            self.stats.bytes_uploaded_total += p.header.len() as u64;
            self.stats.resident_pages += 1;
            self.stats.pages_streamed_total += 1;
            self.stats.active_lod_clusters += p.header.cluster_count;
        }
        if uploads.is_empty() {
            return;
        }
        let size = uploads
            .iter()
            .map(|(_, bytes, _)| bytes.len() as u64)
            .sum::<u64>()
            + updates.len() as u64 * 16;
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-page-upload"),
            size,
            usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: true,
        });
        let mut dst = staging
            .slice(..)
            .get_mapped_range_mut()
            .expect("mapped geometry upload");
        let mut src = 0;
        // These copies precede both cull passes and follow all earlier draws on the same queue.
        for (header, bytes, offsets) in uploads {
            for (i, part) in split_payload(header, &bytes).into_iter().enumerate() {
                let end = src + part.len();
                dst.slice(src..end).copy_from_slice(part);
                encoder.copy_buffer_to_buffer(
                    &staging,
                    src as u64,
                    &self.geometry[i],
                    u64::from(offsets[i]) * STRIDES[i] as u64,
                    part.len() as u64,
                );
                src = end;
            }
        }
        for id in updates {
            dst.slice(src..src + 16)
                .copy_from_slice(bytes_of(&self.mappings[id]));
            encoder.copy_buffer_to_buffer(
                &staging,
                src as u64,
                &self.table,
                self.table_start + id as u64 * 16,
                16,
            );
            src += 16;
        }
        drop(dst);
        staging.unmap();
        self.stats.staging_bytes = size;
        self.staging.store(true, Ordering::Release);
        let busy = self.staging.clone();
        encoder.on_submitted_work_done(move || busy.store(false, Ordering::Release));
    }
}

#[cfg(test)]
mod tests;
