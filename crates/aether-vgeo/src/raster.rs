use crate::{ClusterId, ClusterView, Error, Occlusion, OcclusionQuery};
use aether_diag::codes::VG_VIEW;
use glam::{DMat4, DVec4, Mat4, Vec4};

const MAX_PIXELS: usize = 16 * 1024 * 1024;
const SUBPIXELS: i64 = 256;
const HALF_PIXEL: i64 = SUBPIXELS / 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hit {
    pub cluster: ClusterId,
    pub triangle: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// Forward depth in [0, 1]. Clear pixels have depth 1 and no hit.
    pub depth: f32,
    pub hit: Option<Hit>,
}

/// Single-sample, two-sided visibility and depth reference.
#[derive(Clone, Debug, PartialEq)]
pub struct Raster {
    size: [u32; 2],
    samples: Vec<Sample>,
}

impl Raster {
    pub fn new(width: u32, height: u32) -> Result<Self, Error> {
        let count = (width as usize)
            .checked_mul(height as usize)
            .filter(|&n| n != 0 && n <= MAX_PIXELS)
            .ok_or_else(|| Error::new(VG_VIEW, "invalid reference raster dimensions"))?;
        let mut samples = Vec::new();
        samples
            .try_reserve_exact(count)
            .map_err(|_| Error::new(VG_VIEW, "reference raster allocation failed"))?;
        samples.resize(
            count,
            Sample {
                depth: 1.0,
                hit: None,
            },
        );
        Ok(Self {
            size: [width, height],
            samples,
        })
    }

    pub fn samples(&self) -> &[Sample] {
        &self.samples
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    pub fn draw_cluster(
        &mut self,
        cluster: ClusterView<'_>,
        clip_from_mesh: Mat4,
    ) -> Result<(), Error> {
        let matrix = DMat4::from_cols_array(&clip_from_mesh.to_cols_array().map(f64::from));
        if !matrix.is_finite() || matrix.determinant() == 0.0 {
            return Err(Error::new(VG_VIEW, "invalid reference raster clip matrix"));
        }
        let meta = cluster.metadata();
        let vertices: Vec<_> = (0..meta.vertex_count)
            .map(|i| {
                matrix
                    * cluster
                        .vertex(i)
                        .expect("validated packed vertex")
                        .position
                        .as_dvec3()
                        .extend(1.0)
            })
            .collect();
        for triangle in 0..meta.triangle_count {
            let indices = cluster
                .triangle(triangle)
                .expect("validated packed triangle");
            self.draw(
                indices.map(|index| vertices[usize::from(index)]),
                Hit {
                    cluster: cluster.id,
                    triangle,
                },
            );
        }
        Ok(())
    }

    pub fn draw_triangle(&mut self, clip: [Vec4; 3], hit: Hit) -> Result<(), Error> {
        if clip.iter().any(|p| !p.is_finite()) {
            return Err(Error::new(VG_VIEW, "non-finite clip triangle"));
        }
        self.draw(clip.map(|p| p.as_dvec4()), hit);
        Ok(())
    }

    fn draw(&mut self, clip: [DVec4; 3], hit: Hit) {
        let planes = [
            DVec4::new(1.0, 0.0, 0.0, 1.0),
            DVec4::new(-1.0, 0.0, 0.0, 1.0),
            DVec4::new(0.0, 1.0, 0.0, 1.0),
            DVec4::new(0.0, -1.0, 0.0, 1.0),
            DVec4::Z,
            DVec4::new(0.0, 0.0, -1.0, 1.0),
        ];
        let mut polygon = Vec::from(clip);
        let mut clipped = Vec::with_capacity(9);
        for plane in planes {
            let Some(&last) = polygon.last() else {
                return;
            };
            let mut previous = last;
            let mut prev_dist = plane.dot(previous);
            for &current in &polygon {
                let distance = plane.dot(current);
                if (distance < 0.0) != (prev_dist < 0.0) {
                    // Canonical inside/outside order produces identical intersections on shared edges.
                    let (inside, outside, d_in, d_out) = if distance < 0.0 {
                        (previous, current, prev_dist, distance)
                    } else {
                        (current, previous, distance, prev_dist)
                    };
                    clipped.push((inside * -d_out + outside * d_in) / (d_in - d_out));
                }
                if distance >= 0.0 {
                    clipped.push(current);
                }
                previous = current;
                prev_dist = distance;
            }
            std::mem::swap(&mut polygon, &mut clipped);
            clipped.clear();
        }
        if polygon.len() < 3 || polygon.iter().any(|p| p.w <= 0.0) {
            return;
        }
        let [width, height] = self.size.map(f64::from);
        let mut projected = polygon.into_iter().map(|point| {
            let ndc = point / point.w;
            let x =
                ((0.5 + 0.5 * ndc.x.clamp(-1.0, 1.0)) * width * SUBPIXELS as f64).round() as i64;
            let y =
                ((0.5 - 0.5 * ndc.y.clamp(-1.0, 1.0)) * height * SUBPIXELS as f64).round() as i64;
            ScreenVertex {
                xy: [x, y],
                depth: ndc.z.clamp(0.0, 1.0),
            }
        });
        let first = projected.next().expect("nonempty clipped triangle");
        let mut previous = projected.next().expect("nonempty clipped triangle");
        for current in projected {
            self.fill([first, previous, current], hit);
            previous = current;
        }
    }

    fn fill(&mut self, mut vertices: [ScreenVertex; 3], hit: Hit) {
        let mut area = edge(vertices[0].xy, vertices[1].xy, vertices[2].xy);
        if area == 0 {
            return;
        }
        if area < 0 {
            vertices.swap(1, 2);
            area = -area;
        }
        let [a, b, c] = vertices.map(|v| v.xy);
        let edges = [(b, c), (c, a), (a, b)];
        let include = edges.map(|(a, b)| b[1] < a[1] || (b[1] == a[1] && b[0] > a[0]));
        let minimum = |axis: usize| {
            let fixed = a[axis].min(b[axis]).min(c[axis]);
            ((fixed - HALF_PIXEL + SUBPIXELS - 1).div_euclid(SUBPIXELS)).max(0)
        };
        let maximum = |axis: usize| {
            let fixed = a[axis].max(b[axis]).max(c[axis]);
            ((fixed - HALF_PIXEL).div_euclid(SUBPIXELS)).min(i64::from(self.size[axis]) - 1)
        };
        for y in minimum(1)..=maximum(1) {
            for x in minimum(0)..=maximum(0) {
                let p = [x * SUBPIXELS + HALF_PIXEL, y * SUBPIXELS + HALF_PIXEL];
                let weights = edges.map(|(a, b)| edge(a, b, p));
                if weights
                    .iter()
                    .zip(include)
                    .any(|(&weight, inclusive)| weight < 0 || (weight == 0 && !inclusive))
                {
                    continue;
                }
                let depth = weights
                    .into_iter()
                    .zip(vertices)
                    .map(|(weight, v)| weight as f64 * v.depth)
                    .sum::<f64>()
                    / area as f64;
                let depth = depth.clamp(0.0, 1.0) as f32;
                let sample = &mut self.samples[y as usize * self.size[0] as usize + x as usize];
                if depth < sample.depth
                    || (depth == sample.depth && sample.hit.is_none_or(|old| hit < old))
                {
                    *sample = Sample {
                        depth,
                        hit: Some(hit),
                    };
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct ScreenVertex {
    xy: [i64; 2],
    depth: f64,
}

fn edge(a: [i64; 2], b: [i64; 2], p: [i64; 2]) -> i64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

#[derive(Clone, Debug)]
struct DepthLevel {
    size: [usize; 2],
    depth: Vec<f32>,
}

/// CPU maximum-depth pyramid. A parent texel covers up to four children,
/// including the last row and column of odd-sized levels.
#[derive(Clone, Debug)]
pub struct DepthPyramid {
    levels: Vec<DepthLevel>,
}

impl DepthPyramid {
    pub fn from_raster(raster: &Raster) -> Self {
        let mut levels = vec![DepthLevel {
            size: raster.size.map(|size| size as usize),
            depth: raster.samples.iter().map(|p| p.depth).collect(),
        }];
        while let Some(previous) = levels.last().filter(|l| l.size != [1, 1]) {
            let [width, height] = previous.size;
            let size = previous.size.map(|n| n.div_ceil(2));
            let mut depth = Vec::with_capacity(size[0] * size[1]);
            for y in 0..size[1] {
                for x in 0..size[0] {
                    let mut farthest: f32 = 0.0;
                    for sy in 2 * y..(2 * y + 2).min(height) {
                        for sx in 2 * x..(2 * x + 2).min(width) {
                            farthest = farthest.max(previous.depth[sy * width + sx]);
                        }
                    }
                    depth.push(farthest);
                }
            }
            levels.push(DepthLevel { size, depth });
        }
        Self { levels }
    }
}

impl Occlusion for DepthPyramid {
    fn occluded(&self, query: OcclusionQuery) -> bool {
        if !(0.0..=1.0).contains(&query.nearest_depth)
            || (0..2).any(|axis| {
                !(0.0..query.max_uv[axis]).contains(&query.min_uv[axis]) || query.max_uv[axis] > 1.0
            })
        {
            return false;
        }
        let size = self.levels[0].size;
        let span = (0..2)
            .map(|axis| (query.max_uv[axis] - query.min_uv[axis]) * size[axis] as f64)
            .fold(0.0, f64::max);
        let mip = (span.max(1.0).log2().floor() as usize).min(self.levels.len() - 1);
        let level = &self.levels[mip];
        let texel = |uv: [f64; 2], axis: usize| {
            ((uv[axis] * size[axis] as f64 / (1usize << mip) as f64) as usize)
                .min(level.size[axis] - 1)
        };
        for y in texel(query.min_uv, 1)..=texel(query.max_uv, 1) {
            for x in texel(query.min_uv, 0)..=texel(query.max_uv, 0) {
                let farthest = level.depth[y * level.size[0] + x];
                if f64::from(farthest.next_up()) >= query.nearest_depth {
                    return false;
                }
            }
        }
        true
    }
}
