use std::collections::BTreeMap;

use glam::DVec2;
use serde::{Deserialize, Serialize};

use crate::cut;
use crate::mesh::Solid;
use crate::{
    cook, DebrisPolicy, Error, Interior, Mesh, Pattern, ASSET, LIMIT, MAX_OPERATIONS, MAX_PIECES,
    MAX_TRIANGLES, SETTINGS,
};

pub const ASSET_SCHEMA: &str = "aether.fracture.v1";
const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_BONDS: usize = 65_536;

/// The measured fracture interface between two pieces.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bond {
    /// Ascending piece IDs, ordered lexicographically in the asset.
    pub pieces: [usize; 2],
    /// Shared surface area in square mesh units.
    pub area: f64,
    /// Accumulated input required to break this bond.
    pub threshold: f64,
}

/// An authored geometry collection tree. IDs are indices in their respective arrays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hierarchy {
    /// Cluster zero is the root. Every other cluster references an earlier cluster.
    pub cluster_parents: Vec<Option<usize>>,
    /// Immediate parent cluster for each geometry piece.
    pub piece_parents: Vec<usize>,
}

impl Hierarchy {
    fn depths(&self, pieces: usize, code: &'static str) -> Result<Vec<usize>, Error> {
        let count = self.cluster_parents.len();
        if count > MAX_PIECES
            || self.piece_parents.len() != pieces
            || self.cluster_parents.first() != Some(&None)
        {
            return Err(Error::new(
                code,
                "expected cluster zero as root and one parent per piece",
            ));
        }
        let mut depths = vec![0; count];
        let mut child_counts = vec![0; count];
        for (id, &parent) in self.cluster_parents.iter().enumerate().skip(1) {
            let parent = parent
                .filter(|&parent| parent < id)
                .ok_or_else(|| Error::new(code, format!("invalid parent of cluster {id}")))?;
            depths[id] = depths[parent] + 1;
            if depths[id] > 64 {
                return Err(Error::new(code, "cluster tree exceeds depth 64"));
            }
            child_counts[parent] += 1;
        }
        for (piece, &parent) in self.piece_parents.iter().enumerate() {
            *child_counts
                .get_mut(parent)
                .ok_or_else(|| Error::new(code, format!("invalid parent of piece {piece}")))? += 1;
        }
        if child_counts.contains(&0) {
            return Err(Error::new(code, "clusters must have at least one child"));
        }
        Ok(depths)
    }

    pub(crate) fn bond_owners(&self, bonds: &[Bond]) -> Vec<Vec<usize>> {
        let depths = self
            .depths(self.piece_parents.len(), ASSET)
            .expect("validated hierarchy");
        let mut owners = vec![Vec::new(); depths.len()];
        for (id, bond) in bonds.iter().enumerate() {
            let [mut a, mut b] = bond.pieces.map(|piece| self.piece_parents[piece]);
            while a != b {
                if depths[a] >= depths[b] {
                    a = self.cluster_parents[a].unwrap();
                } else {
                    b = self.cluster_parents[b].unwrap();
                }
            }
            owners[a].push(id);
        }
        owners
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FractureAsset(AssetData);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssetData {
    schema: String,
    pieces: Vec<Mesh>,
    hierarchy: Hierarchy,
    bonds: Vec<Bond>,
    debris: DebrisPolicy,
}

impl FractureAsset {
    /// Cooks a flat geometry collection and assigns threshold = interface area × strength.
    pub fn cook(
        source: &Mesh,
        pattern: Pattern<'_>,
        interior: Interior,
        strength: f64,
    ) -> Result<Self, Error> {
        positive(strength, SETTINGS, "bond strength per unit area")?;
        let cooked = cook(source, pattern, interior)?;
        let bonds = make_bonds(&cooked, strength)?;
        let solids = cooked.solids;
        let hierarchy = Hierarchy {
            cluster_parents: vec![None],
            piece_parents: vec![0; solids.len()],
        };
        Ok(Self(AssetData {
            schema: ASSET_SCHEMA.to_owned(),
            pieces: solids.into_iter().map(|solid| solid.mesh).collect(),
            hierarchy,
            bonds,
            debris: DebrisPolicy::default(),
        }))
    }

    pub fn pieces(&self) -> &[Mesh] {
        &self.0.pieces
    }

    pub fn piece_volume(&self, piece: usize) -> Option<f64> {
        self.pieces().get(piece).map(Mesh::signed_volume)
    }

    pub fn bonds(&self) -> &[Bond] {
        &self.0.bonds
    }

    pub fn hierarchy(&self) -> &Hierarchy {
        &self.0.hierarchy
    }

    pub fn debris_policy(&self) -> DebrisPolicy {
        self.0.debris
    }

    pub fn set_hierarchy(&mut self, hierarchy: Hierarchy) -> Result<(), Error> {
        hierarchy.depths(self.pieces().len(), SETTINGS)?;
        self.0.hierarchy = hierarchy;
        Ok(())
    }

    pub fn set_bond_threshold(&mut self, bond: usize, threshold: f64) -> Result<(), Error> {
        positive(threshold, SETTINGS, "bond threshold")?;
        let bond = self
            .0
            .bonds
            .get_mut(bond)
            .ok_or_else(|| Error::new(SETTINGS, "unknown bond"))?;
        bond.threshold = threshold;
        Ok(())
    }

    pub fn set_debris_policy(&mut self, policy: DebrisPolicy) -> Result<(), Error> {
        policy.validate(SETTINGS)?;
        self.0.debris = policy;
        Ok(())
    }

    /// Encodes the versioned UTF-8 JSON asset in stable field and element order.
    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        let bytes = serde_json::to_vec(&self.0).map_err(|e| Error::new(ASSET, e.to_string()))?;
        check_size(&bytes)?;
        Ok(bytes)
    }

    /// Parses and validates geometry, hierarchy, edge references and policy.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        check_size(bytes)?;
        let data: AssetData =
            serde_json::from_slice(bytes).map_err(|e| Error::new(ASSET, e.to_string()))?;
        if data.schema != ASSET_SCHEMA {
            return Err(Error::new(
                ASSET,
                format!("unsupported schema {}", data.schema),
            ));
        }
        if data.pieces.is_empty() {
            return Err(Error::new(ASSET, "asset has no pieces"));
        }
        if data.pieces.len() > MAX_PIECES || data.bonds.len() > MAX_BONDS {
            return Err(Error::new(LIMIT, "asset exceeds the piece or bond limit"));
        }
        if data
            .pieces
            .iter()
            .map(|mesh| mesh.triangles.len())
            .sum::<usize>()
            > MAX_TRIANGLES
        {
            return Err(Error::new(LIMIT, "asset exceeds the triangle limit"));
        }
        for (id, mesh) in data.pieces.iter().enumerate() {
            let extent = mesh
                .extent()
                .map_err(|e| Error::new(ASSET, format!("piece {id}: {}", e.message)))?;
            let solids = Solid::source(mesh).components(extent * 1e-10, ASSET)?;
            if solids.len() != 1 {
                return Err(Error::new(
                    ASSET,
                    format!("piece {id} must contain one connected shell"),
                ));
            }
        }
        data.hierarchy.depths(data.pieces.len(), ASSET)?;
        let mut previous = None;
        for (id, bond) in data.bonds.iter().enumerate() {
            let [a, b] = bond.pieces;
            if a >= b || b >= data.pieces.len() || previous.is_some_and(|p| p >= bond.pieces) {
                return Err(Error::new(
                    ASSET,
                    format!("invalid or unsorted endpoints on bond {id}"),
                ));
            }
            positive(bond.area, ASSET, "bond area")?;
            positive(bond.threshold, ASSET, "bond threshold")?;
            previous = Some(bond.pieces);
        }
        data.debris.validate(ASSET)?;
        Ok(Self(data))
    }
}

fn check_size(bytes: &[u8]) -> Result<(), Error> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::new(LIMIT, "fracture asset exceeds 64 MiB"));
    }
    Ok(())
}

fn positive(value: f64, code: &'static str, name: &str) -> Result<(), Error> {
    if !value.is_finite() || value <= 0.0 {
        return Err(Error::new(
            code,
            format!("{name} must be positive and finite"),
        ));
    }
    Ok(())
}

fn make_bonds(cooked: &crate::Cooked, strength: f64) -> Result<Vec<Bond>, Error> {
    let mut seams = BTreeMap::<usize, [Vec<_>; 2]>::new();
    for (piece, solid) in cooked.solids.iter().enumerate() {
        for (triangle, seam) in solid.mesh.triangles.iter().zip(&solid.seams) {
            if let Some(seam) = seam {
                let positions = triangle.indices.map(|id| solid.mesh.point(id));
                seams.entry(seam.cut).or_default()[usize::from(seam.negative)]
                    .push((piece, positions));
            }
        }
    }

    let mut areas = BTreeMap::<[usize; 2], f64>::new();
    let mut budget = MAX_OPERATIONS;
    for (cut_id, [positive, negative]) in seams {
        let Some(&(_, [origin, ..])) = negative.first() else {
            continue;
        };
        let frame = cooked.frames[&cut_id];
        let project = |(piece, points): (_, [_; 3])| {
            let points = points.map(|point| frame.project_relative(point, origin));
            (piece, points, bounds(points))
        };
        let negative: Vec<_> = negative.into_iter().map(project).collect();
        cut::charge(&mut budget, positive.len().saturating_mul(negative.len()))?;
        for (a, triangle, [min_a, max_a]) in positive.into_iter().map(project) {
            for &(b, clip, [min_b, max_b]) in &negative {
                if a == b || min_b.cmpge(max_a).any() || min_a.cmpge(max_b).any() {
                    continue;
                }
                let area = overlap(triangle, clip);
                if area > 0.0 {
                    *areas.entry([a.min(b), a.max(b)]).or_default() += area;
                    if areas.len() > MAX_BONDS {
                        return Err(Error::new(LIMIT, "too many bonds"));
                    }
                }
            }
        }
    }
    areas
        .into_iter()
        .filter(|&(_, area)| area > cooked.eps * cooked.eps * 1e10)
        .map(|(pieces, area)| {
            let threshold = area * strength;
            positive(threshold, SETTINGS, "area-scaled bond threshold")?;
            Ok(Bond {
                pieces,
                area,
                threshold,
            })
        })
        .collect()
}

fn bounds([a, b, c]: [DVec2; 3]) -> [DVec2; 2] {
    [a.min(b).min(c), a.max(b).max(c)]
}

fn overlap(triangle: [DVec2; 3], clip: [DVec2; 3]) -> f64 {
    // Each clip pass can at most double the vertex count.
    let mut a = [DVec2::ZERO; 24];
    let mut b = a;
    a[..3].copy_from_slice(&triangle);
    let mut count = 3;
    let orientation = (clip[1] - clip[0]).perp_dot(clip[2] - clip[0]);
    if orientation == 0.0 {
        return 0.0;
    }
    let winding = orientation.signum();
    for i in 0..3 {
        let origin = clip[i];
        let edge = clip[(i + 1) % 3] - origin;
        let distance = |p| winding * edge.perp_dot(p - origin);
        let mut next = 0;
        for j in 0..count {
            let p = a[j];
            let q = a[(j + 1) % count];
            let d = distance(p);
            let e = distance(q);
            if d >= 0.0 {
                b[next] = p;
                next += 1;
            }
            if (d > 0.0 && e < 0.0) || (d < 0.0 && e > 0.0) {
                b[next] = p.lerp(q, d / (d - e));
                next += 1;
            }
        }
        if next < 3 {
            return 0.0;
        }
        std::mem::swap(&mut a, &mut b);
        count = next;
    }
    a[1..count]
        .windows(2)
        .map(|pair| (pair[0] - a[0]).perp_dot(pair[1] - a[0]))
        .sum::<f64>()
        .abs()
        * 0.5
}
