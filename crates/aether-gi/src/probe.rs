use crate::reference::RADIANCE_LIMIT;
use crate::{
    codes, corners, grid_index, grid_len, unit, valid_position, GiError, Ray, TraceSample,
    MAX_COORD,
};
use glam::{Vec2, Vec3};
use std::{f32::consts::PI, ops::Range, sync::OnceLock};

pub const OCT_EDGE: usize = 8;
const OCT_TEXELS: usize = OCT_EDGE * OCT_EDGE;
const PROBE_BUDGET: usize = 32_768;
const VOLUME_ERROR: GiError = GiError::new(
    codes::GI_VOLUME,
    "invalid probe grid, update range, or history weight",
);

/// Directional incoming radiance and first/second distance moments.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OctaTexel {
    pub radiance: Vec3,
    pub mean_distance: f32,
    pub mean_square_distance: f32,
}

impl OctaTexel {
    fn lerp(self, new: Self, t: f32) -> Self {
        Self {
            radiance: self.radiance.lerp(new.radiance, t),
            mean_distance: self.mean_distance + (new.mean_distance - self.mean_distance) * t,
            mean_square_distance: self.mean_square_distance
                + (new.mean_square_distance - self.mean_square_distance) * t,
        }
    }
}

/// Nine cosine-convolved real SH coefficients and a seam-aware octahedral radiance map.
#[derive(Clone, Debug, PartialEq)]
pub struct IrradianceProbe {
    sh: [Vec3; 9],
    oct: [OctaTexel; OCT_TEXELS],
}

impl IrradianceProbe {
    /// Trace the octahedral texel centers and integrate radiance over their solid angles.
    pub fn capture(
        position: Vec3,
        near: f32,
        far: f32,
        mut trace: impl FnMut(Ray) -> TraceSample,
    ) -> Result<Self, GiError> {
        Ray::new(position, Vec3::X, near, far)?;
        let mut sh = [Vec3::ZERO; 9];
        let mut oct = [OctaTexel::default(); OCT_TEXELS];
        for (i, &(direction, weights)) in oct_quadrature().iter().enumerate() {
            let ray = Ray {
                origin: position,
                direction,
                min: near,
                max: far,
            };
            let sample = trace(ray);
            let d = sample.distance();
            if d < near || d > far {
                return Err(GiError::new(
                    codes::GI_QUERY,
                    "probe trace returned a distance outside the ray interval",
                ));
            }
            oct[i] = OctaTexel {
                radiance: sample.radiance(),
                mean_distance: d,
                mean_square_distance: d * d,
            };
            for (weight, coefficient) in weights.into_iter().zip(&mut sh) {
                *coefficient += sample.radiance() * weight;
            }
        }
        Ok(Self { sh, oct })
    }

    /// Coefficients in the shader's basis order, with the cosine convolution applied.
    pub fn coefficients(&self) -> &[Vec3; 9] {
        &self.sh
    }

    /// X-major octahedral texels with no duplicated border.
    pub fn octahedral(&self) -> &[OctaTexel; OCT_TEXELS] {
        &self.oct
    }

    pub fn irradiance(&self, normal: Vec3) -> Option<Vec3> {
        unit(normal).map(|n| self.eval(n))
    }

    pub fn directional(&self, direction: Vec3) -> Option<OctaTexel> {
        unit(direction).map(|n| self.sample_oct(n))
    }

    pub(crate) fn eval(&self, normal: Vec3) -> Vec3 {
        let sum: Vec3 = sh_basis(normal)
            .into_iter()
            .zip(self.sh)
            .map(|(basis, coefficient)| basis * coefficient)
            .sum();
        sum.max(Vec3::ZERO)
    }

    fn sample_oct(&self, direction: Vec3) -> OctaTexel {
        let p =
            (oct_encode(direction) * 0.5 + Vec2::splat(0.5)) * OCT_EDGE as f32 - Vec2::splat(0.5);
        let base = p.floor().as_ivec2();
        let f = p - base.as_vec2();
        let at = |x, y| self.oct[wrap_oct(x, y)];
        let row0 = at(base.x, base.y).lerp(at(base.x + 1, base.y), f.x);
        let row1 = at(base.x, base.y + 1).lerp(at(base.x + 1, base.y + 1), f.x);
        row0.lerp(row1, f.y)
    }

    fn retain_history(&mut self, old: &Self, weight: f32) {
        for (new, old) in self.sh.iter_mut().zip(old.sh) {
            *new = new.lerp(old, weight);
        }
        for (new, old) in self.oct.iter_mut().zip(old.oct) {
            *new = new.lerp(old, weight);
        }
    }
}

fn sh_basis(Vec3 { x, y, z }: Vec3) -> [f32; 9] {
    [
        0.282_094_8,
        0.488_602_52 * y,
        0.488_602_52 * z,
        0.488_602_52 * x,
        1.092_548_5 * x * y,
        1.092_548_5 * y * z,
        0.315_391_57 * (3.0 * z * z - 1.0),
        1.092_548_5 * x * z,
        0.546_274_24 * (x * x - y * y),
    ]
}

fn oct_encode(n: Vec3) -> Vec2 {
    let q = n / n.abs().element_sum();
    let xy = Vec2::new(q.x, q.y);
    if q.z < 0.0 {
        (Vec2::ONE - Vec2::new(xy.y, xy.x).abs()) * sign_nonzero(xy)
    } else {
        xy
    }
}

fn oct_decode(p: Vec2) -> Vec3 {
    let z = 1.0 - p.abs().element_sum();
    let xy = if z < 0.0 {
        (Vec2::ONE - Vec2::new(p.y, p.x).abs()) * sign_nonzero(p)
    } else {
        p
    };
    Vec3::new(xy.x, xy.y, z).normalize()
}

fn sign_nonzero(p: Vec2) -> Vec2 {
    Vec2::new(
        if p.x < 0.0 { -1.0 } else { 1.0 },
        if p.y < 0.0 { -1.0 } else { 1.0 },
    )
}

fn wrap_oct(mut x: i32, mut y: i32) -> usize {
    let n = OCT_EDGE as i32;
    if x < 0 || x >= n {
        x = x.clamp(0, n - 1);
        y = n - 1 - y;
    }
    if y < 0 || y >= n {
        x = n - 1 - x;
        y = y.clamp(0, n - 1);
    }
    (y * n + x) as usize
}

fn oct_quadrature() -> &'static [(Vec3, [f32; 9]); OCT_TEXELS] {
    static TABLE: OnceLock<[(Vec3, [f32; 9]); OCT_TEXELS]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let cells: [(Vec3, f32); OCT_TEXELS] = std::array::from_fn(|i| {
            let corner = Vec2::new((i % OCT_EDGE) as f32, (i / OCT_EDGE) as f32);
            let decode =
                |offset| oct_decode((corner + offset) * (2.0 / OCT_EDGE as f32) - Vec2::ONE);
            let mid = decode(Vec2::splat(0.5));
            let square = [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y].map(decode);
            let area = (0..4)
                .map(|j| {
                    let a = square[j];
                    let b = square[(j + 1) % 4];
                    2.0 * mid
                        .dot(a.cross(b))
                        .abs()
                        .atan2(1.0 + mid.dot(a) + a.dot(b) + b.dot(mid))
                })
                .sum();
            (mid, area)
        });
        let total_area: f32 = cells.iter().map(|&(_, area)| area).sum();
        let mut mean = [0.0; 9];
        for (direction, area) in cells {
            for (average, basis) in mean.iter_mut().zip(sh_basis(direction)) {
                *average += basis * area / total_area;
            }
        }
        // Remove DC leakage from center quadrature so a constant sky stays constant.
        mean[0] = 0.0;
        let convolution = [
            PI,
            2.0 * PI / 3.0,
            2.0 * PI / 3.0,
            2.0 * PI / 3.0,
            PI / 4.0,
            PI / 4.0,
            PI / 4.0,
            PI / 4.0,
            PI / 4.0,
        ];
        cells.map(|(direction, area)| {
            let basis = sh_basis(direction);
            let weight = std::array::from_fn(|i| {
                (basis[i] - mean[i]) * convolution[i] * (area * (4.0 * PI / total_area))
            });
            (direction, weight)
        })
    })
}

#[derive(Clone, Copy, Debug)]
pub struct WorldGrid {
    /// First probe position in metres.
    pub origin: Vec3,
    pub dimensions: [usize; 3],
    pub spacing: f32,
    pub trace_distance: f32,
    /// Occluder tolerance and minimum visibility uncertainty in metres.
    pub visibility_bias: f32,
}

/// World-space irradiance and radiance cache. Missing or occluded coverage is explicit.
#[derive(Debug)]
pub struct WorldCache {
    grid: WorldGrid,
    probes: Vec<Option<IrradianceProbe>>,
}

impl WorldCache {
    pub fn new(grid: WorldGrid) -> Result<Self, GiError> {
        let count = grid_len(grid.dimensions, PROBE_BUDGET)?;
        let last =
            grid.origin + Vec3::from_array(grid.dimensions.map(|n| (n - 1) as f32)) * grid.spacing;
        if !valid_position(grid.origin)
            || !valid_position(last)
            || !grid.spacing.is_finite()
            || grid.spacing < 1.0e-6
            || grid.spacing < grid.origin.abs().max(last.abs()).max_element() * (2.0 * f32::EPSILON)
            || !grid.visibility_bias.is_finite()
            || grid.visibility_bias < 0.0
            || grid.visibility_bias >= grid.spacing
            || !grid.trace_distance.is_finite()
            || grid.trace_distance <= grid.visibility_bias
            || grid.trace_distance > 2.0 * MAX_COORD
        {
            return Err(VOLUME_ERROR);
        }
        Ok(Self {
            grid,
            probes: vec![None; count],
        })
    }

    pub fn grid(&self) -> WorldGrid {
        self.grid
    }

    pub fn probes(&self) -> &[Option<IrradianceProbe>] {
        &self.probes
    }

    pub fn position(&self, index: usize) -> Option<Vec3> {
        if index >= self.probes.len() {
            return None;
        }
        let [w, h, _] = self.grid.dimensions;
        let p = Vec3::new(
            (index % w) as f32,
            ((index / w) % h) as f32,
            (index / (w * h)) as f32,
        );
        Some(self.grid.origin + p * self.grid.spacing)
    }

    /// Drop stale lighting and distance moments after geometry changes.
    pub fn invalidate(&mut self, range: Range<usize>) -> Result<(), GiError> {
        self.probes.get_mut(range).ok_or(VOLUME_ERROR)?.fill(None);
        Ok(())
    }

    /// Refresh an explicit work range. Results become visible together after all rays validate.
    pub fn update(
        &mut self,
        range: Range<usize>,
        history_weight: f32,
        mut trace: impl FnMut(Ray) -> TraceSample,
    ) -> Result<(), GiError> {
        if self.probes.get(range.clone()).is_none() || !(0.0..1.0).contains(&history_weight) {
            return Err(VOLUME_ERROR);
        }
        let pending = range
            .clone()
            .map(|index| {
                let position = self.position(index).unwrap();
                let mut probe =
                    IrradianceProbe::capture(position, 0.0, self.grid.trace_distance, &mut trace)?;
                if let Some(old) = &self.probes[index] {
                    probe.retain_history(old, history_weight);
                }
                Ok(Some(probe))
            })
            .collect::<Result<Vec<_>, _>>()?;
        for (slot, probe) in self.probes[range].iter_mut().zip(pending) {
            *slot = probe;
        }
        Ok(())
    }

    pub fn irradiance(&self, position: Vec3, normal: Vec3) -> Option<Vec3> {
        let normal = unit(normal)?;
        self.gather(position, |d, probe| {
            let facing = d.map_or(1.0, |v| (0.5 - 0.5 * v.dot(normal)).powi(2));
            (probe.eval(normal), facing)
        })
    }

    pub fn radiance(&self, position: Vec3, direction: Vec3) -> Option<Vec3> {
        let direction = unit(direction)?;
        self.gather(position, |_, probe| {
            (probe.sample_oct(direction).radiance, 1.0)
        })
        .map(|radiance| radiance.clamp(Vec3::ZERO, Vec3::splat(RADIANCE_LIMIT)))
    }

    fn gather(
        &self,
        position: Vec3,
        evaluate: impl Fn(Option<Vec3>, &IrradianceProbe) -> (Vec3, f32),
    ) -> Option<Vec3> {
        if !valid_position(position) {
            return None;
        }
        let coord = (position - self.grid.origin) / self.grid.spacing;
        let dims = self.grid.dimensions;
        let mut base = [0; 3];
        let mut frac = Vec3::ZERO;
        for axis in 0..3 {
            if dims[axis] == 1 {
                if coord[axis].abs() > 0.5 {
                    return None;
                }
            } else {
                let last = (dims[axis] - 1) as f32;
                if coord[axis] < -1.0e-4 || coord[axis] > last + 1.0e-4 {
                    return None;
                }
                let grid = coord[axis].clamp(0.0, last);
                base[axis] = (grid.floor() as usize).min(dims[axis] - 2);
                frac[axis] = grid - base[axis] as f32;
            }
        }

        let mut rgb = Vec3::ZERO;
        let mut total = 0.0;
        let mut visible = 0.0;
        for (offset, spatial) in corners(frac) {
            if spatial == 0.0 {
                continue;
            }
            let index = grid_index(std::array::from_fn(|i| base[i] + offset[i]), dims);
            let Some(probe) = &self.probes[index] else {
                continue;
            };
            let delta = position - self.position(index).unwrap();
            let direction = unit(delta);
            let visibility = direction.map_or(1.0, |n| {
                let moments = probe.sample_oct(n);
                let excess =
                    (delta.length() - self.grid.visibility_bias - moments.mean_distance).max(0.0);
                if excess == 0.0 {
                    return 1.0;
                }
                let mean = f64::from(moments.mean_distance);
                let variance = (f64::from(moments.mean_square_distance) - mean * mean)
                    .max(f64::from(self.grid.visibility_bias).powi(2));
                (variance / (variance + f64::from(excess).powi(2))).powi(3) as f32
            });
            visible += visibility * spatial;
            let (value, facing) = evaluate(direction, probe);
            let weight = visibility * spatial * facing;
            rgb += value * weight;
            total += weight;
        }
        (visible >= 0.05 && total > 1.0e-6).then(|| rgb / total)
    }
}
