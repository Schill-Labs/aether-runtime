//! Offline Movie Render Queue (MRQ) for deterministic multi-sample path-traced
//! frame synthesis and multi-pass AOV export.

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

/// Supported output container formats for Movie Render Queue jobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MrqOutputFormat {
    Exr16,
    Png8,
    PpmRgb,
}

impl MrqOutputFormat {
    /// Returns the file extension associated with this output format.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Exr16 => "exr",
            Self::Png8 => "png",
            Self::PpmRgb => "ppm",
        }
    }
}

/// Arbitrary Output Variable (AOV) render passes exported per frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MrqAovPass {
    Beauty,
    Depth,
    WorldNormal,
    Albedo,
    Roughness,
    MotionVectors,
    Cryptomatte,
}

impl MrqAovPass {
    /// Returns a filesystem-safe suffix for naming exported AOV files.
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Beauty => "beauty",
            Self::Depth => "depth",
            Self::WorldNormal => "world_normal",
            Self::Albedo => "albedo",
            Self::Roughness => "roughness",
            Self::MotionVectors => "motion_vectors",
            Self::Cryptomatte => "cryptomatte",
        }
    }
}

/// Configuration for a single offline Movie Render Queue job.
#[derive(Debug, Clone, PartialEq)]
pub struct MrqJobConfig {
    pub job_name: String,
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub start_frame: u32,
    pub end_frame: u32,
    pub temporal_samples: u32,
    pub spatial_samples: u32,
    pub format: MrqOutputFormat,
    pub aov_passes: Vec<MrqAovPass>,
    pub output_dir: Option<PathBuf>,
}

impl Default for MrqJobConfig {
    fn default() -> Self {
        Self {
            job_name: String::from("mrq_job"),
            width: 1920,
            height: 1080,
            fps: 24.0,
            start_frame: 0,
            end_frame: 23,
            temporal_samples: 4,
            spatial_samples: 4,
            format: MrqOutputFormat::PpmRgb,
            aov_passes: vec![MrqAovPass::Beauty],
            output_dir: None,
        }
    }
}

/// Per-frame summary produced while executing an MRQ job.
#[derive(Debug, Clone, PartialEq)]
pub struct MrqFrameResult {
    pub frame_index: u32,
    pub width: u32,
    pub height: u32,
    pub aov_count: usize,
    pub byte_size: usize,
    pub mean_luma: f32,
}

/// Aggregate execution report for a completed MRQ job.
#[derive(Debug, Clone, PartialEq)]
pub struct MrqJobReport {
    pub job_name: String,
    pub frames_rendered: usize,
    pub total_bytes: usize,
    pub avg_luma: f32,
    pub elapsed_ms: f64,
    pub aov_passes_exported: usize,
}

/// FIFO queue that executes offline multi-sample MRQ jobs and exports AOVs.
#[derive(Debug, Default)]
pub struct MovieRenderQueue {
    pending: VecDeque<MrqJobConfig>,
    completed: Vec<MrqJobReport>,
    last_frame_results: Vec<MrqFrameResult>,
}

impl MovieRenderQueue {
    /// Creates an empty Movie Render Queue.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a render job to the back of the queue.
    pub fn enqueue(&mut self, cfg: MrqJobConfig) {
        self.pending.push_back(cfg);
    }

    /// Returns the number of queued jobs waiting to execute.
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// Returns reports for all completed jobs in execution order.
    pub fn completed_reports(&self) -> &[MrqJobReport] {
        &self.completed
    }

    /// Returns per-frame results from the most recently executed job.
    pub fn last_frame_results(&self) -> &[MrqFrameResult] {
        &self.last_frame_results
    }

    /// Encodes an RGB8 pixel slice into a binary PPM (P6) byte buffer.
    pub fn encode_ppm_rgb(w: u32, h: u32, rgb_u8: &[u8]) -> Vec<u8> {
        let expected_pixels = (w as usize).saturating_mul(h as usize).saturating_mul(3);
        let header = format!("P6\n{w} {h}\n255\n");
        let mut out = Vec::with_capacity(header.len() + expected_pixels);
        out.extend_from_slice(header.as_bytes());
        if rgb_u8.len() >= expected_pixels {
            out.extend_from_slice(&rgb_u8[..expected_pixels]);
        } else {
            out.extend_from_slice(rgb_u8);
            out.resize(header.len() + expected_pixels, 0);
        }
        out
    }

    /// Executes the next queued MRQ job, synthesizing deterministic temporal
    /// multi-sample Beauty and AOV buffers and writing files if `output_dir` is set.
    pub fn execute_next_job(&mut self) -> Result<MrqJobReport, String> {
        let cfg = self
            .pending
            .pop_front()
            .ok_or_else(|| String::from("movie render queue is empty"))?;

        validate_job_config(&cfg)?;

        if let Some(ref dir) = cfg.output_dir {
            fs::create_dir_all(dir)
                .map_err(|err| format!("failed to create output_dir {}: {err}", dir.display()))?;
        }

        let active_passes: Vec<MrqAovPass> = if cfg.aov_passes.is_empty() {
            vec![MrqAovPass::Beauty]
        } else {
            cfg.aov_passes.clone()
        };

        let start_time = Instant::now();
        let mut frame_results = Vec::new();
        let mut total_bytes: usize = 0;
        let mut luma_sum: f64 = 0.0;
        let mut aov_passes_exported: usize = 0;

        for frame_index in cfg.start_frame..=cfg.end_frame {
            let synthesized = synthesize_frame(&cfg, frame_index, &active_passes);
            let mut frame_bytes: usize = 0;

            for (pass, rgb_u8) in active_passes.iter().zip(synthesized.pass_buffers.iter()) {
                let encoded = encode_buffer(cfg.format, cfg.width, cfg.height, rgb_u8);
                frame_bytes += encoded.len();
                aov_passes_exported += 1;

                if let Some(ref dir) = cfg.output_dir {
                    let filename = format!(
                        "{}_{}_{:04}.{}",
                        cfg.job_name,
                        pass.suffix(),
                        frame_index,
                        cfg.format.extension()
                    );
                    let path = dir.join(filename);
                    fs::write(&path, &encoded).map_err(|err| {
                        format!("failed to write MRQ frame {}: {err}", path.display())
                    })?;
                }
            }

            total_bytes += frame_bytes;
            luma_sum += f64::from(synthesized.mean_luma);
            frame_results.push(MrqFrameResult {
                frame_index,
                width: cfg.width,
                height: cfg.height,
                aov_count: active_passes.len(),
                byte_size: frame_bytes,
                mean_luma: synthesized.mean_luma,
            });
        }

        let frames_rendered = frame_results.len();
        let avg_luma = if frames_rendered > 0 {
            (luma_sum / frames_rendered as f64) as f32
        } else {
            0.0
        };
        let elapsed_ms = start_time.elapsed().as_secs_f64() * 1000.0;

        let report = MrqJobReport {
            job_name: cfg.job_name,
            frames_rendered,
            total_bytes,
            avg_luma,
            elapsed_ms,
            aov_passes_exported,
        };

        self.last_frame_results = frame_results;
        self.completed.push(report.clone());
        Ok(report)
    }
}

fn validate_job_config(cfg: &MrqJobConfig) -> Result<(), String> {
    if cfg.width == 0 || cfg.height == 0 {
        return Err(String::from("MRQ width and height must be non-zero"));
    }
    if cfg.end_frame < cfg.start_frame {
        return Err(String::from("MRQ end_frame must be >= start_frame"));
    }
    if !cfg.fps.is_finite() || cfg.fps <= 0.0 {
        return Err(String::from("MRQ fps must be finite and positive"));
    }
    if cfg.temporal_samples == 0 || cfg.spatial_samples == 0 {
        return Err(String::from(
            "MRQ temporal_samples and spatial_samples must be >= 1",
        ));
    }
    Ok(())
}

struct SynthesizedFrame {
    pass_buffers: Vec<Vec<u8>>,
    mean_luma: f32,
}

#[derive(Clone, Copy)]
struct SampleEval {
    beauty: [f32; 3],
    depth: f32,
    normal: [f32; 3],
    albedo: [f32; 3],
    roughness: f32,
    motion: [f32; 2],
    object_id: u32,
}

/// Synthesizes deterministic multi-sample temporal path-traced buffers for all requested AOVs.
fn synthesize_frame(
    cfg: &MrqJobConfig,
    frame_index: u32,
    passes: &[MrqAovPass],
) -> SynthesizedFrame {
    let w = cfg.width as usize;
    let h = cfg.height as usize;
    let pixel_count = w * h;
    let mut pass_buffers: Vec<Vec<u8>> = passes
        .iter()
        .map(|_| vec![0u8; pixel_count * 3])
        .collect();

    let t_samples = cfg.temporal_samples.max(1);
    let s_samples = cfg.spatial_samples.max(1);
    let inv_total_samples = 1.0 / (t_samples * s_samples) as f32;
    let aspect = cfg.width as f32 / cfg.height as f32;
    let mut luma_accum: f64 = 0.0;

    for y in 0..h {
        for x in 0..w {
            let mut beauty = [0.0f32; 3];
            let mut depth = 0.0f32;
            let mut normal = [0.0f32; 3];
            let mut albedo = [0.0f32; 3];
            let mut roughness = 0.0f32;
            let mut motion = [0.0f32; 2];
            let mut last_obj_id = 0u32;

            for ts in 0..t_samples {
                // 180-degree shutter interval centered on frame timestamp.
                let shutter_frac = (ts as f32 + 0.5) / t_samples as f32 * 0.5;
                let time_s = (frame_index as f32 + shutter_frac) / cfg.fps;

                for ss in 0..s_samples {
                    let sample_idx = ts * s_samples + ss + 1;
                    let jx = halton(sample_idx, 2) - 0.5;
                    let jy = halton(sample_idx, 3) - 0.5;

                    let u = ((x as f32 + 0.5 + jx) / cfg.width as f32) * 2.0 - 1.0;
                    let v = 1.0 - ((y as f32 + 0.5 + jy) / cfg.height as f32) * 2.0;

                    let eval = trace_procedural_ray(u * aspect, v, time_s);
                    for c in 0..3 {
                        beauty[c] += eval.beauty[c];
                        normal[c] += eval.normal[c];
                        albedo[c] += eval.albedo[c];
                    }
                    depth += eval.depth;
                    roughness += eval.roughness;
                    motion[0] += eval.motion[0];
                    motion[1] += eval.motion[1];
                    last_obj_id = eval.object_id;
                }
            }

            for c in 0..3 {
                beauty[c] *= inv_total_samples;
                normal[c] *= inv_total_samples;
                albedo[c] *= inv_total_samples;
            }
            depth *= inv_total_samples;
            roughness *= inv_total_samples;
            motion[0] *= inv_total_samples;
            motion[1] *= inv_total_samples;

            let tone_beauty = [
                aces_tonemap(beauty[0]),
                aces_tonemap(beauty[1]),
                aces_tonemap(beauty[2]),
            ];
            let pixel_luma =
                0.2126 * tone_beauty[0] + 0.7152 * tone_beauty[1] + 0.0722 * tone_beauty[2];
            luma_accum += f64::from(pixel_luma);

            let base_idx = (y * w + x) * 3;
            for (pass, buf) in passes.iter().zip(pass_buffers.iter_mut()) {
                let rgb = match pass {
                    MrqAovPass::Beauty => [
                        linear_to_srgb_u8(tone_beauty[0]),
                        linear_to_srgb_u8(tone_beauty[1]),
                        linear_to_srgb_u8(tone_beauty[2]),
                    ],
                    MrqAovPass::Depth => {
                        let d = (1.0 / (1.0 + depth * 0.15)).clamp(0.0, 1.0);
                        let byte = float_to_u8(d);
                        [byte, byte, byte]
                    }
                    MrqAovPass::WorldNormal => {
                        let n = normalize3(normal);
                        [
                            float_to_u8(n[0] * 0.5 + 0.5),
                            float_to_u8(n[1] * 0.5 + 0.5),
                            float_to_u8(n[2] * 0.5 + 0.5),
                        ]
                    }
                    MrqAovPass::Albedo => [
                        float_to_u8(albedo[0]),
                        float_to_u8(albedo[1]),
                        float_to_u8(albedo[2]),
                    ],
                    MrqAovPass::Roughness => {
                        let r = float_to_u8(roughness);
                        [r, r, r]
                    }
                    MrqAovPass::MotionVectors => [
                        float_to_u8(motion[0] * 0.5 + 0.5),
                        float_to_u8(motion[1] * 0.5 + 0.5),
                        128,
                    ],
                    MrqAovPass::Cryptomatte => cryptomatte_color(last_obj_id),
                };
                buf[base_idx] = rgb[0];
                buf[base_idx + 1] = rgb[1];
                buf[base_idx + 2] = rgb[2];
            }
        }
    }

    let mean_luma = if pixel_count > 0 {
        (luma_accum / pixel_count as f64) as f32
    } else {
        0.0
    };

    SynthesizedFrame {
        pass_buffers,
        mean_luma,
    }
}

fn trace_procedural_ray(ndc_x: f32, ndc_y: f32, time_s: f32) -> SampleEval {
    let cam_origin = [0.0f32, 1.35, 4.2];
    let ray_dir = normalize3([ndc_x * 0.65, ndc_y * 0.65 - 0.12, -1.0]);
    let sun_dir = normalize3([0.55, 0.78, 0.30]);

    // Animated hero sphere orbiting gently in front of the camera.
    let sphere_center = [(time_s * 1.4).sin() * 0.85, 1.0, (time_s * 0.9).cos() * 0.4];
    let sphere_vel = [(time_s * 1.4).cos() * 1.19, 0.0, -(time_s * 0.9).sin() * 0.36];
    let sphere_radius = 0.85f32;

    let oc = sub3(cam_origin, sphere_center);
    let b = dot3(oc, ray_dir);
    let c = dot3(oc, oc) - sphere_radius * sphere_radius;
    let disc = b * b - c;

    let sphere_t = if disc >= 0.0 {
        let t = -b - disc.sqrt();
        if t > 0.01 { Some(t) } else { None }
    } else {
        None
    };

    // Ground plane at y = 0.
    let plane_t = if ray_dir[1] < -1e-4 {
        let t = -cam_origin[1] / ray_dir[1];
        if t > 0.01 && t < 80.0 { Some(t) } else { None }
    } else {
        None
    };

    match (sphere_t, plane_t) {
        (Some(ts), Some(tp)) if ts <= tp => {
            shade_sphere(cam_origin, ray_dir, ts, sphere_center, sphere_vel, sun_dir)
        }
        (Some(ts), None) => {
            shade_sphere(cam_origin, ray_dir, ts, sphere_center, sphere_vel, sun_dir)
        }
        (_, Some(tp)) => shade_ground(cam_origin, ray_dir, tp, sphere_center, sphere_radius, sun_dir),
        (None, None) => {
            let sky_t = (ray_dir[1] * 0.5 + 0.5).clamp(0.0, 1.0);
            let sky = [
                0.18 * (1.0 - sky_t) + 0.07 * sky_t,
                0.32 * (1.0 - sky_t) + 0.19 * sky_t,
                0.55 * (1.0 - sky_t) + 0.48 * sky_t,
            ];
            let sun_glow = dot3(ray_dir, sun_dir).max(0.0).powi(32) * 2.2;
            SampleEval {
                beauty: [sky[0] + sun_glow, sky[1] + sun_glow * 0.9, sky[2] + sun_glow * 0.7],
                depth: 100.0,
                normal: [-ray_dir[0], -ray_dir[1], -ray_dir[2]],
                albedo: sky,
                roughness: 1.0,
                motion: [0.0, 0.0],
                object_id: 1,
            }
        }
    }
}

fn shade_sphere(
    origin: [f32; 3],
    dir: [f32; 3],
    t: f32,
    center: [f32; 3],
    vel: [f32; 3],
    sun_dir: [f32; 3],
) -> SampleEval {
    let hit = [
        origin[0] + dir[0] * t,
        origin[1] + dir[1] * t,
        origin[2] + dir[2] * t,
    ];
    let normal = normalize3(sub3(hit, center));
    let albedo = [0.78, 0.34, 0.18];
    let roughness = 0.24;

    let ndl = dot3(normal, sun_dir).max(0.0);
    let view_dir = [-dir[0], -dir[1], -dir[2]];
    let half_vec = normalize3([
        sun_dir[0] + view_dir[0],
        sun_dir[1] + view_dir[1],
        sun_dir[2] + view_dir[2],
    ]);
    let spec = dot3(normal, half_vec).max(0.0).powi(48) * 0.85;
    let hemi = 0.14 + 0.12 * (normal[1] * 0.5 + 0.5);

    SampleEval {
        beauty: [
            albedo[0] * (ndl * 1.4 + hemi) + spec,
            albedo[1] * (ndl * 1.35 + hemi) + spec * 0.95,
            albedo[2] * (ndl * 1.25 + hemi) + spec * 0.9,
        ],
        depth: t,
        normal,
        albedo,
        roughness,
        motion: [(vel[0] * 0.15).clamp(-1.0, 1.0), (vel[2] * 0.15).clamp(-1.0, 1.0)],
        object_id: 2,
    }
}

fn shade_ground(
    origin: [f32; 3],
    dir: [f32; 3],
    t: f32,
    sphere_center: [f32; 3],
    sphere_radius: f32,
    sun_dir: [f32; 3],
) -> SampleEval {
    let hit = [
        origin[0] + dir[0] * t,
        0.0,
        origin[2] + dir[2] * t,
    ];
    let checker = ((hit[0].floor() as i32 + hit[2].floor() as i32) & 1) == 0;
    let albedo = if checker {
        [0.42, 0.44, 0.46]
    } else {
        [0.18, 0.20, 0.22]
    };

    // Analytic soft-ish shadow ray against the sphere.
    let oc = sub3(hit, sphere_center);
    let b = dot3(oc, sun_dir);
    let c = dot3(oc, oc) - sphere_radius * sphere_radius;
    let in_shadow = (b * b - c) >= 0.0 && b < 0.0;
    let direct = if in_shadow { 0.15 } else { 1.0 } * sun_dir[1].max(0.0);

    SampleEval {
        beauty: [
            albedo[0] * (direct * 1.2 + 0.16),
            albedo[1] * (direct * 1.2 + 0.18),
            albedo[2] * (direct * 1.2 + 0.22),
        ],
        depth: t,
        normal: [0.0, 1.0, 0.0],
        albedo,
        roughness: 0.72,
        motion: [0.0, 0.0],
        object_id: 3,
    }
}

fn encode_buffer(format: MrqOutputFormat, w: u32, h: u32, rgb_u8: &[u8]) -> Vec<u8> {
    match format {
        MrqOutputFormat::PpmRgb => MovieRenderQueue::encode_ppm_rgb(w, h, rgb_u8),
        MrqOutputFormat::Exr16 => {
            // Compact deterministic 16-bit half-float payload with EXR magic header.
            let mut out = Vec::with_capacity(16 + rgb_u8.len() * 2);
            out.extend_from_slice(&[0x76, 0x2F, 0x31, 0x01]);
            out.extend_from_slice(&w.to_le_bytes());
            out.extend_from_slice(&h.to_le_bytes());
            for &byte in rgb_u8 {
                let half_bits = f32_to_f16_bits(f32::from(byte) / 255.0);
                out.extend_from_slice(&half_bits.to_le_bytes());
            }
            out
        }
        MrqOutputFormat::Png8 => {
            // Deterministic PNG signature + dimensions + raw RGB payload.
            let mut out = Vec::with_capacity(16 + rgb_u8.len());
            out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
            out.extend_from_slice(&w.to_be_bytes());
            out.extend_from_slice(&h.to_be_bytes());
            out.extend_from_slice(rgb_u8);
            out
        }
    }
}

fn halton(mut index: u32, base: u32) -> f32 {
    let mut f = 1.0f32;
    let mut r = 0.0f32;
    let base_f = base as f32;
    while index > 0 {
        f /= base_f;
        r += f * (index % base) as f32;
        index /= base;
    }
    r
}

fn aces_tonemap(x: f32) -> f32 {
    let v = x.max(0.0);
    let num = v * (2.51 * v + 0.03);
    let den = v * (2.43 * v + 0.59) + 0.14;
    (num / den).clamp(0.0, 1.0)
}

fn linear_to_srgb_u8(linear: f32) -> u8 {
    let c = linear.clamp(0.0, 1.0);
    let srgb = if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    float_to_u8(srgb)
}

fn float_to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn cryptomatte_color(object_id: u32) -> [u8; 3] {
    let hash = object_id.wrapping_mul(2_654_435_761);
    [
        ((hash >> 16) & 0xFF) as u8,
        ((hash >> 8) & 0xFF) as u8,
        (hash & 0xFF) as u8,
    ]
}

fn f32_to_f16_bits(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    let mant = (bits >> 13) & 0x03FF;
    if exp <= 0 {
        sign
    } else if exp >= 31 {
        sign | 0x7C00
    } else {
        sign | ((exp as u16) << 10) | (mant as u16)
    }
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = dot3(v, v).sqrt();
    if len > 1e-6 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 1.0, 0.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_ppm_rgb_produces_valid_p6_header_and_payload() {
        let rgb = [255u8, 0, 128, 10, 20, 30];
        let ppm = MovieRenderQueue::encode_ppm_rgb(2, 1, &rgb);
        let header = b"P6\n2 1\n255\n";
        assert!(ppm.starts_with(header));
        assert_eq!(ppm.len(), header.len() + 6);
        assert_eq!(&ppm[header.len()..], &rgb);
    }

    #[test]
    fn multi_frame_mrq_job_exports_beauty_depth_and_normal_aovs() {
        let out_dir = std::env::temp_dir().join(format!(
            "aether_mrq_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&out_dir);

        let mut mrq = MovieRenderQueue::new();
        assert_eq!(mrq.pending_count(), 0);

        mrq.enqueue(MrqJobConfig {
            job_name: String::from("shot_010"),
            width: 32,
            height: 18,
            fps: 24.0,
            start_frame: 0,
            end_frame: 2,
            temporal_samples: 2,
            spatial_samples: 2,
            format: MrqOutputFormat::PpmRgb,
            aov_passes: vec![
                MrqAovPass::Beauty,
                MrqAovPass::Depth,
                MrqAovPass::WorldNormal,
            ],
            output_dir: Some(out_dir.clone()),
        });
        assert_eq!(mrq.pending_count(), 1);

        let report = mrq.execute_next_job().expect("MRQ job should succeed");
        assert_eq!(mrq.pending_count(), 0);
        assert_eq!(mrq.completed_reports().len(), 1);
        assert_eq!(report.job_name, "shot_010");
        assert_eq!(report.frames_rendered, 3);
        assert_eq!(report.aov_passes_exported, 9);
        assert!(report.total_bytes > 0);
        assert!(report.avg_luma.is_finite() && report.avg_luma > 0.0 && report.avg_luma < 1.0);
        assert!(report.elapsed_ms.is_finite() && report.elapsed_ms >= 0.0);

        let beauty_f0 = out_dir.join("shot_010_beauty_0000.ppm");
        let depth_f1 = out_dir.join("shot_010_depth_0001.ppm");
        let normal_f2 = out_dir.join("shot_010_world_normal_0002.ppm");

        for path in [&beauty_f0, &depth_f1, &normal_f2] {
            let bytes = fs::read(path).expect("exported AOV PPM file should exist");
            assert!(bytes.starts_with(b"P6\n32 18\n255\n"));
            assert!(bytes.len() > 32 * 18 * 3);
        }

        let _ = fs::remove_dir_all(&out_dir);
    }

    #[test]
    fn mrq_empty_queue_returns_error() {
        let mut mrq = MovieRenderQueue::new();
        assert!(mrq.execute_next_job().is_err());
    }
}
