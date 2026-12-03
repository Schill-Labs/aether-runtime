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
