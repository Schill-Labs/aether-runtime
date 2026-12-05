//! Provider-agnostic image generation. The built-in provider is procedural and offline.

use crate::image::RgbaImage;
use crate::ArtError;

/// `generate` returns an RGBA image. `size` is the square side in pixels. `seed` is honored.
pub trait ImageProvider {
    fn name(&self) -> &'static str;
    fn generate(&self, prompt: &str, size: u32, seed: u64) -> Result<RgbaImage, ArtError>;
}

/// Tileable value-noise albedo. The prompt picks the hue. No network.
#[derive(Clone, Copy, Debug, Default)]
pub struct ProceduralProvider;

impl ImageProvider for ProceduralProvider {
    fn name(&self) -> &'static str {
        "procedural"
    }

    fn generate(&self, prompt: &str, size: u32, seed: u64) -> Result<RgbaImage, ArtError> {
        if !(4..=2048).contains(&size) {
            return Err(ArtError::source(format!(
                "procedural size {size} is outside 4..=2048"
            )));
        }
        let hue = hash_prompt(prompt);
        let dark = hsv(hue, 0.45, 0.28);
        let mid = hsv(hue, 0.38, 0.55);
        let light = hsv((hue + 0.08).fract(), 0.22, 0.78);
        let mut img = RgbaImage::new(size, size);
        let period = (size / 4).max(4) as i32;
        for y in 0..size {
            let v = (y as f32 + 0.5) / size as f32;
            for x in 0..size {
                let u = (x as f32 + 0.5) / size as f32;
                let n = fbm(u, v, period, seed as u32);
                let micro = value_noise(u, v, period * 4, seed as u32 ^ 0x9e37);
                let t = (0.75 * n + 0.25 * micro).clamp(0.0, 1.0);
                let rgb = if t < 0.5 {
                    lerp3(dark, mid, t * 2.0)
                } else {
                    lerp3(mid, light, (t - 0.5) * 2.0)
                };
                img.set(x, y, [to_u8(rgb[0]), to_u8(rgb[1]), to_u8(rgb[2]), 255]);
            }
        }
        Ok(img)
    }
}

fn fbm(u: f32, v: f32, period: i32, seed: u32) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.5f32;
    let mut freq = period.max(2);
    let mut s = seed;
    for _ in 0..4 {
        sum += amp * value_noise(u, v, freq, s);
        amp *= 0.5;
        freq = (freq * 2).max(freq + 1);
        s = s.wrapping_add(0x85eb_ca6b);
    }
    sum
}

fn value_noise(u: f32, v: f32, period: i32, seed: u32) -> f32 {
    let period = period.max(1);
    let x = u * period as f32;
    let y = v * period as f32;
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let h = |ix: i32, iy: i32| -> f32 {
        let px = ix.rem_euclid(period) as u32;
        let py = iy.rem_euclid(period) as u32;
        let mut n = seed
            .wrapping_add(px.wrapping_mul(374761393))
            .wrapping_add(py.wrapping_mul(668265263));
        n = (n ^ (n >> 13)).wrapping_mul(1274126177);
        (n & 0x00ff_ffff) as f32 / 16_777_215.0
    };
    let a = h(x0, y0) + (h(x0 + 1, y0) - h(x0, y0)) * sx;
    let b = h(x0, y0 + 1) + (h(x0 + 1, y0 + 1) - h(x0, y0 + 1)) * sx;
    a + (b - a) * sy
}

fn hash_prompt(prompt: &str) -> f32 {
    let mut h = 2166136261u32;
    for b in prompt.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(16777619);
    }
    (h % 10_000) as f32 / 10_000.0
}

fn hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = h.fract() * 6.0;
    let i = h.floor();
    let f = h - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i as i32 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn digest(img: &RgbaImage) -> [u8; 32] {
        Sha256::digest(&img.rgba).into()
    }

    #[test]
    fn procedural_is_deterministic_and_seeded() {
        let p = ProceduralProvider;
        let a = p.generate("neon yard", 32, 7).unwrap();
        let b = p.generate("neon yard", 32, 7).unwrap();
        let c = p.generate("neon yard", 32, 8).unwrap();
        assert_eq!(digest(&a), digest(&b));
        assert_ne!(digest(&a), digest(&c));
    }
}
