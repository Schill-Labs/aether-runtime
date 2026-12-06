#![forbid(unsafe_code)]
//! Software geometry, radiance caching, and deterministic light transport for Aether GI.

mod clipmap;
mod geometry;
mod probe;
mod reference;
mod reflections;
mod screen;
mod sdf;
mod surface;

pub use clipmap::{ClipLevel, ClipSample, GlobalSdf, SdfHit, SdfInstance, SdfTrace};
pub use geometry::{Hit, Mesh, Ray};
pub use probe::{IrradianceProbe, OctaTexel, WorldCache, WorldGrid, OCT_EDGE};
pub use reference::{
    Lighting, Material, PointLight, ReferenceIntegrator, ReferenceSettings, Scene, TraceSample,
};
pub use reflections::{Reflection, ReflectionSource, ReflectionSources};
pub use screen::{ScreenBuffer, ScreenPixel, ScreenProbes, ScreenTrace};
pub use sdf::{DistanceKind, MeshSdf};
pub use surface::{SurfaceCache, SurfaceLookup};

/// Storage-buffer compute pass for ray marching the global SDF.
pub const CLIPMAP_WGSL: &str = include_str!("../shaders/clipmap.wgsl");
/// Storage-buffer compute pass for visibility-weighted world-probe gathering.
pub const WORLD_GATHER_WGSL: &str = include_str!("../shaders/world_gather.wgsl");

use aether_diag::{codes, CodeInfo};
use glam::Vec3;
use std::fmt;

/// A rejected GI input with a registered Aether diagnostic code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GiError {
    /// Registered diagnostic.
    pub code: CodeInfo,
    /// Input-specific detail.
    pub detail: &'static str,
}

impl GiError {
    const fn new(code: CodeInfo, detail: &'static str) -> Self {
        Self { code, detail }
    }
}

impl fmt::Display for GiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.code, self.detail)
    }
}

impl std::error::Error for GiError {}

const MAX_COORD: f32 = 1.0e9;

fn valid_position(p: Vec3) -> bool {
    p.is_finite() && p.abs().max_element() <= MAX_COORD
}

fn unit(v: Vec3) -> Option<Vec3> {
    v.as_dvec3().try_normalize().map(|d| d.as_vec3())
}

fn grid_len(dim: [usize; 3], limit: usize) -> Result<usize, GiError> {
    dim.into_iter()
        .try_fold(1usize, usize::checked_mul)
        .filter(|&n| n > 0 && n <= limit)
        .ok_or(GiError::new(codes::GI_VOLUME, "invalid or oversized grid"))
}

fn grid_index([x, y, z]: [usize; 3], [w, h, _]: [usize; 3]) -> usize {
    (z * h + y) * w + x
}

fn corners(f: Vec3) -> impl Iterator<Item = ([usize; 3], f32)> {
    (0..8).map(move |i| {
        let bits = [i & 1, (i >> 1) & 1, i >> 2];
        let weight = (0..3)
            .map(|axis| {
                if bits[axis] == 1 {
                    f[axis]
                } else {
                    1.0 - f[axis]
                }
            })
            .product();
        (bits, weight)
    })
}
