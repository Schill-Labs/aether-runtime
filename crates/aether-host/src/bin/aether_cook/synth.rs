//! `aether-cook synth`: deterministic synthetic asset sets for cook benchmarks.
//!
//! A mix of photo-like PNG textures, 16-bit stereo WAV clips and OBJ grid meshes, sized by
//! `--mb`. The same `--seed` always writes byte-identical files, so cold and warm numbers from
//! different machines compare like for like.
//!
//! ```text
//! aether-cook synth --output synth_set --mb 400
//! aether-cook --input synth_set --output synth_out --target windows --no-cache   # cold
//! aether-cook --input synth_set --output synth_out --target windows              # warm
//! ```

use rayon::prelude::*;
use serde_json::{json, Value};
use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

fn write_png(path: &Path, w: u32, h: u32, seed: u64, alpha: bool) -> Result<u64, String> {
    let mut rng = Rng::new(seed);
    let freqs: Vec<[f32; 4]> = (0..3)
        .map(|_| [1.0 + rng.unit() * 6.0, 1.0 + rng.unit() * 6.0, rng.unit() * std::f32::consts::TAU, 0.25 + rng.unit() * 0.5])
        .collect();
    let channels = if alpha { 4 } else { 3 };
    let mut data = vec![0u8; (w as usize) * (h as usize) * channels];
    data.par_chunks_mut((w as usize) * channels).enumerate().for_each(|(y, row)| {
        let mut r = Rng::new(seed ^ ((y as u64 + 1).wrapping_mul(0xff51_afd7_ed55_8ccd)));
        let fy = y as f32 / h as f32;
        for x in 0..w as usize {
            let fx = x as f32 / w as f32;
            for c in 0..3 {
                let f = freqs[c];
                let base = 0.5
                    + f[3] * 0.5 * ((fx * f[0] + fy * f[1]) * std::f32::consts::TAU + f[2]).sin()
                    + 0.15 * ((fx * 37.0 + c as f32).sin() * (fy * 29.0).cos());
                let noise = (r.unit() - 0.5) * 0.04;
                row[x * channels + c] = ((base + noise).clamp(0.0, 1.0) * 255.0) as u8;
            }
            if alpha {
                row[x * channels + 3] = 255;
            }
        }
    });
    let file = fs::File::create(path).map_err(|e| format!("create '{}': {e}", path.display()))?;
    let mut enc = png::Encoder::new(BufWriter::new(file), w, h);
    enc.set_color(if alpha { png::ColorType::Rgba } else { png::ColorType::Rgb });
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut wr = enc.write_header().map_err(|e| e.to_string())?;
    wr.write_image_data(&data).map_err(|e| e.to_string())?;
    drop(wr);
    fs::metadata(path).map(|m| m.len()).map_err(|e| e.to_string())
}

fn write_wav(path: &Path, seed: u64, seconds: u32) -> Result<u64, String> {
    let sr = 48_000u32;
    let frames = (sr * seconds) as usize;
    let mut rng = Rng::new(seed);
    let (f0, f1) = (110.0 + rng.unit() * 900.0, 220.0 + rng.unit() * 1400.0);
    let mut pcm = Vec::with_capacity(frames * 4);
    for i in 0..frames {
        let t = i as f32 / sr as f32;
        let env = (1.0 - t / seconds as f32).max(0.0) * 0.6;
        let n = (rng.unit() - 0.5) * 0.05;
        let l = ((t * f0 * std::f32::consts::TAU).sin() * 0.5 + (t * f1 * std::f32::consts::TAU).sin() * 0.3 + n) * env;
        let r = ((t * f0 * std::f32::consts::TAU * 1.01).sin() * 0.5 + (t * f1 * std::f32::consts::TAU).cos() * 0.3 + n) * env;
        pcm.extend_from_slice(&((l.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        pcm.extend_from_slice(&((r.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    let mut f = BufWriter::new(fs::File::create(path).map_err(|e| e.to_string())?);
    let io = |e: std::io::Error| e.to_string();
    f.write_all(b"RIFF").map_err(io)?;
    f.write_all(&(36 + pcm.len() as u32).to_le_bytes()).map_err(io)?;
    f.write_all(b"WAVEfmt ").map_err(io)?;
    f.write_all(&16u32.to_le_bytes()).map_err(io)?;
    f.write_all(&1u16.to_le_bytes()).map_err(io)?;
    f.write_all(&2u16.to_le_bytes()).map_err(io)?;
    f.write_all(&sr.to_le_bytes()).map_err(io)?;
    f.write_all(&(sr * 4).to_le_bytes()).map_err(io)?;
    f.write_all(&4u16.to_le_bytes()).map_err(io)?;
    f.write_all(&16u16.to_le_bytes()).map_err(io)?;
    f.write_all(b"data").map_err(io)?;
    f.write_all(&(pcm.len() as u32).to_le_bytes()).map_err(io)?;
    f.write_all(&pcm).map_err(io)?;
    f.flush().map_err(io)?;
    drop(f);
    fs::metadata(path).map(|m| m.len()).map_err(|e| e.to_string())
}

fn write_obj(path: &Path, seed: u64, n: usize) -> Result<u64, String> {
    let mut rng = Rng::new(seed);
    let (a, b, c) = (rng.unit() * 8.0 + 1.0, rng.unit() * 8.0 + 1.0, rng.unit() * 0.4 + 0.1);
    let height = |x: f32, z: f32| c * ((x * a).sin() + (z * b).cos()) + 0.05 * ((x * 31.0).sin() * (z * 27.0).sin());
    let mut f = BufWriter::new(fs::File::create(path).map_err(|e| e.to_string())?);
    let io = |e: std::io::Error| e.to_string();
    for j in 0..n {
        for i in 0..n {
            let (x, z) = (i as f32 / (n - 1) as f32 * 2.0 - 1.0, j as f32 / (n - 1) as f32 * 2.0 - 1.0);
            writeln!(f, "v {:.5} {:.5} {:.5}", x, height(x, z), z).map_err(io)?;
        }
    }
    for j in 0..n {
        for i in 0..n {
            writeln!(f, "vt {:.5} {:.5}", i as f32 / (n - 1) as f32, j as f32 / (n - 1) as f32).map_err(io)?;
        }
    }
    for j in 0..n {
        for i in 0..n {
            let (x, z) = (i as f32 / (n - 1) as f32 * 2.0 - 1.0, j as f32 / (n - 1) as f32 * 2.0 - 1.0);
            let e = 1e-3;
            let (dx, dz) = (height(x + e, z) - height(x - e, z), height(x, z + e) - height(x, z - e));
            let len = (dx * dx + 4.0 * e * e + dz * dz).sqrt();
            writeln!(f, "vn {:.4} {:.4} {:.4}", -dx / len, 2.0 * e / len, -dz / len).map_err(io)?;
        }
    }
    for j in 0..n - 1 {
        for i in 0..n - 1 {
            let (p, q, r, s) = (j * n + i + 1, j * n + i + 2, (j + 1) * n + i + 2, (j + 1) * n + i + 1);
            writeln!(f, "f {p}/{p}/{p} {s}/{s}/{s} {q}/{q}/{q}").map_err(io)?;
            writeln!(f, "f {q}/{q}/{q} {s}/{s}/{s} {r}/{r}/{r}").map_err(io)?;
        }
    }
    f.flush().map_err(io)?;
    drop(f);
    fs::metadata(path).map(|m| m.len()).map_err(|e| e.to_string())
}

#[derive(Clone, Copy)]
enum Item {
    Texture { dim: u32, suffix: &'static str },
    Audio,
    Mesh,
}

fn plan(i: usize) -> Item {
    match i % 10 {
        0 | 3 | 6 => Item::Texture { dim: 2048, suffix: "albedo" },
        1 | 4 => Item::Texture { dim: 1024, suffix: "n" },
        2 | 5 => Item::Texture { dim: 2048, suffix: "orm" },
        7 | 8 => Item::Audio,
        _ => Item::Mesh,
    }
}

/// Write files until at least `target_bytes` exist. Returns (files, bytes, per-kind bytes).
pub fn generate(out: &Path, target_bytes: u64, seed: u64) -> Result<Value, String> {
    for d in ["textures", "audio", "meshes"] {
        fs::create_dir_all(out.join(d)).map_err(|e| format!("create dir: {e}"))?;
    }
    let (mut next, mut total, mut files) = (0usize, 0u64, 0usize);
    let mut by_kind = [0u64; 3];
    while total < target_bytes {
        let batch: Vec<usize> = (next..next + 20).collect();
        next += 20;
        let results: Vec<(usize, u64)> = batch
            .par_iter()
            .map(|&i| {
                let s = seed.wrapping_mul(1_000_003).wrapping_add(i as u64);
                let r: Result<(usize, u64), String> = match plan(i) {
                    Item::Texture { dim, suffix } => {
                        let p: PathBuf = out.join("textures").join(format!("tex_{i:05}_{suffix}.png"));
                        write_png(&p, dim, dim, s, i % 7 == 0).map(|b| (0, b))
                    }
                    Item::Audio => {
                        let p = out.join("audio").join(format!("sfx_{i:05}.wav"));
                        write_wav(&p, s, 8).map(|b| (1, b))
                    }
                    Item::Mesh => {
                        let p = out.join("meshes").join(format!("mesh_{i:05}.obj"));
                        write_obj(&p, s, 160).map(|b| (2, b))
                    }
                };
                r.unwrap_or_else(|e| panic!("synth file {i}: {e}"))
            })
            .collect();
        for (k, b) in results {
            by_kind[k] += b;
            total += b;
            files += 1;
        }
    }
    Ok(json!({
        "ok": true,
        "output": out.display().to_string(),
        "seed": seed,
        "files": files,
        "bytes": total,
        "mb": total as f64 / (1024.0 * 1024.0),
        "texture_bytes": by_kind[0],
        "audio_bytes": by_kind[1],
        "mesh_bytes": by_kind[2],
    }))
}

pub fn run(args: &[String]) -> Result<Value, String> {
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let out = get("--output").ok_or("synth needs --output <dir>")?;
    let mb: u64 = get("--mb")
        .ok_or("synth needs --mb <N>")?
        .parse()
        .map_err(|_| "invalid --mb".to_string())?;
    let seed: u64 = get("--seed").map(|s| s.parse().map_err(|_| "invalid --seed")).transpose()?.unwrap_or(1);
    generate(Path::new(&out), mb * 1024 * 1024, seed)
}
