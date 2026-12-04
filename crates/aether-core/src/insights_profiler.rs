//! Engine frame insights profiler with bounded ring-buffer history,
//! percentile statistics, Chrome Trace Event JSON export, and CSV export.

use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

/// Maximum number of frames retained in [`InsightsProfiler`].
pub const MAX_INSIGHT_FRAMES: usize = 240;

/// Single hierarchical CPU profiler scope sample captured during a frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProfilerScopeSample {
    pub name: String,
    pub category: String,
    pub depth: u8,
    pub start_us: f64,
    pub duration_us: f64,
    pub thread_id: u32,
}

/// GPU render-pass timing sample in milliseconds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GpuPassTiming {
    pub pass_name: String,
    pub duration_ms: f32,
}

/// Per-category VRAM usage and budget breakdown in megabytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VramCategoryBudget {
    pub textures_mb: f32,
    pub geometry_mb: f32,
    pub rt_accel_mb: f32,
    pub render_targets_mb: f32,
    pub vfx_fluids_mb: f32,
    pub budget_mb: f32,
}

impl VramCategoryBudget {
    /// Total VRAM consumed across all tracked categories in megabytes.
    pub fn total_used_mb(&self) -> f32 {
        self.textures_mb
            + self.geometry_mb
            + self.rt_accel_mb
            + self.render_targets_mb
            + self.vfx_fluids_mb
    }

    /// Percentage of `budget_mb` currently consumed (`0.0` when `budget_mb <= 0.0`).
    pub fn utilization_pct(&self) -> f32 {
        if self.budget_mb <= 0.0 {
            0.0
        } else {
            (self.total_used_mb() / self.budget_mb) * 100.0
        }
    }
}

/// Complete telemetry record captured for a single rendered frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameInsightRecord {
    pub frame_index: u64,
    pub cpu_ms: f32,
    pub gpu_ms: f32,
    pub draw_calls: u32,
    pub meshlets: u32,
    pub triangles: u64,
    pub vram: VramCategoryBudget,
    pub cpu_scopes: Vec<ProfilerScopeSample>,
    pub gpu_passes: Vec<GpuPassTiming>,
}

/// Aggregated performance summary computed across captured frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InsightsSummary {
    pub avg_fps: f32,
    pub p95_frame_ms: f32,
    pub p99_frame_ms: f32,
    pub avg_cpu_ms: f32,
    pub avg_gpu_ms: f32,
    pub peak_vram_mb: f32,
    pub frames_captured: usize,
}

/// Bounded ring-buffer profiler storing up to [`MAX_INSIGHT_FRAMES`] frames.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InsightsProfiler {
    frames: Vec<FrameInsightRecord>,
    max_frames: usize,
}

impl Default for InsightsProfiler {
    fn default() -> Self {
        Self::new()
    }
}

impl InsightsProfiler {
    /// Creates a new profiler with the default 240-frame ring buffer capacity.
    pub fn new() -> Self {
        Self {
            frames: Vec::with_capacity(MAX_INSIGHT_FRAMES),
            max_frames: MAX_INSIGHT_FRAMES,
        }
    }

    /// Records a frame insight entry, evicting the oldest entry when at capacity.
    pub fn record_frame(&mut self, rec: FrameInsightRecord) {
        if self.max_frames == 0 {
            return;
        }
        if self.frames.len() >= self.max_frames {
            let overflow = self.frames.len() + 1 - self.max_frames;
            self.frames.drain(0..overflow);
        }
        self.frames.push(rec);
    }

    /// Generates and records a deterministic synthetic frame for previews,
    /// profiling UI demos, and headless benchmarks.
    pub fn record_synthetic_frame(
        &mut self,
        frame_idx: u64,
        entity_count: usize,
        preset_name: &str,
    ) {
        let preset_scale = match preset_name {
            "Cinematics" | "cinematics" | "Ultra" | "ultra" => 1.35_f32,
            "WorldBuilding" | "world_building" | "World" | "world" => 1.20_f32,
            "PerformanceProfiling" | "performance" | "Low" | "low" => 0.85_f32,
            _ => 1.0_f32,
        };

        let entity_k = (entity_count.max(1) as f32) / 1000.0;
        let phase = ((frame_idx % 60) as f32 / 60.0) * std::f32::consts::TAU;
        let jitter = 1.0 + 0.08 * phase.sin();

        let sim_ms = (1.2 + entity_k * 0.45) * jitter;
        let phys_ms = (0.9 + entity_k * 0.35) * jitter;
        let encode_ms = (1.1 + entity_k * 0.20) * preset_scale * jitter;
        let ui_ms = 0.45;
        let cpu_ms = sim_ms + phys_ms + encode_ms + ui_ms;

        let shadow_ms = (1.4 + entity_k * 0.25) * preset_scale * jitter;
        let gbuffer_ms = (2.1 + entity_k * 0.40) * preset_scale * jitter;
        let lighting_ms = (2.4 + entity_k * 0.15) * preset_scale * jitter;
        let post_ms = 0.9 * preset_scale;
        let gpu_ui_ms = 0.35;
        let gpu_ms = shadow_ms + gbuffer_ms + lighting_ms + post_ms + gpu_ui_ms;

        let draw_calls = ((entity_count as u32) / 4).saturating_add(64);
        let meshlets = draw_calls.saturating_mul(16);
        let triangles = u64::from(meshlets).saturating_mul(96);

        let vram = VramCategoryBudget {
            textures_mb: (512.0 + entity_k * 48.0) * preset_scale,
            geometry_mb: (180.0 + entity_k * 32.0) * preset_scale,
            rt_accel_mb: (96.0 + entity_k * 18.0) * preset_scale,
            render_targets_mb: 320.0 * preset_scale,
            vfx_fluids_mb: (64.0 + entity_k * 8.0) * preset_scale,
            budget_mb: 8192.0,
        };

        let sim_us = f64::from(sim_ms) * 1000.0;
        let phys_us = f64::from(phys_ms) * 1000.0;
        let encode_us = f64::from(encode_ms) * 1000.0;
        let ui_us = f64::from(ui_ms) * 1000.0;
        let total_cpu_us = sim_us + phys_us + encode_us + ui_us;

        let cpu_scopes = vec![
            ProfilerScopeSample {
                name: format!("Frame[{preset_name}]"),
                category: "frame".to_string(),
                depth: 0,
                start_us: 0.0,
                duration_us: total_cpu_us,
                thread_id: 1,
            },
            ProfilerScopeSample {
                name: "SimulationStep".to_string(),
                category: "sim".to_string(),
                depth: 1,
                start_us: 0.0,
                duration_us: sim_us,
                thread_id: 1,
            },
            ProfilerScopeSample {
                name: "PhysicsSolve".to_string(),
                category: "physics".to_string(),
                depth: 1,
                start_us: sim_us,
                duration_us: phys_us,
                thread_id: 2,
            },
            ProfilerScopeSample {
                name: "RenderEncode".to_string(),
                category: "render".to_string(),
                depth: 1,
                start_us: sim_us + phys_us,
                duration_us: encode_us,
                thread_id: 1,
            },
            ProfilerScopeSample {
                name: "StudioUi".to_string(),
                category: "ui".to_string(),
                depth: 1,
                start_us: sim_us + phys_us + encode_us,
                duration_us: ui_us,
                thread_id: 1,
            },
        ];

        let gpu_passes = vec![
            GpuPassTiming {
                pass_name: "ShadowCascades".to_string(),
                duration_ms: shadow_ms,
            },
            GpuPassTiming {
                pass_name: "GBufferMeshlets".to_string(),
                duration_ms: gbuffer_ms,
            },
            GpuPassTiming {
                pass_name: "DeferredLighting".to_string(),
                duration_ms: lighting_ms,
            },
            GpuPassTiming {
                pass_name: "PostProcess".to_string(),
                duration_ms: post_ms,
            },
            GpuPassTiming {
                pass_name: "UiComposite".to_string(),
                duration_ms: gpu_ui_ms,
            },
        ];

        self.record_frame(FrameInsightRecord {
            frame_index: frame_idx,
            cpu_ms,
            gpu_ms,
            draw_calls,
            meshlets,
            triangles,
            vram,
            cpu_scopes,
            gpu_passes,
        });
    }

    /// Returns the most recently recorded frame, if any.
    pub fn latest(&self) -> Option<&FrameInsightRecord> {
        self.frames.last()
    }

    /// Returns all currently buffered frames in chronological order.
    pub fn frames(&self) -> &[FrameInsightRecord] {
        &self.frames
    }

    /// Computes aggregate frame-time, FPS, percentile, and peak VRAM metrics.
    pub fn summary(&self) -> InsightsSummary {
        let count = self.frames.len();
        if count == 0 {
            return InsightsSummary::default();
        }

        let mut frame_times = Vec::with_capacity(count);
        let mut cpu_sum = 0.0_f64;
        let mut gpu_sum = 0.0_f64;
        let mut frame_sum = 0.0_f64;
        let mut peak_vram_mb = 0.0_f32;

        for frame in &self.frames {
            let frame_ms = frame.cpu_ms.max(frame.gpu_ms);
            frame_times.push(frame_ms);
            cpu_sum += f64::from(frame.cpu_ms);
            gpu_sum += f64::from(frame.gpu_ms);
            frame_sum += f64::from(frame_ms);
            peak_vram_mb = peak_vram_mb.max(frame.vram.total_used_mb());
        }

        frame_times.sort_by(f32::total_cmp);

        let n = count as f64;
        let avg_cpu_ms = (cpu_sum / n) as f32;
        let avg_gpu_ms = (gpu_sum / n) as f32;
        let avg_frame_ms = (frame_sum / n) as f32;
        let avg_fps = if avg_frame_ms > 0.0 {
            1000.0 / avg_frame_ms
        } else {
            0.0
        };

        InsightsSummary {
            avg_fps,
            p95_frame_ms: percentile_nearest_rank(&frame_times, 0.95),
            p99_frame_ms: percentile_nearest_rank(&frame_times, 0.99),
            avg_cpu_ms,
            avg_gpu_ms,
            peak_vram_mb,
            frames_captured: count,
        }
    }

    /// Exports all captured CPU scopes and GPU passes as valid Chrome Trace Event JSON
    /// (`{"traceEvents":[...]}`) compatible with `chrome://tracing` and Perfetto.
    pub fn export_chrome_trace_json(&self) -> String {
        #[derive(Serialize)]
        struct TraceArgs {
            frame_index: u64,
            depth: u8,
        }

        #[derive(Serialize)]
        struct ChromeTraceEvent<'a> {
            name: &'a str,
            cat: &'a str,
            ph: &'static str,
            ts: f64,
            dur: f64,
            pid: u32,
            tid: u32,
            args: TraceArgs,
        }

        #[derive(Serialize)]
        struct ChromeTraceDoc<'a> {
            #[serde(rename = "traceEvents")]
            trace_events: Vec<ChromeTraceEvent<'a>>,
        }

        let mut events = Vec::new();
        let mut timeline_cursor_us = 0.0_f64;

        for frame in &self.frames {
            for scope in &frame.cpu_scopes {
                events.push(ChromeTraceEvent {
                    name: &scope.name,
                    cat: &scope.category,
                    ph: "X",
                    ts: timeline_cursor_us + scope.start_us,
                    dur: scope.duration_us.max(0.0),
                    pid: 1,
                    tid: scope.thread_id,
                    args: TraceArgs {
                        frame_index: frame.frame_index,
                        depth: scope.depth,
                    },
                });
            }

            let mut gpu_offset_us = 0.0_f64;
            for pass in &frame.gpu_passes {
                let dur_us = (f64::from(pass.duration_ms) * 1000.0).max(0.0);
                events.push(ChromeTraceEvent {
                    name: &pass.pass_name,
                    cat: "gpu",
                    ph: "X",
                    ts: timeline_cursor_us + gpu_offset_us,
                    dur: dur_us,
                    pid: 2,
                    tid: 1,
                    args: TraceArgs {
                        frame_index: frame.frame_index,
                        depth: 0,
                    },
                });
                gpu_offset_us += dur_us;
            }

            let frame_span_us = f64::from(frame.cpu_ms.max(frame.gpu_ms)).max(0.001) * 1000.0;
            timeline_cursor_us += frame_span_us;
        }

        let doc = ChromeTraceDoc {
            trace_events: events,
        };
        serde_json::to_string(&doc).unwrap_or_else(|_| r#"{"traceEvents":[]}"#.to_string())
    }

    /// Exports captured frame metrics as RFC-4180 CSV with a header row.
    pub fn export_csv(&self) -> String {
        let mut out = String::from(
            "frame_index,cpu_ms,gpu_ms,draw_calls,meshlets,triangles,vram_used_mb,vram_budget_mb,vram_utilization_pct\n",
        );
        for frame in &self.frames {
            let _ = writeln!(
                out,
                "{},{:.3},{:.3},{},{},{},{:.2},{:.2},{:.2}",
                frame.frame_index,
                frame.cpu_ms,
                frame.gpu_ms,
                frame.draw_calls,
                frame.meshlets,
                frame.triangles,
                frame.vram.total_used_mb(),
                frame.vram.budget_mb,
                frame.vram.utilization_pct(),
            );
        }
        out
    }
}

fn percentile_nearest_rank(sorted: &[f32], quantile: f64) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = ((sorted.len() as f64) * quantile).ceil() as usize;
    let idx = rank.saturating_sub(1).min(sorted.len() - 1);
    sorted[idx]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn make_record(frame_index: u64, cpu_ms: f32, gpu_ms: f32, textures_mb: f32) -> FrameInsightRecord {
        FrameInsightRecord {
            frame_index,
            cpu_ms,
            gpu_ms,
            draw_calls: 120,
            meshlets: 1920,
            triangles: 184_320,
            vram: VramCategoryBudget {
                textures_mb,
                geometry_mb: 100.0,
                rt_accel_mb: 50.0,
                render_targets_mb: 200.0,
                vfx_fluids_mb: 50.0,
                budget_mb: 4000.0,
            },
            cpu_scopes: vec![ProfilerScopeSample {
                name: "Frame".to_string(),
                category: "frame".to_string(),
                depth: 0,
                start_us: 0.0,
                duration_us: f64::from(cpu_ms) * 1000.0,
                thread_id: 1,
            }],
            gpu_passes: vec![GpuPassTiming {
                pass_name: "Lighting".to_string(),
                duration_ms: gpu_ms,
            }],
        }
    }

    #[test]
    fn ring_buffer_enforces_240_frame_cap() {
        let mut profiler = InsightsProfiler::new();
        for idx in 0..300 {
            profiler.record_synthetic_frame(idx, 1000, "DefaultIde");
        }
        assert_eq!(profiler.frames().len(), MAX_INSIGHT_FRAMES);
        assert_eq!(profiler.frames().first().map(|f| f.frame_index), Some(60));
        assert_eq!(profiler.latest().map(|f| f.frame_index), Some(299));
        assert_eq!(profiler.summary().frames_captured, MAX_INSIGHT_FRAMES);
    }

    #[test]
    fn summary_computes_accurate_p95_p99_and_vram_peak() {
        let mut profiler = InsightsProfiler::new();
        for idx in 1..=100_u64 {
            let ms = idx as f32;
            profiler.record_frame(make_record(idx, ms * 0.5, ms, 500.0 + ms));
        }

        let summary = profiler.summary();
        assert_eq!(summary.frames_captured, 100);
        assert!((summary.p95_frame_ms - 95.0).abs() < 1e-4);
        assert!((summary.p99_frame_ms - 99.0).abs() < 1e-4);
        assert!((summary.avg_gpu_ms - 50.5).abs() < 1e-3);
        assert!((summary.avg_cpu_ms - 25.25).abs() < 1e-3);
        assert!((summary.avg_fps - (1000.0 / 50.5)).abs() < 1e-2);
        // Peak VRAM = (500 + 100) + 100 + 50 + 200 + 50 = 1000 MB
        assert!((summary.peak_vram_mb - 1000.0).abs() < 1e-3);

        let latest_vram = profiler.latest().expect("latest frame exists").vram;
        assert!((latest_vram.total_used_mb() - 1000.0).abs() < 1e-3);
        assert!((latest_vram.utilization_pct() - 25.0).abs() < 1e-3);
    }

    #[test]
    fn chrome_trace_json_parses_with_valid_events() {
        let mut profiler = InsightsProfiler::new();
        profiler.record_synthetic_frame(0, 2000, "Cinematics");
        profiler.record_synthetic_frame(1, 2000, "Cinematics");

        let json = profiler.export_chrome_trace_json();
        let parsed: Value = serde_json::from_str(&json).expect("valid Chrome Trace JSON");
        let events = parsed
            .get("traceEvents")
            .and_then(Value::as_array)
            .expect("traceEvents array");

        // 2 frames * (5 CPU scopes + 5 GPU passes) = 20 events.
        assert_eq!(events.len(), 20);
        assert!(events.iter().all(|ev| ev.get("ph") == Some(&Value::String("X".to_string()))));
        assert!(events.iter().any(|ev| ev.get("cat") == Some(&Value::String("gpu".to_string()))));
        assert!(events.iter().any(|ev| ev.get("name") == Some(&Value::String("SimulationStep".to_string()))));
    }

    #[test]
    fn csv_export_contains_header_and_rows() {
        let mut profiler = InsightsProfiler::new();
        profiler.record_frame(make_record(7, 4.25, 8.5, 600.0));
        profiler.record_frame(make_record(8, 5.0, 9.0, 700.0));

        let csv = profiler.export_csv();
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(
            lines[0],
            "frame_index,cpu_ms,gpu_ms,draw_calls,meshlets,triangles,vram_used_mb,vram_budget_mb,vram_utilization_pct"
        );
        assert!(lines[1].starts_with("7,4.250,8.500,120,1920,184320,1000.00,4000.00,25.00"));
        assert!(lines[2].starts_with("8,5.000,9.000,120,1920,184320,1100.00,4000.00,27.50"));
    }
}
