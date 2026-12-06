use crate::reference::valid_radiance;
use crate::{
    codes, grid_len, unit, valid_position, GiError, IrradianceProbe, Ray, TraceSample, WorldCache,
};
use glam::{Mat4, Vec2, Vec3};

const SCREEN_ERROR: GiError = GiError::new(
    codes::GI_QUERY,
    "invalid screen projection, buffer, pixel, or trace settings",
);

/// A visible opaque surface from the renderer's geometry buffer.
#[derive(Clone, Copy, Debug)]
pub struct ScreenPixel {
    position: Vec3,
    normal: Vec3,
    radiance: Vec3,
}

impl ScreenPixel {
    pub fn new(position: Vec3, normal: Vec3, radiance: Vec3) -> Result<Self, GiError> {
        let normal = unit(normal).ok_or(SCREEN_ERROR)?;
        if !valid_position(position) || !valid_radiance(radiance) {
            return Err(SCREEN_ERROR);
        }
        Ok(Self {
            position,
            normal,
            radiance,
        })
    }

    pub fn position(self) -> Vec3 {
        self.position
    }

    pub fn normal(self) -> Vec3 {
        self.normal
    }
}

/// World-space step size, pixel surface thickness, and a hard step budget.
#[derive(Clone, Copy, Debug)]
pub struct ScreenTrace {
    stride: f32,
    thickness: f32,
    max_steps: u32,
}

impl ScreenTrace {
    pub fn new(stride: f32, thickness: f32, max_steps: u32) -> Result<Self, GiError> {
        if !stride.is_finite()
            || stride <= 0.0
            || !thickness.is_finite()
            || thickness <= 0.0
            || !(1..=4096).contains(&max_steps)
        {
            return Err(SCREEN_ERROR);
        }
        Ok(Self {
            stride,
            thickness,
            max_steps,
        })
    }
}

/// Row-major G-buffer with top-left origin and WebGPU clip depth in [0, 1].
#[derive(Debug)]
pub struct ScreenBuffer {
    size: [usize; 2],
    view_projection: Mat4,
    pixels: Vec<Option<ScreenPixel>>,
}

impl ScreenBuffer {
    pub fn new(
        size: [usize; 2],
        view_projection: Mat4,
        pixels: Vec<Option<ScreenPixel>>,
    ) -> Result<Self, GiError> {
        let count = grid_len([size[0], size[1], 1], 16 * 1024 * 1024)?;
        let determinant = view_projection.determinant();
        if count != pixels.len()
            || !view_projection.is_finite()
            || determinant == 0.0
            || !determinant.is_finite()
        {
            return Err(SCREEN_ERROR);
        }
        Ok(Self {
            size,
            view_projection,
            pixels,
        })
    }

    pub fn pixel(&self, [x, y]: [usize; 2]) -> Option<ScreenPixel> {
        if x >= self.size[0] || y >= self.size[1] {
            return None;
        }
        self.pixels[y * self.size[0] + x]
    }

    fn project(&self, position: Vec3) -> Option<[usize; 2]> {
        let clip = self.view_projection * position.extend(1.0);
        if !clip.is_finite() || clip.w <= 0.0 || clip.z < 0.0 || clip.z > clip.w {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        let xy = Vec2::new(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
        if xy.cmplt(Vec2::ZERO).any() || xy.cmpge(Vec2::ONE).any() {
            return None;
        }
        Some(
            (xy * Vec2::new(self.size[0] as f32, self.size[1] as f32))
                .as_uvec2()
                .to_array()
                .map(|i| i as usize),
        )
    }

    /// Intersect sampled visible pixel planes along the ray using a thickness and reprojection test.
    pub fn trace(&self, ray: Ray, settings: ScreenTrace) -> Option<TraceSample> {
        // shortcut: fixed world-space steps can miss thin screen features, replace with Hi-Z traversal for frame dispatch.
        for step in 0..settings.max_steps {
            let start = f64::from(ray.min) + f64::from(step) * f64::from(settings.stride);
            if start > f64::from(ray.max) {
                break;
            }
            let end = (start + f64::from(settings.stride)).min(f64::from(ray.max));
            for t in [start, end] {
                let Some(pixel_coord) = self.project(ray.at(t as f32)) else {
                    continue;
                };
                let Some(pixel) = self.pixel(pixel_coord) else {
                    continue;
                };
                let facing = pixel.normal.dot(ray.direction);
                if facing > -1.0e-5 {
                    continue;
                }
                let t_hit = f64::from((pixel.position - ray.origin).dot(pixel.normal) / facing);
                if t_hit < start || t_hit > end {
                    continue;
                }
                let p = ray.at(t_hit as f32);
                if p.distance_squared(pixel.position) <= settings.thickness * settings.thickness
                    && self.project(p) == Some(pixel_coord)
                {
                    return TraceSample::new(pixel.radiance, t_hit as f32).ok();
                }
            }
        }
        None
    }
}

/// View-local radiance probes over a downsampled G-buffer.
#[derive(Debug)]
pub struct ScreenProbes<'a> {
    view: &'a ScreenBuffer,
    dimensions: [usize; 2],
    tile: usize,
    probes: Vec<Option<(ScreenPixel, IrradianceProbe)>>,
}

impl<'a> ScreenProbes<'a> {
    /// Sample the nearest visible pixel to each tile's center. The callback supplies
    /// the ray's incoming radiance, typically from the screen and offscreen fallback chain.
    pub fn capture(
        view: &'a ScreenBuffer,
        tile: usize,
        bias: f32,
        distance: f32,
        mut trace: impl FnMut(Ray) -> TraceSample,
    ) -> Result<Self, GiError> {
        Ray::new(Vec3::ZERO, Vec3::X, bias, distance)?;
        if !(1..=64).contains(&tile) || bias <= 0.0 || distance <= bias {
            return Err(SCREEN_ERROR);
        }
        let dimensions = view.size.map(|n| n.div_ceil(tile));
        let count = grid_len([dimensions[0], dimensions[1], 1], 32_768)?;
        let mut probes = Vec::with_capacity(count);
        for y in 0..dimensions[1] {
            for x in 0..dimensions[0] {
                let [left, top] = [x * tile, y * tile];
                let [right, bottom] = [
                    (left + tile).min(view.size[0]),
                    (top + tile).min(view.size[1]),
                ];
                let [cx, cy] = [(left + right - 1) / 2, (top + bottom - 1) / 2];
                let mut best = None;
                for py in top..bottom {
                    for px in left..right {
                        let d = cx.abs_diff(px).pow(2) + cy.abs_diff(py).pow(2);
                        if let Some(pixel) = view.pixel([px, py]) {
                            if best.is_none_or(|(old, _)| d < old) {
                                best = Some((d, pixel));
                            }
                        }
                    }
                }
                let probe = if let Some((_, pixel)) = best {
                    // Capture the full directional signal. The gather applies the receiving normal.
                    let probe =
                        IrradianceProbe::capture(pixel.position, bias, distance, &mut trace)?;
                    Some((pixel, probe))
                } else {
                    None
                };
                probes.push(probe);
            }
        }
        Ok(Self {
            view,
            dimensions,
            tile,
            probes,
        })
    }

    /// Bilateral gather in screen tiles, with a world-probe fallback for rejected coverage.
    pub fn irradiance(
        &self,
        coord: [usize; 2],
        depth_tolerance: f32,
        world: Option<&WorldCache>,
    ) -> Option<Vec3> {
        if !depth_tolerance.is_finite() || depth_tolerance <= 0.0 {
            return None;
        }
        let pixel = self.view.pixel(coord)?;
        let g = (Vec2::new(coord[0] as f32, coord[1] as f32) + Vec2::splat(0.5)) / self.tile as f32
            - Vec2::splat(0.5);
        let lo = g.floor().as_ivec2();
        let frac = g - lo.as_vec2();
        let mut sum = Vec3::ZERO;
        let mut total = 0.0;
        for (oy, wy) in [(0, 1.0 - frac.y), (1, frac.y)] {
            for (ox, wx) in [(0, 1.0 - frac.x), (1, frac.x)] {
                let x = (lo.x + ox).clamp(0, self.dimensions[0] as i32 - 1) as usize;
                let y = (lo.y + oy).clamp(0, self.dimensions[1] as i32 - 1) as usize;
                if let Some((source, probe)) = &self.probes[y * self.dimensions[0] + x] {
                    let normal = source.normal.dot(pixel.normal);
                    let delta = source.position - pixel.position;
                    let depth = delta
                        .dot(pixel.normal)
                        .abs()
                        .max(delta.dot(source.normal).abs());
                    let weight = wx
                        * wy
                        * ((normal - 0.5) * 2.0).max(0.0)
                        * (1.0 - depth / depth_tolerance).max(0.0);
                    sum += probe.eval(pixel.normal) * weight;
                    total += weight;
                }
            }
        }
        if total > 1.0e-5 {
            Some(sum / total)
        } else {
            world?.irradiance(pixel.position, pixel.normal)
        }
    }
}
