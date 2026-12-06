use glam::{DVec3, Vec3};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClusterId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GroupId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    pub(crate) fn valid(self) -> bool {
        self.min.is_finite() && self.max.is_finite() && self.min.cmple(self.max).all()
    }

    pub(crate) fn contains(self, other: Self) -> bool {
        self.min.cmple(other.min).all() && self.max.cmpge(other.max).all()
    }

    pub(crate) fn from_points(mut points: impl Iterator<Item = Vec3>) -> Self {
        let first = points.next().expect("nonempty geometry");
        points.fold(
            Self {
                min: first,
                max: first,
            },
            |bounds, point| Self {
                min: bounds.min.min(point),
                max: bounds.max.max(point),
            },
        )
    }

    pub(crate) fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    pub(crate) fn center_extent(self) -> (DVec3, DVec3) {
        let min = self.min.as_dvec3();
        let max = self.max.as_dvec3();
        ((max + min) * 0.5, (max - min) * 0.5)
    }
}

/// All face normals lie within this cone. Absent for wide or opposing normals.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NormalCone {
    pub axis: Vec3,
    pub min_cos: f32,
}

pub(crate) fn normal(a: Vec3, b: Vec3, c: Vec3) -> DVec3 {
    (b.as_dvec3() - a.as_dvec3()).cross(c.as_dvec3() - a.as_dvec3())
}

pub(crate) fn normal_cone(normals: &[DVec3]) -> Option<NormalCone> {
    let sum: DVec3 = normals.iter().copied().sum();
    if sum.length_squared() < 1e-20 {
        return None;
    }
    let axis = sum.normalize().as_vec3();
    let axis64 = axis.as_dvec3().normalize();
    let min_cos = normals.iter().map(|n| n.dot(axis64)).fold(1.0, f64::min);
    // Leave room for storing the cutoff in f32 and evaluating the axis on the GPU.
    let min_cos = (min_cos - 1e-6) as f32;
    (min_cos > 0.0).then_some(NormalCone { axis, min_cos })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cluster {
    pub bounds: Bounds,
    pub cone: Option<NormalCone>,
    pub material: u32,
    pub vertex_count: u8,
    pub triangle_count: u8,
}

/// A complete representation of a region. Its clusters and its direct refinements
/// form a many-to-many DAG edge across an atomic replacement.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub clusters: Range<u32>,
    pub children: Vec<GroupId>,
    /// Encloses this representation and every finer representation beneath it.
    pub bounds: Bounds,
    /// Conservative two-sided displacement bound to the original surface, in mesh units.
    pub error: f64,
}

impl Group {
    pub fn cluster_ids(&self) -> impl Iterator<Item = ClusterId> {
        self.clusters.clone().map(ClusterId)
    }
}

/// Always-resident metadata. IDs are stable within the build and finer groups precede coarser ones.
#[derive(Clone, Debug, PartialEq)]
pub struct Hierarchy {
    pub(crate) clusters: Vec<Cluster>,
    pub(crate) groups: Vec<Group>,
    pub(crate) roots: Vec<GroupId>,
    pub(crate) root_nodes: Vec<RootNode>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RootNode {
    Group(GroupId),
    Branch {
        bounds: Bounds,
        children: [usize; 2],
    },
}

impl Hierarchy {
    pub(crate) fn index_roots(&mut self) {
        fn build(ids: &mut [GroupId], groups: &[Group], nodes: &mut Vec<RootNode>) -> usize {
            let get = |id: GroupId| groups[id.0 as usize].bounds;
            let index = match ids {
                [id] => RootNode::Group(*id),
                _ => {
                    let bounds = ids
                        .iter()
                        .copied()
                        .map(get)
                        .reduce(Bounds::union)
                        .expect("nonempty roots");
                    let extent = bounds.center_extent().1.to_array();
                    let axis = (0..3)
                        .max_by(|&a, &b| extent[a].total_cmp(&extent[b]))
                        .expect("three axes");
                    let middle = ids.len() / 2;
                    ids.select_nth_unstable_by(middle, |&a, &b| {
                        let center = |id| get(id).center_extent().0.to_array()[axis];
                        center(a).total_cmp(&center(b)).then_with(|| a.cmp(&b))
                    });
                    let (left, right) = ids.split_at_mut(middle);
                    let children = [build(left, groups, nodes), build(right, groups, nodes)];
                    RootNode::Branch { bounds, children }
                }
            };
            nodes.push(index);
            nodes.len() - 1
        }
        let mut ids = self.roots.clone();
        build(&mut ids, &self.groups, &mut self.root_nodes);
    }

    pub fn clusters(&self) -> &[Cluster] {
        &self.clusters
    }

    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub fn roots(&self) -> &[GroupId] {
        &self.roots
    }

    pub fn cluster(&self, id: ClusterId) -> Option<&Cluster> {
        self.clusters.get(id.0 as usize)
    }

    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.get(id.0 as usize)
    }
}
