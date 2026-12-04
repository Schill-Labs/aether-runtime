//! Cross-platform Aether GPU Multi-FrameGen (2x & 4x) quality and speed benchmark on Vulkan & DX12.

use aether_render::{
    AetherFrameGen, Camera, IndexedMesh, Light, MeshInstance, RenderError, Renderer,
    TemporalInstance, Vertex,
};
use half::f16;
use serde_json::{json, Value};
use std::{error::Error, fs, path::PathBuf};

const SIZE: [u32; 2] = [1280, 720];
const SAMPLES: [u32; 6] = [8, 11, 14, 17, 20, 23];
const CAMERA_Z: f32 = 8.0;
const FOREGROUND_Z: f32 = 2.4;
const FOV_Y: f32 = 45.0;

#[derive(Clone, Copy)]
struct Pose {
    camera: [f32; 2],
    foreground: [f32; 2],
}

impl Pose {
    fn at(tick: f32) -> Self {
        Self {
            camera: [0.65 * (0.24 * tick).sin(), 0.18 * (0.18 * tick).cos()],
            foreground: [2.1 * (0.31 * tick).sin(), 0.47 * (0.27 * tick).cos()],
        }
    }

    fn camera(self) -> Camera {
        Camera {
            eye: [self.camera[0], self.camera[1], CAMERA_Z],
            target: [self.camera[0], self.camera[1], 0.0],
            fovy_deg: FOV_Y,
            ..Camera::default()
        }
    }
}

fn quad(left: f32, right: f32, bottom: f32, top: f32) -> IndexedMesh {
    IndexedMesh {
        vertices: [[left, bottom], [right, bottom], [right, top], [left, top]]
            .map(|[x, y]| Vertex {
                position: [x, y, 0.0],
                normal: [0.0, 0.0, 1.0],
            })
            .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
        emission: [0.0; 3],
    }
}

fn scene() -> (Vec<IndexedMesh>, Vec<TemporalInstance>) {
    let mut meshes = Vec::new();
    let mut instances = Vec::new();
    let mut add = |mesh, material| {
        instances.push(TemporalInstance {
            id: meshes.len() as u64 + 1,
            mesh: material,
        });
        meshes.push(mesh);
    };
    for (index, albedo) in [
        [0.94, 0.025, 0.015],
        [0.43, 0.035, 0.01],
        [0.8, 0.08, 0.015],
    ]
    .into_iter()
    .enumerate()
    {
        let left = -0.9 + index as f32 * 0.6;
        add(
            quad(left, left + 0.6, -0.9, 0.9),
            MeshInstance::dielectric([0.0, 0.0, FOREGROUND_Z], 1.0, albedo, 0.82),
        );
    }
    for y in -5i32..5 {
        for x in -8i32..8 {
            let albedo = match (x + 2 * y).rem_euclid(5) {
                0 => [0.18, 0.23, 0.36],
                1 => [0.49, 0.53, 0.59],
                2 => [0.06, 0.11, 0.20],
                3 => [0.25, 0.31, 0.35],
                _ => [0.35, 0.39, 0.47],
            };
            add(
                quad(0.0, 1.0, 0.0, 1.0),
                MeshInstance::dielectric([x as f32, y as f32, 0.0], 1.0, albedo, 0.92),
            );
        }
    }
    (meshes, instances)
}

fn place(
    renderer: &mut Renderer,
    instances: &mut [TemporalInstance],
    pose: Pose,
) -> Result<(), RenderError> {
    for instance in &mut instances[..3] {
        instance.mesh.position = [pose.foreground[0], pose.foreground[1], FOREGROUND_Z];
    }
    renderer.set_temporal_scene(pose.camera(), instances)
}

fn rmse_rgb16(a: &[u8], b: &[u8]) -> f64 {
    let mut sum = 0.0f64;
    let mut count = 0usize;
    for (pa, pb) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0.iter()) {
        for c in 0..3 {
            let va = f64::from(f16::from_le_bytes([pa[c * 2], pa[c * 2 + 1]]).to_f32());
            let vb = f64::from(f16::from_le_bytes([pb[c * 2], pb[c * 2 + 1]]).to_f32());
            let d = va - vb;
            sum += d * d;
            count += 1;
        }
    }
    (sum / count.max(1) as f64).sqrt()
}

fn blend_rgba16(a: &[u8], b: &[u8], t: f32) -> Vec<u8> {
    let mut out = vec![0u8; a.len()];
    let w1 = t;
    let w0 = 1.0 - t;
    for ((pa, pb), po) in a
        .as_chunks::<8>()
        .0
        .iter()
        .zip(b.as_chunks::<8>().0.iter())
        .zip(out.as_chunks_mut::<8>().0.iter_mut())
    {
        for c in 0..4 {
            let va = f16::from_le_bytes([pa[c * 2], pa[c * 2 + 1]]).to_f32();
            let vb = f16::from_le_bytes([pb[c * 2], pb[c * 2 + 1]]).to_f32();
            let v = f16::from_f32(va * w0 + vb * w1).to_le_bytes();
            po[c * 2] = v[0];
            po[c * 2 + 1] = v[1];
        }
    }
    out
}

async fn run_backend(backend: wgpu::Backends, out_dir: &std::path::Path) -> Result<Value, Box<dyn Error>> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backend;
    let instance = wgpu::Instance::new(desc);
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })
        .await?;
    let info = adapter.get_info();
    let (mut renderer, mut fg) = Renderer::open_temporal_with(&adapter, |device, _| {
        let fg = AetherFrameGen::new(device, SIZE[0], SIZE[1])?;
        Ok((SIZE, fg))
    })
    .await?;

    let (meshes, mut instances) = scene();
    renderer.set_indexed_meshes(&meshes)?;
    renderer.set_light(Light {
        direction: [0.25, 0.4, 1.0],
        color: [1.0; 3],
        intensity: 2.2,
    });
    renderer.set_temporal_jitter([0.0; 2])?;

    type MidpointPair = (u32, Vec<u8>, Vec<u8>, Vec<u8>);
    type QuarterSample = (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>);
    let mut prev_bytes: Option<Vec<u8>> = None;
    let mut midpoint_pairs: Vec<MidpointPair> = Vec::new();
    let mut quarter_sample: Option<QuarterSample> = None;
    let mut gpu_times_ms = Vec::new();

    for tick in 0..=*SAMPLES.last().unwrap() {
        let pose = Pose::at(tick as f32);
        place(&mut renderer, &mut instances, pose)?;
        let is_current = SAMPLES.contains(&tick);
        let is_previous = SAMPLES.contains(&(tick + 1));

        let (curr_bytes, gen_half, gen_quarters) = renderer.render_temporal(|frame| {
            let curr = (is_previous || is_current)
                .then(|| fg.capture_rgba16(frame.device, frame.queue, frame.color))
                .transpose()?;
            let gen_half = if is_current {
                if let Some(ms) = fg.generate_measured(&frame, 0.5)? {
                    gpu_times_ms.push(ms);
                }
                Some(fg.capture_rgba16(frame.device, frame.queue, fg.output())?)
            } else {
                None
            };
            let gen_quarters = if tick == *SAMPLES.last().unwrap() {
                let mut qs = Vec::with_capacity(3);
                for &t in &[0.25f32, 0.5, 0.75] {
                    fg.generate(&frame, t)?;
                    qs.push(fg.capture_rgba16(frame.device, frame.queue, fg.output())?);
                }
                Some(qs)
            } else {
                None
            };
            fg.record_history(&frame)?;
            Ok((curr, gen_half, gen_quarters))
        })?;

        if let Some(gen_half) = gen_half {
            let curr = curr_bytes.ok_or("missing current frame")?;
            let prev = prev_bytes.take().ok_or("missing previous frame")?;
            if let Some(qs) = gen_quarters {
                quarter_sample = Some((prev.clone(), curr.clone(), qs[0].clone(), qs[1].clone(), qs[2].clone()));
            }
            midpoint_pairs.push((tick, prev, curr, gen_half));
        } else if is_previous {
            prev_bytes = curr_bytes;
        }
    }

    // Ground-truth midpoint & 4x quarter-step renders
    renderer.reset_temporal_history();
    let mut aether_rmses = Vec::new();
    let mut blend_rmses = Vec::new();
    for (tick, prev, curr, gen) in &midpoint_pairs {
        place(&mut renderer, &mut instances, Pose::at(*tick as f32 - 0.5))?;
        let gt = renderer.render_temporal(|frame| {
            fg.capture_rgba16(frame.device, frame.queue, frame.color)
        })?;
        let aether_rmse = rmse_rgb16(gen, &gt);
        let blend = blend_rgba16(prev, curr, 0.5);
        let blend_rmse = rmse_rgb16(&blend, &gt);
        eprintln!("2x tick={tick}: aether_rmse={aether_rmse:.5} blend_rmse={blend_rmse:.5}");
        assert!(
            aether_rmse < blend_rmse * 0.65,
            "tick {tick}: AetherFrameGen RMSE ({aether_rmse:.5}) did not beat blend ({blend_rmse:.5}) cleanly"
        );
        aether_rmses.push(aether_rmse);
        blend_rmses.push(blend_rmse);
    }

    // 4x multi-frame generation verification at the last pair
    let (p_prev, p_curr, q25, q50, q75) = quarter_sample.ok_or("missing 4x quarter sample")?;
    let last_tick = *SAMPLES.last().unwrap() as f32;
    let mut quad_results = Vec::new();
    for (t, gen_q) in [(0.25f32, q25), (0.50, q50), (0.75, q75)] {
        renderer.reset_temporal_history();
        place(&mut renderer, &mut instances, Pose::at(last_tick - 1.0 + t))?;
        let gt = renderer.render_temporal(|frame| {
            fg.capture_rgba16(frame.device, frame.queue, frame.color)
        })?;
        let aether_rmse = rmse_rgb16(&gen_q, &gt);
        let blend_rmse = rmse_rgb16(&blend_rgba16(&p_prev, &p_curr, t), &gt);
        eprintln!("4x phase={t:.2}: aether_rmse={aether_rmse:.5} blend_rmse={blend_rmse:.5}");
        assert!(
            aether_rmse < blend_rmse * 0.65,
            "4x phase {t:.2} should beat blend by >35%: aether={aether_rmse:.5} blend={blend_rmse:.5}"
        );
        quad_results.push(json!({ "phase_t": t, "aether_fg_rmse": aether_rmse, "blend_rmse": blend_rmse }));
    }

    let mean_aether = aether_rmses.iter().sum::<f64>() / aether_rmses.len() as f64;
    let mean_blend = blend_rmses.iter().sum::<f64>() / blend_rmses.len() as f64;
    gpu_times_ms.sort_by(f64::total_cmp);
    let gpu_median = if gpu_times_ms.is_empty() {
        None
    } else {
        Some(gpu_times_ms[gpu_times_ms.len() / 2])
    };

    fs::create_dir_all(out_dir)?;
    let report = json!({
        "backend": format!("{:?}", info.backend),
        "adapter": info.name,
        "extent": SIZE,
        "pairs_tested": midpoint_pairs.len(),
        "mean_2x_aether_fg_rmse": mean_aether,
        "mean_2x_blend_rmse": mean_blend,
        "per_pair_2x": SAMPLES.iter().zip(aether_rmses.iter().zip(&blend_rmses)).map(|(&t, (&a, &b))| json!({
            "tick": t, "aether_fg_rmse": a, "blend_rmse": b
        })).collect::<Vec<_>>(),
        "multi_frame_4x_last_pair": quad_results,
        "gpu_pass_median_ms": gpu_median,
    });
    fs::write(
        out_dir.join(format!("{}-report.json", format!("{:?}", info.backend).to_lowercase())),
        serde_json::to_string_pretty(&report)?,
    )?;
    Ok(report)
}

fn main() -> Result<(), Box<dyn Error>> {
    let out_dir = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .unwrap_or_else(|| "aether-gpu-framegen".into()),
    );
    let vulkan = pollster::block_on(run_backend(wgpu::Backends::VULKAN, &out_dir))?;
    #[cfg(windows)]
    let dx12 = Some(pollster::block_on(run_backend(wgpu::Backends::DX12, &out_dir))?);
    #[cfg(not(windows))]
    let dx12: Option<Value> = None;
    println!("{}", serde_json::to_string_pretty(&json!({ "vulkan": vulkan, "dx12": dx12 }))?);
    Ok(())
}
