//! Pure-Rust image difference metrics on 8-bit RGBA buffers (no dependencies).
//!
//! Provided metrics, all computed on sRGB 8-bit input:
//! - [`mean_abs_error`] and [`psnr_db`]: plain pixel error;
//! - [`ssim`]: mean structural similarity of the luma channel (8x8 windows, stride 4,
//!   standard constants `K1 = 0.01`, `K2 = 0.03`, `L = 255`);
//! - [`lab_delta_e76`]: mean and 99th-percentile CIE76 colour difference (Euclidean
//!   distance in CIE L*a*b*, D65). This is a colourimetric error, NOT FLIP and NOT a
//!   full perceptual model: it ignores spatial contrast sensitivity and edges.
//!
//! NVIDIA FLIP is deliberately not implemented here; nothing in this module may be
//! described as FLIP.

use serde_json::{json, Value};

/// Borrowed 8-bit RGBA image.
#[derive(Clone, Copy, Debug)]
pub struct RgbaImage<'a> {
    pub width: usize,
    pub height: usize,
    pub rgba: &'a [u8],
}

impl RgbaImage<'_> {
    fn check(&self) -> Result<(), String> {
        if self.width == 0 || self.height == 0 {
            return Err("empty image".into());
        }
        if self.rgba.len() != self.width * self.height * 4 {
            return Err(format!(
                "buffer length {} does not match {}x{} RGBA",
                self.rgba.len(),
                self.width,
                self.height
            ));
        }
        Ok(())
    }
}

fn check_pair(a: &RgbaImage<'_>, b: &RgbaImage<'_>) -> Result<(), String> {
    a.check()?;
    b.check()?;
    if a.width != b.width || a.height != b.height {
        return Err(format!(
            "size mismatch: {}x{} vs {}x{}",
            a.width, a.height, b.width, b.height
        ));
    }
    Ok(())
}

/// Mean absolute error over R, G and B (alpha ignored), in 0..=255.
pub fn mean_abs_error(a: &RgbaImage<'_>, b: &RgbaImage<'_>) -> Result<f64, String> {
    check_pair(a, b)?;
    let mut sum = 0u64;
    for (pa, pb) in a.rgba.as_chunks::<4>().0.iter().zip(b.rgba.as_chunks::<4>().0.iter()) {
        for c in 0..3 {
            sum += u64::from(pa[c].abs_diff(pb[c]));
        }
    }
    Ok(sum as f64 / (a.width * a.height * 3) as f64)
}

/// PSNR in dB over R, G and B; `f64::INFINITY` for identical images.
pub fn psnr_db(a: &RgbaImage<'_>, b: &RgbaImage<'_>) -> Result<f64, String> {
    check_pair(a, b)?;
    let mut sq = 0u64;
    for (pa, pb) in a.rgba.as_chunks::<4>().0.iter().zip(b.rgba.as_chunks::<4>().0.iter()) {
        for c in 0..3 {
            let d = u64::from(pa[c].abs_diff(pb[c]));
            sq += d * d;
        }
    }
    if sq == 0 {
        return Ok(f64::INFINITY);
    }
    let mse = sq as f64 / (a.width * a.height * 3) as f64;
    Ok(10.0 * (255.0f64 * 255.0 / mse).log10())
}

fn luma(p: &[u8; 4]) -> f64 {
    0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2])
}

/// Mean SSIM of the luma channel, 1.0 = identical. Images smaller than the 8x8 window
/// use a single window covering the whole image.
pub fn ssim(a: &RgbaImage<'_>, b: &RgbaImage<'_>) -> Result<f64, String> {
    check_pair(a, b)?;
    let (w, h) = (a.width, a.height);
    let la: Vec<f64> = a.rgba.as_chunks::<4>().0.iter().map(luma).collect();
    let lb: Vec<f64> = b.rgba.as_chunks::<4>().0.iter().map(luma).collect();
    let win_w = 8.min(w);
    let win_h = 8.min(h);
    let c1 = (0.01f64 * 255.0).powi(2);
    let c2 = (0.03f64 * 255.0).powi(2);
    let n = (win_w * win_h) as f64;
    let mut total = 0.0;
    let mut count = 0usize;
    let mut y = 0;
    while y + win_h <= h {
        let mut x = 0;
        while x + win_w <= w {
            let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for yy in y..y + win_h {
                let row = yy * w;
                for xx in x..x + win_w {
                    let (va, vb) = (la[row + xx], lb[row + xx]);
                    sa += va;
                    sb += vb;
                    saa += va * va;
                    sbb += vb * vb;
                    sab += va * vb;
                }
            }
            let (ma, mb) = (sa / n, sb / n);
            let (va, vb, cov) = (saa / n - ma * ma, sbb / n - mb * mb, sab / n - ma * mb);
            total += ((2.0 * ma * mb + c1) * (2.0 * cov + c2))
                / ((ma * ma + mb * mb + c1) * (va + vb + c2));
            count += 1;
            x += 4;
        }
        y += 4;
    }
    Ok(total / count.max(1) as f64)
}

fn srgb_to_linear(v: u8) -> f64 {
    let c = f64::from(v) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// sRGB 8-bit to CIE L*a*b* (D65).
pub fn srgb_to_lab(r: u8, g: u8, b: u8) -> [f64; 3] {
    let (r, g, b) = (srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b));
    let x = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047;
    let y = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b;
    let z = (0.0193339 * r + 0.119_192 * g + 0.9503041 * b) / 1.08883;
    let f = |t: f64| {
        if t > 216.0 / 24389.0 {
            t.cbrt()
        } else {
            (24389.0 / 27.0 * t + 16.0) / 116.0
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// CIE76 colour difference statistics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabDeltaE {
    pub mean: f64,
    pub p99: f64,
    pub max: f64,
}

/// Per-pixel CIE76 delta E (Euclidean L*a*b* distance); a colourimetric error only.
pub fn lab_delta_e76(a: &RgbaImage<'_>, b: &RgbaImage<'_>) -> Result<LabDeltaE, String> {
    check_pair(a, b)?;
    let mut des: Vec<f64> = a
        .rgba
        .as_chunks::<4>().0.iter()
        .zip(b.rgba.as_chunks::<4>().0.iter())
        .map(|(pa, pb)| {
            if pa[..3] == pb[..3] {
                return 0.0;
            }
            let la = srgb_to_lab(pa[0], pa[1], pa[2]);
            let lb = srgb_to_lab(pb[0], pb[1], pb[2]);
            ((la[0] - lb[0]).powi(2) + (la[1] - lb[1]).powi(2) + (la[2] - lb[2]).powi(2)).sqrt()
        })
        .collect();
    let mean = des.iter().sum::<f64>() / des.len() as f64;
    des.sort_by(|x, y| x.total_cmp(y));
    let rank = ((0.99 * des.len() as f64).ceil() as usize).clamp(1, des.len());
    Ok(LabDeltaE {
        mean,
        p99: des[rank - 1],
        max: *des.last().unwrap_or(&0.0),
    })
}

/// All metrics for one image pair.
#[derive(Clone, Copy, Debug)]
pub struct ImageDiffReport {
    pub width: usize,
    pub height: usize,
    pub mean_abs_error: f64,
    pub psnr_db: f64,
    pub ssim: f64,
    pub lab_delta_e76: LabDeltaE,
}

pub fn compare_images(a: &RgbaImage<'_>, b: &RgbaImage<'_>) -> Result<ImageDiffReport, String> {
    Ok(ImageDiffReport {
        width: a.width,
        height: a.height,
        mean_abs_error: mean_abs_error(a, b)?,
        psnr_db: psnr_db(a, b)?,
        ssim: ssim(a, b)?,
        lab_delta_e76: lab_delta_e76(a, b)?,
    })
}

impl ImageDiffReport {
    pub fn to_json(&self) -> Value {
        json!({
            "width": self.width,
            "height": self.height,
            "mean_abs_error_0_255": self.mean_abs_error,
            "psnr_db": if self.psnr_db.is_finite() { json!(self.psnr_db) } else { Value::Null },
            "identical": !self.psnr_db.is_finite(),
            "ssim_luma": self.ssim,
            "lab_delta_e76_mean": self.lab_delta_e76.mean,
            "lab_delta_e76_p99": self.lab_delta_e76.p99,
            "lab_delta_e76_max": self.lab_delta_e76.max,
            "note": "lab_delta_e76 is a CIE76 colour difference, not FLIP; no spatial perceptual model",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: usize, h: usize, c: [u8; 3]) -> Vec<u8> {
        (0..w * h).flat_map(|_| [c[0], c[1], c[2], 255]).collect()
    }

    fn gradient(w: usize, h: usize) -> Vec<u8> {
        let mut v = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let g = ((x * 255) / (w - 1)) as u8;
                v.extend_from_slice(&[g, (y * 255 / (h - 1)) as u8, 128, 255]);
            }
        }
        v
    }

    fn img(w: usize, h: usize, d: &[u8]) -> RgbaImage<'_> {
        RgbaImage {
            width: w,
            height: h,
            rgba: d,
        }
    }

    #[test]
    fn identical_images() {
        let d = gradient(32, 32);
        let r = compare_images(&img(32, 32, &d), &img(32, 32, &d)).unwrap();
        assert_eq!(r.mean_abs_error, 0.0);
        assert!(r.psnr_db.is_infinite());
        assert!((r.ssim - 1.0).abs() < 1e-12);
        assert_eq!(r.lab_delta_e76.max, 0.0);
    }

    #[test]
    fn known_values_for_solid_offset() {
        let a = solid(16, 16, [100, 100, 100]);
        let b = solid(16, 16, [110, 110, 110]);
        let (ia, ib) = (img(16, 16, &a), img(16, 16, &b));
        assert!((mean_abs_error(&ia, &ib).unwrap() - 10.0).abs() < 1e-12);
        let expect = 10.0 * (255.0f64 * 255.0 / 100.0).log10();
        assert!((psnr_db(&ia, &ib).unwrap() - expect).abs() < 1e-9);
        // Same flat structure, small luminance shift: SSIM stays high but below 1.
        let s = ssim(&ia, &ib).unwrap();
        assert!(s < 1.0 && s > 0.9, "ssim {s}");
    }

    #[test]
    fn lab_black_white_is_100() {
        let l = srgb_to_lab(255, 255, 255);
        assert!((l[0] - 100.0).abs() < 0.01 && l[1].abs() < 0.01 && l[2].abs() < 0.01);
        let a = solid(8, 8, [0, 0, 0]);
        let b = solid(8, 8, [255, 255, 255]);
        let de = lab_delta_e76(&img(8, 8, &a), &img(8, 8, &b)).unwrap();
        assert!((de.mean - 100.0).abs() < 0.01);
    }

    #[test]
    fn ssim_drops_for_structure_change() {
        let a = gradient(64, 64);
        let mut noisy = a.clone();
        let mut s = 12345u32;
        for p in noisy.as_chunks_mut::<4>().0.iter_mut() {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            let n = ((s >> 24) as i32 - 128) / 2;
            for c in &mut p[..3] {
                *c = (i32::from(*c) + n).clamp(0, 255) as u8;
            }
        }
        let inverted: Vec<u8> = a
            .as_chunks::<4>().0.iter()
            .flat_map(|p| [255 - p[0], 255 - p[1], 255 - p[2], 255])
            .collect();
        let (ia, in_, iv) = (img(64, 64, &a), img(64, 64, &noisy), img(64, 64, &inverted));
        let s_noise = ssim(&ia, &in_).unwrap();
        let s_inv = ssim(&ia, &iv).unwrap();
        assert!(s_noise < 0.99 && s_noise > s_inv, "{s_noise} {s_inv}");
        assert!(s_inv < 0.5, "inverted ssim {s_inv}");
        assert!(psnr_db(&ia, &in_).unwrap() > psnr_db(&ia, &iv).unwrap());
    }

    #[test]
    fn rejects_bad_input() {
        let a = solid(4, 4, [0; 3]);
        let b = solid(5, 4, [0; 3]);
        assert!(compare_images(&img(4, 4, &a), &img(5, 4, &b)).is_err());
        assert!(mean_abs_error(&img(4, 4, &a[..10]), &img(4, 4, &a)).is_err());
    }
}
