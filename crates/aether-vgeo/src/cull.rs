use crate::geometry::RootNode;
use crate::{Bounds, ClusterId, Error, Group, Hierarchy, NormalCone, PageId};
use aether_diag::codes::VG_VIEW;
use glam::{DMat4, DVec3, DVec4, Mat4, Vec3};
use std::collections::BTreeSet;

/// Eye in mesh coordinates. The orthographic vector points from the scene toward the viewer.
#[derive(Clone, Copy, Debug)]
pub enum Eye {
    Perspective(Vec3),
    Orthographic(Vec3),
}

#[derive(Clone, Debug)]
pub struct View {
    rows: [DVec4; 4],
    planes: [DVec4; 6],
    viewport: [u32; 2],
    eye: Eye,
    max_error_px: f64,
}

impl View {
    /// The matrix maps mesh coordinates directly to clip space, with forward [0, w] depth.
    pub fn new(
        clip_from_mesh: Mat4,
        viewport: [u32; 2],
        eye: Eye,
        max_error_px: f64,
    ) -> Result<Self, Error> {
        let matrix = DMat4::from_cols_array(&clip_from_mesh.to_cols_array().map(f64::from));
        let valid_eye = match eye {
            Eye::Perspective(point) => point.is_finite(),
            Eye::Orthographic(direction) => direction.is_finite() && direction != Vec3::ZERO,
        };
        if !matrix.is_finite()
            || matrix.determinant() == 0.0
            || viewport.contains(&0)
            || !valid_eye
            || !max_error_px.is_finite()
            || max_error_px < 0.0
        {
            return Err(Error::new(
                VG_VIEW,
                "invalid clip matrix, viewport, eye or pixel tolerance",
            ));
        }
        let rows = matrix.transpose().to_cols_array_2d().map(DVec4::from_array);
        let [x, y, z, w] = rows;
        let planes = [w + x, w - x, w + y, w - y, z, w - z];
        Ok(Self {
            rows,
            planes,
            viewport,
            eye,
            max_error_px,
        })
    }

    /// Upper bound on the screen displacement of two corresponding surface points.
    pub fn projected_error(&self, group: &Group) -> f64 {
        if group.error == 0.0 {
            return 0.0;
        }
        let (center, extent) = group.bounds.center_extent();
        let [x, y, z, w] = self.rows;
        let (min_w, _) = interval(w, center, extent);
        if min_w <= 0.0
            || interval(z, center, extent).0 <= 0.0
            || interval(w - z, center, extent).0 <= 0.0
        {
            return f64::INFINITY;
        }
        let projected = |row: DVec4, size: u32| {
            let (min, max) = interval(row, center, extent);
            let max_ndc = min.abs().max(max.abs()) / min_w;
            group.error * (row.truncate().length() + max_ndc * w.truncate().length()) / min_w
                * f64::from(size)
                * 0.5
        };
        projected(x, self.viewport[0]).hypot(projected(y, self.viewport[1]))
    }

    fn occlusion_query(&self, bounds: Bounds) -> Option<OcclusionQuery> {
        let mut query = OcclusionQuery {
            min_uv: [1.0; 2],
            max_uv: [0.0; 2],
            nearest_depth: 1.0,
        };
        for x in [bounds.min.x, bounds.max.x] {
            for y in [bounds.min.y, bounds.max.y] {
                for z in [bounds.min.z, bounds.max.z] {
                    let p = DVec3::new(x.into(), y.into(), z.into());
                    let [x, y, z, w] = self.rows.map(|row| interval(row, p, DVec3::ZERO));
                    if w.0 <= 0.0 || z.0 <= 0.0 {
                        return None;
                    }
                    for (i, (lo, hi)) in [x, (-y.1, -y.0)].into_iter().enumerate() {
                        let pad = 0.5 / f64::from(self.viewport[i]);
                        let min = 0.5 * (1.0 + (lo / w.0).min(lo / w.1));
                        let max = 0.5 * (1.0 + (hi / w.0).max(hi / w.1));
                        query.min_uv[i] = query.min_uv[i].min((min - pad).max(0.0));
                        query.max_uv[i] = query.max_uv[i].max((max + pad).min(1.0));
                    }
                    query.nearest_depth = query.nearest_depth.min(z.0 / w.1);
                }
            }
        }
        query.nearest_depth = (query.nearest_depth - 1e-7).max(0.0);
        (query.min_uv[0] < query.max_uv[0] && query.min_uv[1] < query.max_uv[1]).then_some(query)
    }

    fn visible(&self, bounds: Bounds, culling: Culling<'_>, stats: &mut CullStats) -> bool {
        let (center, extent) = bounds.center_extent();
        stats.bounds_tested += 1;
        if self
            .planes
            .iter()
            .any(|&plane| interval(plane, center, extent).1 < 0.0)
        {
            stats.frustum_rejected += 1;
            return false;
        }
        if culling.hzb.is_some_and(|hzb| {
            self.occlusion_query(bounds)
                .is_some_and(|q| hzb.occluded(q))
        }) {
            stats.hzb_rejected += 1;
            return false;
        }
        true
    }

    fn backfacing(&self, cone: NormalCone, bounds: Bounds) -> bool {
        let (center, extent) = bounds.center_extent();
        let (toward_eye, radius) = match self.eye {
            Eye::Perspective(eye) => (eye.as_dvec3() - center, extent.length()),
            Eye::Orthographic(direction) => (direction.as_dvec3().normalize(), 0.0),
        };
        let cosine = f64::from(cone.min_cos);
        let dot = cone.axis.as_dvec3().normalize().dot(toward_eye);
        let distance = toward_eye.length();
        dot < 0.0
            && cosine * dot + (1.0 - cosine * cosine).sqrt() * distance + radius < -1e-12 * distance
    }
}

// Conservative interval for a clip row over an AABB, including cancellation in the dot product.
fn interval(row: DVec4, center: DVec3, extent: DVec3) -> (f64, f64) {
    let middle = row.dot(center.extend(1.0));
    let width = row.truncate().abs().dot(extent);
    let slack = 8.0 * f64::EPSILON * (row.abs().dot(center.abs().extend(1.0)) + width);
    (middle - width - slack, middle + width + slack)
}

/// Conservative projected rectangle in top-left-origin normalized viewport coordinates.
#[derive(Clone, Copy, Debug)]
pub struct OcclusionQuery {
    pub min_uv: [f64; 2],
    pub max_uv: [f64; 2],
    pub nearest_depth: f64,
}

/// Returns true only when the full rectangle is covered by closer depth.
/// Unavailable, stale, or uncertain occlusion data must return false.
pub trait Occlusion {
    fn occluded(&self, query: OcclusionQuery) -> bool;
}

#[derive(Clone, Copy, Default)]
pub struct Culling<'a> {
    /// Enables normal-cone rejection for opaque, single-sided materials selected by this policy.
    pub backfaces: Option<&'a dyn Fn(u32) -> bool>,
    pub hzb: Option<&'a dyn Occlusion>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CullStats {
    pub bounds_tested: usize,
    pub frustum_rejected: usize,
    pub hzb_rejected: usize,
    pub cone_rejected: usize,
}

/// A renderable cut of the current resident geometry and missing pages to request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub clusters: Vec<ClusterId>,
    pub requests: Vec<PageId>,
    /// False until the complete coarse fallback is resident.
    pub ready: bool,
    pub stats: CullStats,
}

impl Hierarchy {
    pub fn select(&self, view: &View, culling: Culling<'_>) -> Selection {
        self.select_with(view, culling, |_, _| true)
    }

    pub(crate) fn select_with(
        &self,
        view: &View,
        culling: Culling<'_>,
        mut available: impl FnMut(&Group, &mut BTreeSet<PageId>) -> bool,
    ) -> Selection {
        let mut result = Selection {
            clusters: Vec::new(),
            requests: Vec::new(),
            ready: true,
            stats: CullStats::default(),
        };
        let mut requests = BTreeSet::new();
        let mut pending = vec![self.root_nodes.len() - 1];
        let mut groups = Vec::new();
        while let Some(node) = pending.pop() {
            match self.root_nodes[node] {
                RootNode::Branch { bounds, children } => {
                    if view.visible(bounds, culling, &mut result.stats) {
                        pending.extend(children.into_iter().rev());
                    }
                }
                RootNode::Group(root) => {
                    groups.push(root);
                    while let Some(id) = groups.pop() {
                        let group = &self.groups[id.0 as usize];
                        if !view.visible(group.bounds, culling, &mut result.stats) {
                            continue;
                        }
                        if !group.children.is_empty()
                            && view.projected_error(group) > view.max_error_px
                        {
                            let mut can_refine = true;
                            for child in &group.children {
                                can_refine &=
                                    available(&self.groups[child.0 as usize], &mut requests);
                            }
                            if can_refine {
                                groups.extend(group.children.iter().rev().copied());
                                continue;
                            }
                        }
                        for id in group.cluster_ids() {
                            let cluster = &self.clusters[id.0 as usize];
                            if cluster.bounds != group.bounds
                                && !view.visible(cluster.bounds, culling, &mut result.stats)
                            {
                                continue;
                            }
                            if culling
                                .backfaces
                                .is_some_and(|enabled| enabled(cluster.material))
                                && cluster
                                    .cone
                                    .is_some_and(|cone| view.backfacing(cone, cluster.bounds))
                            {
                                result.stats.cone_rejected += 1;
                                continue;
                            }
                            result.clusters.push(id);
                        }
                    }
                }
            }
        }
        result.requests.extend(requests);
        result
    }
}
