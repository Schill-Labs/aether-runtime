//! Geometry path decisions and opt-in, nonblocking samples from the normal render loop.

use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use crate::{MeshletCullStats, MeshletStreamingStats, RenderError, RenderSceneSnapshot, Renderer};

pub(crate) const INDIRECT: wgpu::Features =
    wgpu::Features::MULTI_DRAW_INDIRECT_COUNT.union(wgpu::Features::INDIRECT_FIRST_INSTANCE);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdapterClass {
    CpuStub,
    Software,
    Physical,
    Unknown,
}

impl AdapterClass {
    pub fn from_device_type(device_type: wgpu::DeviceType) -> Self {
        match device_type {
            wgpu::DeviceType::Cpu => Self::Software,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu => Self::Physical,
            _ => Self::Unknown,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeometryFallback {
    Disabled,
    CpuStub,
    MissingIndirectCount,
    MissingIndirectFirstInstance,
    SkinnedGeometry,
    WaterVolumes,
    SnapshotNeedsVisibilityBuffer,
    VisibilityBufferUnavailable,
    NoEligibleGeometry,
    MicroMeshInactive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GeometryPath {
    pub supported: bool,
    pub requested: bool,
    pub active: bool,
    pub fallback: Option<GeometryFallback>,
}

impl GeometryPath {
    pub(crate) fn decision(
        supported: bool,
        requested: bool,
        blocker: Option<GeometryFallback>,
    ) -> Self {
        let fallback = if requested {
            blocker
        } else {
            Some(GeometryFallback::Disabled)
        };
        Self {
            supported,
            requested,
            active: fallback.is_none(),
            fallback,
        }
    }
}

#[derive(Clone, Debug)]
pub struct GeometryCapabilities {
    pub adapter_class: AdapterClass,
    pub adapter: Option<wgpu::AdapterInfo>,
    pub enabled_features: wgpu::Features,
    pub micromesh: bool,
    pub visibility_buffer: bool,
    pub gpu_timestamps: bool,
    pub gpu_paging: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SourceGeometry {
    /// Unique visible source handles, where the input API supplies asset identities.
    pub unique_assets: Option<u64>,
    pub unique_source_triangles: Option<u64>,
    pub instances: u64,
    pub potential_full_detail_triangles: u64,
}

impl SourceGeometry {
    pub(crate) fn snapshot(snapshot: &RenderSceneSnapshot) -> Self {
        use std::collections::{HashMap, HashSet};
        let meshes: HashMap<_, _> = snapshot
            .meshes
            .iter()
            .map(|mesh| {
                (
                    mesh.handle,
                    (mesh.generation, (mesh.indices.len() / 3) as u64),
                )
            })
            .collect();
        let mut seen = HashSet::new();
        let mut result = Self {
            unique_assets: Some(0),
            unique_source_triangles: Some(0),
            ..Self::default()
        };
        for entity in snapshot.entities.iter().filter(|e| e.visible) {
            let Some(&(generation, triangles)) = meshes.get(&entity.mesh) else {
                continue;
            };
            result.instances += 1;
            result.potential_full_detail_triangles += triangles;
            if seen.insert((entity.mesh, generation)) {
                *result.unique_assets.as_mut().unwrap() += 1;
                *result.unique_source_triangles.as_mut().unwrap() += triangles;
            }
        }
        result
    }
}

/// Logical sizes of resources owned by the scene. Driver heap commitment and physical
/// residency are separate measurements and are unavailable through this renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MicroMeshAllocation {
    /// In-process identity of this allocation's geometry buffers.
    pub id: u64,
    pub vertex_bytes: u64,
    pub index_bytes: u64,
    pub descriptor_bytes: u64,
    pub instance_bytes: u64,
    /// Persistent working buffers for culling and indirect draws. Excludes Hi-Z and visibility targets.
    pub scratch_buffer_bytes: u64,
    pub diagnostics_readback_bytes: u64,
}

/// Frame counters for an actual page provider. The resident renderer has no provider.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GeometryPageActivity {
    pub budget_bytes: u64,
    pub resident_geometry_bytes: u64,
    pub resident_pages: u64,
    pub staging_bytes: u64,
    pub temporary_bytes: u64,
    pub requests: u64,
    pub uploads: u64,
    pub upload_bytes: u64,
    pub misses: u64,
    pub evictions: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct GeometryFrame {
    pub frame_id: u64,
    pub gpu_submitted: bool,
    pub micromesh: GeometryPath,
    pub visibility_buffer: GeometryPath,
    pub pixel_error: f32,
    pub snapshot: bool,
    pub has_skinned_geometry: bool,
    pub water_pass: bool,
    pub micromesh_instances: u32,
    /// Bytes written to the integrated cull instance buffer for this frame.
    pub micromesh_instance_upload_bytes: u64,
    pub source: Option<SourceGeometry>,
    pub allocation: Option<MicroMeshAllocation>,
    pub page_activity: Option<GeometryPageActivity>,
    pub accounting_only: MeshletStreamingStats,
    /// Draw entry through final command encoding, including queue writes and any earlier work.
    pub cpu_prepare_ns: Option<u64>,
    /// Final wgpu queue submit call, with command buffer already finished.
    pub cpu_submit_ns: Option<u64>,
    pub surface_target: bool,
    /// CPU time in successful swapchain acquire and present calls for this rendered frame.
    pub surface_acquire_ns: Option<u64>,
    pub surface_present_ns: Option<u64>,
}

#[derive(Clone, Copy, Debug)]
pub struct GeometryGpuSample {
    pub frame_id: u64,
    /// Encoder start through last graphics command, excluding telemetry copies.
    pub timestamp_ns: Option<[u64; 2]>,
    /// Clusters and triangles selected for indirect submission, before raster depth tests.
    pub cull: Option<MeshletCullStats>,
}

const SLOT_COUNT: usize = 3;
const STATS_BYTES: u64 = size_of::<MeshletCullStats>() as u64;
const TIMESTAMP_BYTES: u64 = 2 * size_of::<u64>() as u64;

#[derive(Default)]
pub(crate) struct GeometryTelemetry {
    pub last: Option<GeometryFrame>,
    pub readbacks: Option<[GeometryReadback; SLOT_COUNT]>,
    pub dropped: u64,
}

pub(crate) struct GeometryReadback {
    timestamps: Option<(wgpu::QuerySet, wgpu::Buffer)>,
    readback: wgpu::Buffer,
    pending: Option<PendingSample>,
}

struct PendingSample {
    frame_id: u64,
    cull: bool,
    ready: Receiver<Result<(), wgpu::BufferAsyncError>>,
}

impl GeometryReadback {
    fn new(device: &wgpu::Device) -> Self {
        let buffer = |size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-geometry-telemetry"),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            timestamps: device
                .features()
                .contains(crate::gpu_timing::FEATURES)
                .then(|| {
                    (
                        device.create_query_set(&wgpu::QuerySetDescriptor {
                            label: Some("aether-geometry-frame-timestamps"),
                            ty: wgpu::QueryType::Timestamp,
                            count: 2,
                        }),
                        buffer(
                            TIMESTAMP_BYTES,
                            wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                        ),
                    )
                }),
            readback: buffer(
                STATS_BYTES + TIMESTAMP_BYTES,
                wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            ),
            pending: None,
        }
    }

    pub(crate) fn available(&self) -> bool {
        self.pending.is_none()
    }

    pub(crate) fn begin(&self, encoder: &mut wgpu::CommandEncoder) {
        if let Some((queries, _)) = &self.timestamps {
            encoder.write_timestamp(queries, 0);
        }
    }

    pub(crate) fn end(&self, encoder: &mut wgpu::CommandEncoder, cull: Option<&wgpu::Buffer>) {
        if let Some((queries, resolve)) = &self.timestamps {
            encoder.write_timestamp(queries, 1);
            encoder.resolve_query_set(queries, 0..2, resolve, 0);
            encoder.copy_buffer_to_buffer(resolve, 0, &self.readback, STATS_BYTES, TIMESTAMP_BYTES);
        }
        if let Some(stats) = cull {
            encoder.copy_buffer_to_buffer(stats, 0, &self.readback, 0, STATS_BYTES);
        }
    }

    pub(crate) fn submitted(&mut self, frame_id: u64, cull: bool) {
        if !cull && self.timestamps.is_none() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
        self.pending = Some(PendingSample {
            frame_id,
            cull,
            ready: rx,
        });
    }

    fn take(&mut self, timestamp_period_ns: f64) -> Result<Option<GeometryGpuSample>, RenderError> {
        let Some(PendingSample {
            frame_id,
            cull,
            ready,
        }) = &self.pending
        else {
            return Ok(None);
        };
        let result = match ready.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return Ok(None),
            Err(err) => Err(RenderError::MapAsync(err.to_string())),
            Ok(result) => result.map_err(|err| RenderError::MapAsync(err.to_string())),
        };
        let (frame_id, cull) = (*frame_id, *cull);
        self.pending = None;
        result?;
        let result = self.readback.slice(..).get_mapped_range().map(|data| {
            let timestamp_ns = self.timestamps.as_ref().and_then(|_| {
                let ticks: [u64; 2] = bytemuck::pod_read_unaligned(&data[STATS_BYTES as usize..]);
                let ns = ticks.map(|tick| (tick as f64 * timestamp_period_ns).round() as u64);
                (ns[0] < ns[1]).then_some(ns)
            });
            GeometryGpuSample {
                frame_id,
                timestamp_ns,
                cull: cull.then(|| bytemuck::pod_read_unaligned(&data[..STATS_BYTES as usize])),
            }
        });
        self.readback.unmap();
        result
            .map(Some)
            .map_err(|err| RenderError::MapAsync(err.to_string()))
    }
}

pub(crate) fn elapsed_ns(start: Instant) -> u64 {
    start.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64
}

impl Renderer {
    pub fn geometry_capabilities(&self) -> GeometryCapabilities {
        let adapter = self.gpu.as_ref().map(|gpu| gpu.device.adapter_info());
        let enabled_features = self
            .gpu
            .as_ref()
            .map_or(wgpu::Features::empty(), |gpu| gpu.device.features());
        let micromesh = enabled_features.contains(INDIRECT);
        GeometryCapabilities {
            adapter_class: adapter.as_ref().map_or(AdapterClass::CpuStub, |info| {
                AdapterClass::from_device_type(info.device_type)
            }),
            adapter,
            enabled_features,
            micromesh,
            visibility_buffer: micromesh,
            gpu_timestamps: self.supports_gpu_timestamps(),
            gpu_paging: false,
        }
    }

    /// Most recent submitted geometry frame. Settings changes affect the next draw.
    pub fn last_geometry_frame(&self) -> Option<&GeometryFrame> {
        self.geometry.last.as_ref()
    }

    /// Enable GPU readback, CPU timing and source geometry counting for subsequent frames.
    /// Call `poll_geometry_gpu_samples` regularly. A full ring drops samples without stalling.
    pub fn set_geometry_telemetry(&mut self, enabled: bool) {
        if enabled {
            if let Some(gpu) = &self.gpu {
                self.geometry.readbacks.get_or_insert_with(|| {
                    std::array::from_fn(|_| GeometryReadback::new(&gpu.device))
                });
            }
        } else {
            self.geometry.readbacks = None;
        }
    }

    pub fn geometry_samples_dropped(&self) -> u64 {
        self.geometry.dropped
    }

    /// Poll once without waiting. Samples are identified by their submission frame ID.
    pub fn poll_geometry_gpu_samples(&mut self) -> Result<Vec<GeometryGpuSample>, RenderError> {
        let (Some(gpu), Some(ring)) = (&self.gpu, &mut self.geometry.readbacks) else {
            return Ok(Vec::new());
        };
        gpu.device
            .poll(wgpu::PollType::Poll)
            .map_err(|err| RenderError::MapAsync(err.to_string()))?;
        let mut samples = Vec::new();
        for slot in ring {
            if let Some(sample) = slot.take(f64::from(gpu.queue.get_timestamp_period()))? {
                samples.push(sample);
            }
        }
        samples.sort_unstable_by_key(|sample| sample.frame_id);
        Ok(samples)
    }
}
