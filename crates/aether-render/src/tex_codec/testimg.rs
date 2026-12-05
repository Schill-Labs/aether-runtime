//! Procedural test images and error metrics for the texture codecs (tests and the quality example).

/// Small deterministic generator (xorshift64).
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// `(name, rgba)` images of `size x size`: smooth gradients, noise, sharp two-colour edges,
/// alpha cut-outs, a normal-map-like field and a photo-like mix.
pub fn test_images(size: usize) -> Vec<(&'static str, Vec<u8>)> {
    let mut v = Vec::new();
    let mk = |f: &mut dyn FnMut(usize, usize) -> [u8; 4]| {
        let mut d = vec![0u8; size * size * 4];
        for y in 0..size {
            for x in 0..size {
                d[(y * size + x) * 4..][..4].copy_from_slice(&f(x, y));
            }
        }
        d
    };
    let s = size as f32;
    v.push((
        "gradient",
        mk(&mut |x, y| [(x as f32 / s * 255.0) as u8, (y as f32 / s * 255.0) as u8, ((x + y) as f32 / (2.0 * s) * 255.0) as u8, 255]),
    ));
    let mut r = Rng(0x1234_5678_9abc_def1);
    v.push(("noise", mk(&mut |_, _| [(r.next() >> 8) as u8, (r.next() >> 16) as u8, (r.next() >> 24) as u8, 255])));
    // Sharp edges: random half-plane splits between two random colours per 16x16 tile.
    let mut r = Rng(77);
    let tiles = size.div_ceil(16);
    let params: Vec<([u8; 3], [u8; 3], f32, f32)> = (0..tiles * tiles)
        .map(|_| {
            let a = [(r.next() >> 8) as u8, (r.next() >> 8) as u8, (r.next() >> 8) as u8];
            let b = [(r.next() >> 8) as u8, (r.next() >> 8) as u8, (r.next() >> 8) as u8];
            (a, b, r.unit() * std::f32::consts::TAU, r.unit() * 8.0 - 4.0)
        })
        .collect();
    v.push((
        "edges_two_colour",
        mk(&mut |x, y| {
            let p = &params[(y / 16) * tiles + x / 16];
            let (lx, ly) = ((x % 16) as f32 - 7.5, (y % 16) as f32 - 7.5);
            let d = lx * p.2.cos() + ly * p.2.sin() + p.3;
            let c = if d > 0.0 { p.0 } else { p.1 };
            [c[0], c[1], c[2], 255]
        }),
    ));
    // Hard edges between two *gradients* (each side has its own colour ramp): two colour lines.
    let mut r = Rng(99);
    let gparams: Vec<([f32; 3], [f32; 3], [f32; 3], [f32; 3], f32)> = (0..tiles * tiles)
        .map(|_| {
            let mut c = || [r.unit() * 200.0 + 20.0, r.unit() * 200.0 + 20.0, r.unit() * 200.0 + 20.0];
            let (a, b) = (c(), c());
            let da = [(r.unit() - 0.5) * 160.0, (r.unit() - 0.5) * 160.0, (r.unit() - 0.5) * 160.0];
            let db = [(r.unit() - 0.5) * 160.0, (r.unit() - 0.5) * 160.0, (r.unit() - 0.5) * 160.0];
            (a, b, da, db, r.unit() * std::f32::consts::TAU)
        })
        .collect();
    v.push((
        "edges_gradients",
        mk(&mut |x, y| {
            let p = &gparams[(y / 16) * tiles + x / 16];
            let (lx, ly) = ((x % 16) as f32 - 7.5, (y % 16) as f32 - 7.5);
            let d = lx * p.4.cos() + ly * p.4.sin();
            let t = (lx * p.4.sin() - ly * p.4.cos()) / 16.0;
            let (base, grad) = if d > 0.0 { (p.0, p.2) } else { (p.1, p.3) };
            let f = |c: usize| (base[c] + grad[c] * t).clamp(0.0, 255.0) as u8;
            [f(0), f(1), f(2), 255]
        }),
    ));
    v.push((
        "alpha_cutout",
        mk(&mut |x, y| {
            let (dx, dy) = (x as f32 - s * 0.5, y as f32 - s * 0.5);
            let inside = dx * dx + dy * dy < (s * 0.35) * (s * 0.35);
            let stripe = ((x / 5 + y / 7) % 2) as u8;
            if inside {
                [40 + stripe * 150, 160, 60 + stripe * 90, 255]
            } else {
                [200, 30 + stripe * 50, 30, 0]
            }
        }),
    ));
    v.push((
        "alpha_soft",
        mk(&mut |x, y| {
            let a = ((x as f32 / s) * 255.0) as u8;
            [(y * 255 / size) as u8, 90, 200 - (x * 100 / size) as u8, a]
        }),
    ));
    v.push((
        "normal_like",
        mk(&mut |x, y| {
            let (fx, fy) = (x as f32 / s * 9.0, y as f32 / s * 7.0);
            let nx = 0.35 * (fx).sin() * (fy * 0.5).cos() + 0.05 * (fx * 5.0).sin();
            let ny = 0.35 * (fy).sin() * (fx * 0.3).cos() + 0.05 * (fy * 6.0).cos();
            let nz = (1.0f32 - nx * nx - ny * ny).max(0.0).sqrt();
            [((nx * 0.5 + 0.5) * 255.0) as u8, ((ny * 0.5 + 0.5) * 255.0) as u8, ((nz * 0.5 + 0.5) * 255.0) as u8, 255]
        }),
    ));
    let mut r = Rng(4242);
    v.push((
        "photo_like",
        mk(&mut |x, y| {
            let (fx, fy) = (x as f32 / s, y as f32 / s);
            let mut px = [0u8; 4];
            for (c, p) in px.iter_mut().enumerate().take(3) {
                let base = 0.5 + 0.35 * ((fx * (2.0 + c as f32) + fy * 3.0) * std::f32::consts::TAU).sin() + 0.1 * ((fx * 37.0).sin() * (fy * 29.0).cos());
                *p = ((base + (r.unit() - 0.5) * 0.04).clamp(0.0, 1.0) * 255.0) as u8;
            }
            px[3] = 255;
            px
        }),
    ));
    v
}

/// PSNR in dB over `channels` leading channels of each texel (4 = RGBA, 3 = RGB). 99 for identical.
pub fn psnr(a: &[u8], b: &[u8], channels: usize) -> f64 {
    let mut se = 0u64;
    let mut n = 0u64;
    for (x, y) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        for c in 0..channels {
            let d = i64::from(x[c]) - i64::from(y[c]);
            se += (d * d) as u64;
            n += 1;
        }
    }
    if se == 0 {
        return 99.0;
    }
    let mse = se as f64 / n as f64;
    10.0 * (255.0f64 * 255.0 / mse).log10()
}
