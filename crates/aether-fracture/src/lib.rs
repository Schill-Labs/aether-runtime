//! CPU mesh fracture and deterministic, solver-independent destruction.

mod asset;
mod cut;
mod mesh;
mod runtime;
#[cfg(test)]
mod tests;

pub use asset::{Bond, FractureAsset, Hierarchy, ASSET_SCHEMA};
pub use mesh::{Mesh, Triangle};
pub use runtime::{
    BreakReport, DebrisEvent, DebrisPolicy, Destruction, Island, Motion, Split, Strain,
};

use aether_diag::CodeInfo;
use glam::DVec3;

/// A registered diagnostic with an actionable failure reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    code: &'static str,
    pub message: String,
}

impl Error {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn code_info(&self) -> &'static CodeInfo {
        aether_diag::require_code(self.code).expect("registered fracture code")
    }

    pub fn code(&self) -> &'static str {
        self.code
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for Error {}

const MESH: &str = "AE-FR-0001";
const SETTINGS: &str = "AE-FR-0002";
const CUT: &str = "AE-FR-0003";
const ASSET: &str = "AE-FR-0004";
const LIMIT: &str = "AE-FR-0005";
const MAX_PIECES: usize = 4096;
const MAX_TRIANGLES: usize = 1_000_000;
const MAX_OPERATIONS: usize = 20_000_000;

/// A level set through `point` with a nonzero normal in mesh-local coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CutPlane {
    pub point: [f64; 3],
    pub normal: [f64; 3],
}

/// Interior artwork is projected in mesh-local space using one frame per cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interior {
    pub material: u32,
    pub uv_per_unit: f64,
}

/// Ordered planar cuts or Euclidean Voronoi sites in mesh-local space.
#[derive(Clone, Copy, Debug)]
pub enum Pattern<'a> {
    Planes(&'a [CutPlane]),
    Voronoi(&'a [[f64; 3]]),
}

/// Cook closed mesh pieces in stable plane/site and surface traversal order.
pub fn fracture_mesh(
    source: &Mesh,
    pattern: Pattern<'_>,
    interior: Interior,
) -> Result<Vec<Mesh>, Error> {
    Ok(cook(source, pattern, interior)?
        .0
        .into_iter()
        .map(|solid| solid.mesh)
        .collect())
}

fn cook(
    source: &Mesh,
    pattern: Pattern<'_>,
    interior: Interior,
) -> Result<(Vec<mesh::Solid>, f64), Error> {
    if !interior.uv_per_unit.is_finite() || interior.uv_per_unit <= 0.0 {
        return Err(Error::new(
            SETTINGS,
            "interior UV scale must be positive and finite",
        ));
    }
    let extent = source.extent()?;
    let eps = extent * 1e-10;
    let input = mesh::Solid::source(source).components(eps, MESH)?;
    let volume: f64 = input.iter().map(|part| part.mesh.signed_volume()).sum();
    let mut budget = MAX_OPERATIONS;
    let mut pieces = Vec::new();
    match pattern {
        Pattern::Planes(planes) => {
            if planes.len() > 256 {
                return Err(Error::new(LIMIT, "more than 256 planes"));
            }
            pieces = input;
            for (id, raw) in planes.iter().enumerate() {
                let frame = cut::Frame::new(raw.point.into(), raw.normal.into())?;
                let mut next = Vec::new();
                for solid in pieces {
                    cut::charge(&mut budget, solid.mesh.triangles.len())?;
                    match frame.split(&solid, id, interior, eps)? {
                        Some((negative, positive)) => {
                            next.extend(negative.components(eps, CUT)?);
                            next.extend(positive.components(eps, CUT)?);
                        }
                        None => next.push(solid),
                    }
                    if next.len() > MAX_PIECES {
                        return Err(Error::new(LIMIT, "too many pieces"));
                    }
                }
                pieces = next;
            }
        }
        Pattern::Voronoi(raw_sites) => {
            let sites: Vec<DVec3> = raw_sites.iter().copied().map(DVec3::from).collect();
            if sites.len() > 256 {
                return Err(Error::new(LIMIT, "more than 256 Voronoi sites"));
            }
            if sites.is_empty() || sites.iter().any(|site| !mesh::valid_position(*site)) {
                return Err(Error::new(
                    SETTINGS,
                    "expected finite, in-range Voronoi sites",
                ));
            }
            for (i, &site) in sites.iter().enumerate() {
                for &other in &sites[..i] {
                    if (site - other).length() <= eps {
                        return Err(Error::new(SETTINGS, "coincident Voronoi sites"));
                    }
                }
            }
            for (i, &site) in sites.iter().enumerate() {
                for source in &input {
                    let mut solid = source.clone();
                    for (j, &other) in sites.iter().enumerate() {
                        if i == j {
                            continue;
                        }
                        let (lo, hi) = (i.min(j), i.max(j));
                        let frame = cut::Frame::new((site + other) * 0.5, sites[hi] - sites[lo])?;
                        cut::charge(&mut budget, solid.mesh.triangles.len())?;
                        solid = frame.keep(solid, lo * sites.len() + hi, i == lo, interior, eps)?;
                        if solid.mesh.triangles.is_empty() {
                            break;
                        }
                    }
                    pieces.extend(solid.components(eps, CUT)?);
                    if pieces.len() > MAX_PIECES {
                        return Err(Error::new(LIMIT, "too many pieces"));
                    }
                }
            }
        }
    }
    let total: f64 = pieces.iter().map(|part| part.mesh.signed_volume()).sum();
    if pieces.is_empty() || (volume - total).abs() > volume * 1e-7 {
        return Err(Error::new(CUT, "fracture did not conserve signed volume"));
    }
    if pieces
        .iter()
        .map(|part| part.mesh.triangles.len())
        .sum::<usize>()
        > MAX_TRIANGLES
    {
        return Err(Error::new(LIMIT, "too many output triangles"));
    }
    Ok((pieces, eps))
}
