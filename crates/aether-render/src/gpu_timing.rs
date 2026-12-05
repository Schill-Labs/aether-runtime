use crate::{Camera, MeshInstance, RenderError, Renderer};

pub(crate) const FEATURES: wgpu::Features =
    wgpu::Features::TIMESTAMP_QUERY.union(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);
const QUERIES_PER_FRAME: u32 = 6;

/// GPU timestamps in milliseconds. Total includes acceleration structure updates and pass transitions.
pub struct GpuFrameTime {
    pub total_ms: f64,
    pub pbr_ms: f64,
    pub post_ms: f64,
}

#[derive(Clone, Copy)]
pub(crate) struct FrameQueries<'a> {
    pub set: &'a wgpu::QuerySet,
    pub base: u32,
}

impl<'a> FrameQueries<'a> {
    pub fn pass(self, offset: u32) -> wgpu::RenderPassTimestampWrites<'a> {
        wgpu::RenderPassTimestampWrites {
            query_set: self.set,
            beginning_of_pass_write_index: Some(self.base + offset),
            end_of_pass_write_index: Some(self.base + offset + 1),
        }
    }
}

impl Renderer {
    /// Time offscreen frames on the GPU. Simulation in the callback and result readback run outside the intervals.
    pub fn profile_gpu_frames(
        &mut self,
        frames: u32,
        mut update: impl FnMut(u32, &mut Camera, &mut [MeshInstance]) -> Result<(), RenderError>,
    ) -> Result<Vec<GpuFrameTime>, RenderError> {
        let (device, queue) = self.device_queue().ok_or(RenderError::NoAdapter)?;
        if !device.features().contains(FEATURES) {
            return Err(RenderError::Timing(
                "GPU encoder and pass timestamps are unavailable",
            ));
        }
        if frames == 0 || frames > wgpu::QUERY_SET_MAX_QUERIES / QUERIES_PER_FRAME {
            return Err(RenderError::Timing(
                "frame count exceeds timestamp query capacity",
            ));
        }
        let (device, queue) = (device.clone(), queue.clone());
        let count = frames * QUERIES_PER_FRAME;
        let set = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("aether-frame-timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count,
        });
        for index in 0..frames {
            update(index, &mut self.camera, &mut self.instances)?;
            self.draw_timed(
                None,
                true,
                Some(FrameQueries {
                    set: &set,
                    base: index * QUERIES_PER_FRAME,
                }),
            );
        }
        let size = u64::from(count) * 8;
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-timestamp-results"),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let resolved = buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
        let readback = buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.resolve_query_set(&set, 0..count, &resolved, 0);
        encoder.copy_buffer_to_buffer(&resolved, 0, &readback, 0, size);
        queue.submit([encoder.finish()]);
        let (done, result) = std::sync::mpsc::channel();
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |status| {
            let _ = done.send(status);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;
        result
            .recv()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;
        let ticks: &[u64] = bytemuck::cast_slice(&mapped);
        let ms = f64::from(queue.get_timestamp_period()) / 1_000_000.0;
        ticks
            .as_chunks::<{ QUERIES_PER_FRAME as usize }>()
            .0
            .iter()
            .map(|t| {
                let duration = |start: u64, end: u64| {
                    end.checked_sub(start)
                        .map(|d| d as f64 * ms)
                        .ok_or(RenderError::Timing("GPU timestamp interval is invalid"))
                };
                Ok(GpuFrameTime {
                    total_ms: duration(t[0], t[5])?,
                    pbr_ms: duration(t[1], t[2])?,
                    post_ms: duration(t[3], t[4])?,
                })
            })
            .collect()
    }
}

// ---- Per-pass GPU timing for the whole frame -------------------------------------------------

const MAX_MARKS: u32 = 64;
const SLOTS: usize = 3;

/// GPU time of one frame section.
#[derive(Clone, Debug, PartialEq)]
pub struct PassTiming {
    pub name: &'static str,
    pub ms: f64,
}

/// Per-section GPU times of one completed frame (sections that run more than once are summed).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PassTimings {
    /// Index of the renderer frame these timings belong to (0 = first profiled frame).
    pub frame: u64,
    /// First to last timestamp of the frame.
    pub total_ms: f64,
    pub passes: Vec<PassTiming>,
}

impl PassTimings {
    pub fn get(&self, name: &str) -> Option<f64> {
        self.passes.iter().find(|p| p.name == name).map(|p| p.ms)
    }

    /// One-line JSON for telemetry / `--startup-timing`.
    pub fn to_json(&self) -> String {
        let passes: Vec<String> = self
            .passes
            .iter()
            .map(|p| format!("\"{}\":{:.3}", p.name, p.ms))
            .collect();
        format!(
            "{{\"pass_timings_ms\":{{\"frame\":{},\"total\":{:.3},{}}}}}",
            self.frame,
            self.total_ms,
            passes.join(",")
        )
    }
}

/// Convert raw timestamps into per-section times. `labels[i]` names the section that ended at
/// timestamp `i` (index 0 is the frame start). Pure function so it is unit tested.
pub(crate) fn timings_from_ticks(
    labels: &[&'static str],
    ticks: &[u64],
    ms_per_tick: f64,
    frame: u64,
) -> PassTimings {
    let n = labels.len().min(ticks.len());
    let mut out = PassTimings { frame, ..PassTimings::default() };
    if n < 2 {
        return out;
    }
    for i in 1..n {
        let ms = ticks[i].saturating_sub(ticks[i - 1]) as f64 * ms_per_tick;
        match out.passes.iter_mut().find(|p| p.name == labels[i]) {
            Some(p) => p.ms += ms,
            None => out.passes.push(PassTiming { name: labels[i], ms }),
        }
    }
    out.total_ms = ticks[n - 1].saturating_sub(ticks[0]) as f64 * ms_per_tick;
    out
}

enum SlotState {
    Idle,
    Recording,
    Pending(std::sync::Arc<std::sync::atomic::AtomicBool>),
}

struct Slot {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    labels: Vec<&'static str>,
    state: SlotState,
}

/// Timestamp profiler for the frame function: `mark(label)` between sections, results arrive a
/// couple of frames later through a small ring of readback buffers (never stalls the GPU).
pub(crate) struct PassProfiler {
    slots: Vec<Slot>,
    current: Option<usize>,
    next: usize,
    ms_per_tick: f64,
    latest: Option<PassTimings>,
}

impl PassProfiler {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if !device.features().contains(FEATURES) {
            return None;
        }
        let size = u64::from(MAX_MARKS) * 8;
        let slots = (0..SLOTS)
            .map(|_| Slot {
                set: device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("aether-pass-timestamps"),
                    ty: wgpu::QueryType::Timestamp,
                    count: MAX_MARKS,
                }),
                resolve: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("aether-pass-timestamps-resolve"),
                    size,
                    usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                }),
                readback: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("aether-pass-timestamps-readback"),
                    size,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
                labels: Vec::new(),
                state: SlotState::Idle,
            })
            .collect();
        Some(Self {
            slots,
            current: None,
            next: 0,
            ms_per_tick: f64::from(queue.get_timestamp_period()) / 1_000_000.0,
            latest: None,
        })
    }

    /// Read back any finished frames (non-blocking).
    pub fn collect(&mut self, device: &wgpu::Device) {
        let _ = device.poll(wgpu::PollType::Poll);
        for slot in &mut self.slots {
            let ready = matches!(&slot.state, SlotState::Pending(f) if f.load(std::sync::atomic::Ordering::Acquire));
            if !ready {
                continue;
            }
            let n = slot.labels.len();
            {
                let view = slot.readback.slice(..(n as u64 * 8));
                if let Ok(mapped) = view.get_mapped_range() {
                    let ticks: &[u64] = bytemuck::cast_slice(&mapped);
                    let frame = self.latest.as_ref().map_or(0, |t| t.frame + 1);
                    self.latest = Some(timings_from_ticks(&slot.labels, ticks, self.ms_per_tick, frame));
                }
            }
            slot.readback.unmap();
            slot.state = SlotState::Idle;
        }
    }

    pub fn begin_frame(&mut self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) {
        self.collect(device);
        self.current = None;
        for step in 0..SLOTS {
            let i = (self.next + step) % SLOTS;
            if matches!(self.slots[i].state, SlotState::Idle) {
                let slot = &mut self.slots[i];
                slot.labels.clear();
                slot.labels.push("start");
                slot.state = SlotState::Recording;
                encoder.write_timestamp(&slot.set, 0);
                self.current = Some(i);
                self.next = (i + 1) % SLOTS;
                break;
            }
        }
    }

    /// Record the end of the section called `label`.
    pub fn mark(&mut self, encoder: &mut wgpu::CommandEncoder, label: &'static str) {
        let Some(i) = self.current else { return };
        let slot = &mut self.slots[i];
        if slot.labels.len() as u32 >= MAX_MARKS {
            return;
        }
        encoder.write_timestamp(&slot.set, slot.labels.len() as u32);
        slot.labels.push(label);
    }

    /// Resolve the recorded timestamps; call on the encoder that is submitted last.
    pub fn end_frame(&mut self, encoder: &mut wgpu::CommandEncoder, label: &'static str) {
        self.mark(encoder, label);
        let Some(i) = self.current else { return };
        let slot = &self.slots[i];
        let n = slot.labels.len() as u32;
        encoder.resolve_query_set(&slot.set, 0..n, &slot.resolve, 0);
        encoder.copy_buffer_to_buffer(&slot.resolve, 0, &slot.readback, 0, u64::from(n) * 8);
    }

    /// Start the async readback once the frame's commands are submitted.
    pub fn after_submit(&mut self) {
        let Some(i) = self.current.take() else { return };
        let slot = &mut self.slots[i];
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done = flag.clone();
        let n = slot.labels.len() as u64 * 8;
        slot.readback.slice(..n).map_async(wgpu::MapMode::Read, move |status| {
            if status.is_ok() {
                done.store(true, std::sync::atomic::Ordering::Release);
            }
        });
        slot.state = SlotState::Pending(flag);
    }

    pub fn latest(&self) -> Option<&PassTimings> {
        self.latest.as_ref()
    }
}

/// `mark` helper that is a no-op when the device has no timestamp support.
pub(crate) fn mark(
    profiler: &mut Option<PassProfiler>,
    encoder: &mut wgpu::CommandEncoder,
    label: &'static str,
) {
    if let Some(p) = profiler.as_mut() {
        p.mark(encoder, label);
    }
}

#[cfg(test)]
mod pass_timing_tests {
    use super::*;

    #[test]
    fn sections_are_deltas_between_marks_and_repeats_are_summed() {
        let labels = ["start", "atmosphere", "pbr", "atmosphere", "post"];
        let ticks = [100u64, 110, 210, 215, 235];
        let t = timings_from_ticks(&labels, &ticks, 0.5, 7);
        assert_eq!(t.frame, 7);
        assert_eq!(t.get("atmosphere"), Some((10.0 + 5.0) * 0.5));
        assert_eq!(t.get("pbr"), Some(100.0 * 0.5));
        assert_eq!(t.get("post"), Some(20.0 * 0.5));
        assert_eq!(t.total_ms, 135.0 * 0.5);
        assert_eq!(t.passes.len(), 3);
    }

    #[test]
    fn json_is_one_valid_line() {
        let t = timings_from_ticks(&["start", "a", "b"], &[0, 1000, 3000], 0.001, 0);
        let json = t.to_json();
        assert!(!json.contains('\n'));
        let v: serde_json::Value = serde_json::from_str(&json).expect("json");
        assert!((v["pass_timings_ms"]["b"].as_f64().unwrap() - 2.0).abs() < 1e-9);
    }

    #[test]
    fn too_few_marks_yield_empty_timings() {
        assert!(timings_from_ticks(&["start"], &[5], 1.0, 0).passes.is_empty());
    }
}
