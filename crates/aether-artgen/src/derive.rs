//! Image to PBR. Height, normals, AO, roughness, metal, delight, and tiling.
//!
//! Normal signs match `synthesize_pbr_material`: `n = normalize((-dh/dx, -dh/dy, 1))`
//! with `+Y` in the image going down. The visbuffer shader reads that as OpenGL
//! tangent space (`local = encoded * 2 - 1`, green = +bitangent). DirectX flips
//! the encoded green byte (`255 - g`).

use crate::image::RgbaImage;

/// Green channel of a tangent-space normal map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NormalConvention {
    /// Engine and glTF. Positive green points along +bitangent.
    OpenGl,
    /// Unreal / DirectX. Green is the byte flip of [`Self::OpenGl`].
    DirectX,
}

impl NormalConvention {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "opengl" | "gltf" | "gl" => Some(Self::OpenGl),
            "directx" | "dx" | "unreal" | "unity" => Some(Self::DirectX),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenGl => "opengl",
            Self::DirectX => "directx",
        }
    }

    /// Import-preset `channel_convention` for this authoring convention.
    pub fn channel_convention(self) -> &'static str {
        match self {
            Self::OpenGl => "gltf",
            Self::DirectX => "unreal",
        }
    }

    /// `flip_green` so a later import lands on the engine's OpenGL normal.
    pub fn flip_green(self) -> bool {
        matches!(self, Self::DirectX)
    }
}

/// How opposite edges are joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileMode {
    /// Write the same blend to both sides of each edge so the seam is identical.
    Offset,
    /// [`Self::Offset`], then shift mean and variance back to the pre-blend image.
    /// shortcut: affine mean/variance, not a full CDF match; upgrade when a style needs exact histogram transfer.
    Hist,
}

impl TileMode {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "offset" | "blend" => Some(Self::Offset),
            "hist" | "histogram" => Some(Self::Hist),
            _ => None,
        }
    }
}

/// Mean absolute seam error in `0..=1` (left vs right, top vs bottom).
pub fn seam_error(img: &RgbaImage) -> f32 {
    let w = img.width;
    let h = img.height;
    if w < 2 || h < 2 {
        return 1.0;
    }
    let mut acc = 0.0f32;
    let mut n = 0.0f32;
    for y in 0..h {
        acc += pair_delta(img, 0, y, w - 1, y);
        n += 1.0;
    }
    for x in 0..w {
        acc += pair_delta(img, x, 0, x, h - 1);
        n += 1.0;
    }
    acc / n
}

fn pair_delta(img: &RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32) -> f32 {
    let a = img.px(x0, y0);
    let b = img.px(x1, y1);
    let mut d = 0.0f32;
    for c in 0..3 {
        d += (f32::from(a[c]) - f32::from(b[c])).abs();
    }
    d / (3.0 * 255.0)
}

/// Force opposite edges to match, then optionally restore the global histogram.
pub fn make_tileable(img: &mut RgbaImage, mode: TileMode) {
    let before = if mode == TileMode::Hist {
        Some(img.clone())
    } else {
        None
    };
    blend_edges(img);
    if let Some(before) = before {
        match_histogram(img, &before);
    }
}

fn blend_edges(img: &mut RgbaImage) {
    let w = img.width as i32;
    let h = img.height as i32;
    let band_x = (w / 8).max(1);
    let band_y = (h / 8).max(1);
    let src = img.clone();
    for y in 0..h {
        for i in 0..band_x {
            let t = i as f32 / band_x as f32;
            let left = src.px(i as u32, y as u32);
            let right = src.px((w - 1 - i) as u32, y as u32);
            let mixed = lerp_px(right, left, t);
            img.set(i as u32, y as u32, mixed);
            img.set((w - 1 - i) as u32, y as u32, mixed);
        }
    }
    let mid = img.clone();
    for x in 0..w {
        for i in 0..band_y {
            let t = i as f32 / band_y as f32;
            let top = mid.px(x as u32, i as u32);
            let bot = mid.px(x as u32, (h - 1 - i) as u32);
            let mixed = lerp_px(bot, top, t);
            img.set(x as u32, i as u32, mixed);
            img.set(x as u32, (h - 1 - i) as u32, mixed);
        }
    }
}

fn match_histogram(img: &mut RgbaImage, before: &RgbaImage) {
    for c in 0..3 {
        let (m0, s0) = channel_stats(before, c);
        let (m1, s1) = channel_stats(img, c);
        let scale = if s1 < 1e-3 { 1.0 } else { s0 / s1 };
        for px in img.pixels_mut() {
            let v = (f32::from(px[c]) - m1) * scale + m0;
            px[c] = v.round().clamp(0.0, 255.0) as u8;
        }
    }
}

fn channel_stats(img: &RgbaImage, channel: usize) -> (f32, f32) {
    let n = (img.width * img.height) as f32;
    if n == 0.0 {
        return (0.0, 0.0);
    }
    let mut sum = 0.0f32;
    for px in img.pixels() {
        sum += f32::from(px[channel]);
    }
    let mean = sum / n;
    let mut var = 0.0f32;
    for px in img.pixels() {
        let d = f32::from(px[channel]) - mean;
        var += d * d;
    }
    (mean, (var / n).sqrt())
}

fn lerp_px(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    let mut out = [255u8; 4];
    for c in 0..3 {
        let v = f32::from(a[c]) + (f32::from(b[c]) - f32::from(a[c])) * t;
        out[c] = v.round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// Remove the low-frequency luminance (baked shadow and highlight) and keep chroma.
pub fn delight(img: &mut RgbaImage) {
    let w = img.width as usize;
    let h = img.height as usize;
    if w == 0 || h == 0 {
        return;
    }
    let luma = luma_plane(img);
    let radius = (w.min(h) / 8).max(1);
    let low = blur_wrap(&luma, w, h, radius);
    let mean = luma.iter().sum::<f32>() / luma.len() as f32;
    for (i, px) in img.pixels_mut().iter_mut().enumerate() {
        let l = luma[i].max(0.04);
        let target = (luma[i] - low[i] + mean).clamp(0.0, 1.0);
        let scale = target / l;
        for channel in px.iter_mut().take(3) {
            let v = f32::from(*channel) / 255.0 * scale;
            *channel = (v * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        px[3] = 255;
    }
}

/// Shift the byte mean into `[lo, hi]` so the albedo rule has margin.
pub fn fit_mean(img: &mut RgbaImage, lo: f32, hi: f32) {
    let mean = byte_mean(img);
    if mean < lo {
        let add = lo - mean;
        for px in img.pixels_mut() {
            for channel in px.iter_mut().take(3) {
                *channel = (f32::from(*channel) + add).round().clamp(0.0, 255.0) as u8;
            }
        }
    } else if mean > hi {
        let scale = hi / mean;
        for px in img.pixels_mut() {
            for channel in px.iter_mut().take(3) {
                *channel = (f32::from(*channel) * scale).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

pub fn byte_mean(img: &RgbaImage) -> f32 {
    if img.rgba.is_empty() {
        return 0.0;
    }
    let mut sum = 0.0f32;
    let mut n = 0.0f32;
    for px in img.pixels() {
        sum += (f32::from(px[0]) + f32::from(px[1]) + f32::from(px[2])) / 3.0;
        n += 1.0;
    }
    sum / n
}

/// High-frequency luminance, biased to 0.5 so a flat color stays mid-grey.
pub fn height_from_albedo(img: &RgbaImage) -> Vec<f32> {
    let w = img.width as usize;
    let h = img.height as usize;
    let luma = luma_plane(img);
    let low = blur_wrap(&luma, w, h, 2);
    luma.iter()
        .zip(low)
        .map(|(l, b)| (0.5 + (l - b) * 2.5).clamp(0.0, 1.0))
        .collect()
}

pub fn gray_image(width: u32, height: u32, values: &[f32]) -> RgbaImage {
    let mut img = RgbaImage::new(width, height);
    for (px, v) in img.pixels_mut().iter_mut().zip(values) {
        let b = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        px[0] = b;
        px[1] = b;
        px[2] = b;
        px[3] = 255;
    }
    img
}

/// Sobel height to a tangent normal. `strength` scales the gradient. `wrap` uses periodic samples.
pub fn normal_from_height(
    height: &[f32],
    width: u32,
    height_px: u32,
    strength: f32,
    convention: NormalConvention,
    wrap: bool,
) -> RgbaImage {
    let mut img = RgbaImage::new(width, height_px);
    let w = width as i32;
    let h = height_px as i32;
    for y in 0..h {
        for x in 0..w {
            let (gx, gy) = sobel(height, w, h, x, y, wrap);
            let n = normalize([-gx * strength, -gy * strength, 1.0]);
            let mut px = encode_normal(n);
            if convention == NormalConvention::DirectX {
                px[1] = 255 - px[1];
            }
            img.set(x as u32, y as u32, px);
        }
    }
    img
}

fn encode_normal(n: [f32; 3]) -> [u8; 4] {
    [
        ((n[0] * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((n[1] * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((n[2] * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8,
        255,
    ]
}

fn sobel(height: &[f32], w: i32, h: i32, x: i32, y: i32, wrap: bool) -> (f32, f32) {
    const KX: [[f32; 3]; 3] = [[-1.0, 0.0, 1.0], [-2.0, 0.0, 2.0], [-1.0, 0.0, 1.0]];
    const KY: [[f32; 3]; 3] = [[-1.0, -2.0, -1.0], [0.0, 0.0, 0.0], [1.0, 2.0, 1.0]];
    let mut gx = 0.0f32;
    let mut gy = 0.0f32;
    for j in 0..3 {
        for i in 0..3 {
            let v = sample_height(height, w, h, x + i as i32 - 1, y + j as i32 - 1, wrap);
            gx += KX[j][i] * v;
            gy += KY[j][i] * v;
        }
    }
    (gx / 8.0, gy / 8.0)
}

fn sample_height(height: &[f32], w: i32, h: i32, x: i32, y: i32, wrap: bool) -> f32 {
    let (x, y) = if wrap {
        (x.rem_euclid(w), y.rem_euclid(h))
    } else {
        (x.clamp(0, w - 1), y.clamp(0, h - 1))
    };
    height[(y * w + x) as usize]
}

/// Horizon AO. Eight directions, a short march, periodic samples so the map tiles.
pub fn ao_from_height(height: &[f32], width: u32, height_px: u32) -> Vec<f32> {
    let diag = std::f32::consts::FRAC_1_SQRT_2;
    let dirs = [
        (1.0, 0.0),
        (-1.0, 0.0),
        (0.0, 1.0),
        (0.0, -1.0),
        (diag, diag),
        (-diag, diag),
        (diag, -diag),
        (-diag, -diag),
    ];
    let w = width as i32;
    let h = height_px as i32;
    let steps = 4i32;
    let mut out = vec![1.0f32; height.len()];
    for y in 0..h {
        for x in 0..w {
            let h0 = sample_height(height, w, h, x, y, true);
            let mut vis = 0.0f32;
            for (dx, dy) in dirs {
                let mut horizon = 0.0f32;
                for step in 1..=steps {
                    let sx = x + (dx * step as f32).round() as i32;
                    let sy = y + (dy * step as f32).round() as i32;
                    let hs = sample_height(height, w, h, sx, sy, true);
                    let slope = (hs - h0) * 4.0 / step as f32;
                    horizon = horizon.max(slope);
                }
                vis += 1.0 - horizon.clamp(0.0, 1.0);
            }
            out[(y * w + x) as usize] = vis / dirs.len() as f32;
        }
    }
    out
}

/// glTF ORM: R = AO, G = roughness, B = metallic, A = 1.
///
/// `metallic` `Some` snaps every texel to 0 or 1. `None` estimates from chroma.
pub fn pack_orm(
    albedo: &RgbaImage,
    ao: &[f32],
    roughness: [f32; 2],
    metallic: Option<f32>,
    seed: u64,
) -> RgbaImage {
    let w = albedo.width as usize;
    let h = albedo.height as usize;
    let luma = luma_plane(albedo);
    let low = blur_wrap(&luma, w, h, 2);
    let metal_bit = metallic.map(|m| if m >= 0.5 { 255 } else { 0 });
    let mut img = RgbaImage::new(albedo.width, albedo.height);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let detail = (luma[i] - low[i]).abs();
            let t = (detail * 8.0).clamp(0.0, 1.0);
            let n = hash01(x as u32, y as u32, seed as u32);
            let rough = (roughness[0] + (roughness[1] - roughness[0]) * t) * 0.92 + n * 0.08;
            let rough_b = (rough.clamp(0.05, 1.0) * 255.0).round() as u8;
            let px = albedo.px(x as u32, y as u32);
            let metal_b = match metal_bit {
                Some(b) => b,
                None => estimate_metal(px, luma[i]),
            };
            let ao_b = (ao[i].clamp(0.0, 1.0) * 255.0).round() as u8;
            img.set(x as u32, y as u32, [ao_b, rough_b, metal_b, 255]);
        }
    }
    img
}

fn estimate_metal(px: [u8; 4], luma: f32) -> u8 {
    let r = f32::from(px[0]) / 255.0;
    let g = f32::from(px[1]) / 255.0;
    let b = f32::from(px[2]) / 255.0;
    let chroma = r.max(g).max(b) - r.min(g).min(b);
    if chroma < 0.06 && luma > 0.62 {
        255
    } else {
        0
    }
}

pub fn luma_plane(img: &RgbaImage) -> Vec<f32> {
    img.pixels()
        .iter()
        .map(|px| {
            (0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2]))
                / 255.0
        })
        .collect()
}

/// Mean distance to the nearest palette color, divided by the max RGB distance.
pub fn palette_deviation(img: &RgbaImage, palette: &[[u8; 3]]) -> f32 {
    if palette.is_empty() || img.rgba.is_empty() {
        return 0.0;
    }
    let max_d = 255.0 * 3.0f32.sqrt();
    let mut sum = 0.0f32;
    let mut n = 0.0f32;
    for px in img.pixels() {
        sum += nearest_dist(px, palette) / max_d;
        n += 1.0;
    }
    sum / n
}

/// Snap toward the palette but keep a fraction of the source's high-frequency luma.
pub fn map_palette(img: &mut RgbaImage, palette: &[[u8; 3]]) {
    if palette.is_empty() {
        return;
    }
    let w = img.width as usize;
    let h = img.height as usize;
    let luma = luma_plane(img);
    let low = blur_wrap(&luma, w, h, 1);
    for (i, px) in img.pixels_mut().iter_mut().enumerate() {
        let nearest = nearest_color(px, palette);
        let base = (0.2126 * f32::from(nearest[0])
            + 0.7152 * f32::from(nearest[1])
            + 0.0722 * f32::from(nearest[2]))
            / 255.0;
        let target = (base + (luma[i] - low[i]) * 0.35).clamp(0.02, 1.0);
        let scale = if base < 1e-3 { 1.0 } else { target / base };
        for c in 0..3 {
            px[c] = (f32::from(nearest[c]) * scale).round().clamp(0.0, 255.0) as u8;
        }
        px[3] = 255;
    }
}

fn nearest_color(px: &[u8], palette: &[[u8; 3]]) -> [u8; 3] {
    let mut best = palette[0];
    let mut best_d = f32::MAX;
    for color in palette {
        let d = dist2(px, color);
        if d < best_d {
            best_d = d;
            best = *color;
        }
    }
    best
}

fn nearest_dist(px: &[u8], palette: &[[u8; 3]]) -> f32 {
    palette
        .iter()
        .map(|color| dist2(px, color).sqrt())
        .fold(f32::MAX, f32::min)
}

fn dist2(px: &[u8], color: &[u8; 3]) -> f32 {
    let mut d = 0.0f32;
    for c in 0..3 {
        let e = f32::from(px[c]) - f32::from(color[c]);
        d += e * e;
    }
    d
}

pub fn blur_wrap(src: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    if radius == 0 || w == 0 || h == 0 {
        return src.to_vec();
    }
    let mut tmp = vec![0.0f32; w * h];
    let mut dst = vec![0.0f32; w * h];
    box_h(src, w, h, radius, &mut tmp);
    box_v(&tmp, w, h, radius, &mut dst);
    dst
}

fn box_h(src: &[f32], w: usize, h: usize, radius: usize, dst: &mut [f32]) {
    let diam = (radius * 2 + 1) as f32;
    for y in 0..h {
        let row = y * w;
        let mut sum = 0.0f32;
        for k in 0..=radius * 2 {
            sum += src[row + (k + w - radius) % w];
        }
        dst[row] = sum / diam;
        for x in 1..w {
            let leave = (x - 1 + w - radius) % w;
            let enter = (x + radius) % w;
            sum += src[row + enter] - src[row + leave];
            dst[row + x] = sum / diam;
        }
    }
}

fn box_v(src: &[f32], w: usize, h: usize, radius: usize, dst: &mut [f32]) {
    let diam = (radius * 2 + 1) as f32;
    for x in 0..w {
        let mut sum = 0.0f32;
        for k in 0..=radius * 2 {
            sum += src[((k + h - radius) % h) * w + x];
        }
        dst[x] = sum / diam;
        for y in 1..h {
            let leave = (y - 1 + h - radius) % h;
            let enter = (y + radius) % h;
            sum += src[enter * w + x] - src[leave * w + x];
            dst[y * w + x] = sum / diam;
        }
    }
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len < 1e-8 {
        [0.0, 0.0, 1.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

fn hash01(x: u32, y: u32, seed: u32) -> f32 {
    let mut n = seed
        .wrapping_add(x.wrapping_mul(374761393))
        .wrapping_add(y.wrapping_mul(668265263));
    n = (n ^ (n >> 13)).wrapping_mul(1274126177);
    (n & 0x00ff_ffff) as f32 / 16_777_215.0
}

/// Mip count cook uses: `min(floor(log2(max)) + 1, 12)`.
pub fn mip_levels(width: u32, height: u32) -> u32 {
    let max_dim = width.max(height).max(1);
    (32 - max_dim.leading_zeros()).clamp(1, 12)
}

/// Power-of-two side from texel density, clamped to the validate default of 2048.
pub fn size_from_density(px_per_meter: f32, meters: f32) -> u32 {
    let raw = (px_per_meter.max(1.0) * meters.max(0.01)).round().max(4.0) as u32;
    raw.next_power_of_two().clamp(4, 2048)
}

pub fn clamp_dim(v: u32) -> u32 {
    let v = v.clamp(4, 2048);
    if v % 2 == 1 {
        v - 1
    } else {
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hemisphere(n: u32) -> Vec<f32> {
        let r = n as f32 * 0.35;
        let c = (n as f32 - 1.0) * 0.5;
        let mut h = vec![0.0f32; (n * n) as usize];
        for y in 0..n {
            for x in 0..n {
                let dx = x as f32 - c;
                let dy = y as f32 - c;
                let d2 = dx * dx + dy * dy;
                if d2 < r * r {
                    h[(y * n + x) as usize] = (r * r - d2).sqrt() / r;
                }
            }
        }
        h
    }

    fn decode_n(px: [u8; 4]) -> [f32; 3] {
        [
            f32::from(px[0]) / 255.0 * 2.0 - 1.0,
            f32::from(px[1]) / 255.0 * 2.0 - 1.0,
            f32::from(px[2]) / 255.0 * 2.0 - 1.0,
        ]
    }

    #[test]
    fn hemisphere_normals_match_the_analytic_field() {
        let n = 64u32;
        let height = hemisphere(n);
        let img = normal_from_height(&height, n, n, 1.0, NormalConvention::OpenGl, false);
        let r = n as f32 * 0.35;
        let c = (n as f32 - 1.0) * 0.5;
        let mut dots = 0.0f32;
        let mut count = 0.0f32;
        for y in 0..n {
            for x in 0..n {
                let dx = x as f32 - c;
                let dy = y as f32 - c;
                let d2 = dx * dx + dy * dy;
                let h = height[(y * n + x) as usize];
                if h < 0.35 || d2 > (0.55 * r) * (0.55 * r) {
                    continue;
                }
                let dhdx = -dx / (r * r * h);
                let dhdy = -dy / (r * r * h);
                let analytic = normalize([-dhdx, -dhdy, 1.0]);
                let got = decode_n(img.px(x, y));
                let dot = analytic[0] * got[0] + analytic[1] * got[1] + analytic[2] * got[2];
                dots += dot;
                count += 1.0;
            }
        }
        assert!(count > 10.0);
        assert!(dots / count > 0.9, "mean dot {}", dots / count);
    }

    #[test]
    fn directx_green_is_the_byte_flip() {
        let height = hemisphere(16);
        let gl = normal_from_height(&height, 16, 16, 2.0, NormalConvention::OpenGl, false);
        let dx = normal_from_height(&height, 16, 16, 2.0, NormalConvention::DirectX, false);
        for (a, b) in gl.pixels().iter().zip(dx.pixels()) {
            assert_eq!(b[1], 255 - a[1]);
            assert_eq!(b[0], a[0]);
            assert_eq!(b[2], a[2]);
        }
    }

    #[test]
    fn offset_tile_seam_is_under_the_threshold() {
        let mut img = RgbaImage::new(32, 32);
        for y in 0..32 {
            for x in 0..32 {
                let v = (x * 7 + y * 3) as u8;
                img.set(x, y, [v, 40, 180, 255]);
            }
        }
        assert!(seam_error(&img) > 0.05);
        make_tileable(&mut img, TileMode::Offset);
        let err = seam_error(&img);
        assert!(err < 0.02, "seam {err}");
        make_tileable(&mut img, TileMode::Hist);
        assert!(seam_error(&img) < 0.02);
    }

    #[test]
    fn delight_flattens_a_vertical_light_ramp() {
        let mut img = RgbaImage::new(32, 32);
        for y in 0..32 {
            let v = (40.0 + 180.0 * (y as f32 / 31.0)).round() as u8;
            for x in 0..32 {
                img.set(x, y, [v, v / 2, v / 3, 255]);
            }
        }
        let before = band_variance(&img, 8, 24);
        delight(&mut img);
        let after = band_variance(&img, 8, 24);
        assert!(after < before * 0.15, "before {before} after {after}");
    }

    fn band_variance(img: &RgbaImage, y0: u32, y1: u32) -> f32 {
        let mut vals = Vec::new();
        for y in y0..y1 {
            for x in 0..img.width {
                let p = img.px(x, y);
                vals.push(
                    (0.2126 * f32::from(p[0])
                        + 0.7152 * f32::from(p[1])
                        + 0.0722 * f32::from(p[2]))
                        / 255.0,
                );
            }
        }
        let mean = vals.iter().sum::<f32>() / vals.len() as f32;
        vals.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / vals.len() as f32
    }
}
