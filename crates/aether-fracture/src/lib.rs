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

use std::collections::BTreeMap;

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
        .solids
        .into_iter()
        .map(|solid| solid.mesh)
        .collect())
}

struct Cooked {
    solids: Vec<mesh::Solid>,
    frames: BTreeMap<usize, cut::Frame>,
    eps: f64,
}

fn cook(source: &Mesh, pattern: Pattern<'_>, interior: Interior) -> Result<Cooked, Error> {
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
    let mut frames = BTreeMap::new();
    let mut triangle_count = 0;
    match pattern {
        Pattern::Planes(planes) => {
            if planes.len() > 256 {
                return Err(Error::new(LIMIT, "more than 256 planes"));
            }
            pieces = input;
            for (id, raw) in planes.iter().enumerate() {
                let frame = cut::Frame::new(raw.point.into(), raw.normal.into())?;
                frames.insert(id, frame);
                let mut next = Vec::new();
                triangle_count = 0;
                for solid in pieces {
                    cut::charge(&mut budget, solid.mesh.triangles.len())?;
                    match frame.split(&solid, id, interior, eps)? {
                        Some((negative, positive)) => {
                            append_pieces(
                                &mut next,
                                &mut triangle_count,
                                negative.components(eps, CUT)?,
                            )?;
                            append_pieces(
                                &mut next,
                                &mut triangle_count,
                                positive.components(eps, CUT)?,
                            )?;
                        }
                        None => append_pieces(&mut next, &mut triangle_count, [solid])?,
                    }
                }
                pieces = next;
            }
        }
        Pattern::Voronoi(raw_sites) => {
            if raw_sites.len() > 256 {
                return Err(Error::new(LIMIT, "more than 256 Voronoi sites"));
            }
            let sites: Vec<DVec3> = raw_sites.iter().copied().map(DVec3::from).collect();
            if sites.is_empty() || sites.iter().any(|site| !mesh::valid_position(*site)) {
                return Err(Error::new(
                    SETTINGS,
                    "expected finite, in-range Voronoi sites",
                ));
            }
            for (i, &site) in sites.iter().enumerate() {
                for (j, &other) in sites[..i].iter().enumerate() {
                    if (site - other).length() <= eps {
                        return Err(Error::new(SETTINGS, "coincident Voronoi sites"));
                    }
                    let frame = cut::Frame::new((site + other) * 0.5, site - other)?;
                    frames.insert(j * sites.len() + i, frame);
                }
            }
            for i in 0..sites.len() {
                for source in &input {
                    let mut solid = source.clone();
                    for j in 0..sites.len() {
                        if i == j {
                            continue;
                        }
                        let (lo, hi) = (i.min(j), i.max(j));
                        let cut = lo * sites.len() + hi;
                        cut::charge(&mut budget, solid.mesh.triangles.len())?;
                        solid = frames[&cut].keep(solid, cut, i == lo, interior, eps)?;
                        if solid.mesh.triangles.is_empty() {
                            break;
                        }
                    }
                    append_pieces(
                        &mut pieces,
                        &mut triangle_count,
                        solid.components(eps, CUT)?,
                    )?;
                }
            }
        }
    }
    let total: f64 = pieces.iter().map(|part| part.mesh.signed_volume()).sum();
    if pieces.is_empty() || (volume - total).abs() > volume * 1e-7 {
        return Err(Error::new(CUT, "fracture did not conserve signed volume"));
    }
    Ok(Cooked {
        solids: pieces,
        frames,
        eps,
    })
}

fn append_pieces(
    pieces: &mut Vec<mesh::Solid>,
    triangle_count: &mut usize,
    new_pieces: impl IntoIterator<Item = mesh::Solid>,
) -> Result<(), Error> {
    for piece in new_pieces {
        *triangle_count += piece.mesh.triangles.len();
        if pieces.len() == MAX_PIECES || *triangle_count > MAX_TRIANGLES {
            return Err(Error::new(LIMIT, "too many output pieces or triangles"));
        }
        pieces.push(piece);
    }
    Ok(())
}
