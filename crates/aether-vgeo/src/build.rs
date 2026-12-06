use crate::geometry::{normal, normal_cone};
use crate::simplify::simplify;
use crate::{
    Bounds, Cluster, ClusterId, Error, Group, GroupId, Hierarchy, MAX_CLUSTER_TRIANGLES,
    MAX_CLUSTER_VERTICES, VG_BUILD, VG_MESH,
};
use glam::{DVec3, Vec3};
use std::collections::{BTreeMap, BTreeSet};

/// Static indexed geometry. A material ID per triangle is optional. Source vertex
/// IDs are kept so renderer-owned vertex attributes can be fetched separately.
#[derive(Clone, Copy, Debug)]
pub struct Mesh<'a> {
    pub positions: &'a [Vec3],
    pub indices: &'a [u32],
    pub materials: Option<&'a [u32]>,
}

#[derive(Clone, Copy, Debug)]
pub struct BuildSettings {
    pub max_vertices: usize,
    pub max_triangles: usize,
    /// Maximum child groups in one simplification operation.
    pub group_size: usize,
    /// Maximum number of simplification passes over the active frontier.
    pub max_levels: usize,
    /// Maximum accumulated geometric displacement in mesh units.
    pub max_error: f64,
}

impl Default for BuildSettings {
    fn default() -> Self {
        Self {
            max_vertices: MAX_CLUSTER_VERTICES,
            max_triangles: MAX_CLUSTER_TRIANGLES,
            group_size: 4,
            max_levels: 16,
            max_error: f64::INFINITY,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClusterMesh {
    pub vertex_ids: Vec<u32>,
    pub triangles: Vec<[u8; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClusterDag {
    pub(crate) hierarchy: Hierarchy,
    pub(crate) positions: Vec<Vec3>,
    pub(crate) meshes: Vec<ClusterMesh>,
}

#[derive(Clone, Copy)]
pub(crate) struct Triangle {
    pub vertices: [u32; 3],
    pub material: u32,
}

impl Triangle {
    pub fn edges(self) -> [(u32, u32); 3] {
        let [a, b, c] = self.vertices;
        [
            (a.min(b), a.max(b)),
            (b.min(c), b.max(c)),
            (c.min(a), c.max(a)),
        ]
    }
}

impl Mesh<'_> {
    fn triangles(self) -> Result<Vec<Triangle>, Error> {
        let (triplets, remainder) = self.indices.as_chunks::<3>();
        if triplets.is_empty() || !remainder.is_empty() {
            return Err(Error::new(
                VG_MESH,
                "expected a nonempty triangle index list",
            ));
        }
        if self.positions.len() > u32::MAX as usize || self.indices.len() / 3 > u32::MAX as usize {
            return Err(Error::new(VG_BUILD, "mesh exceeds 32-bit ID limits"));
        }
        if let Some(index) = self.positions.iter().position(|p| !p.is_finite()) {
            return Err(Error::new(VG_MESH, format!("non-finite vertex {index}")));
        }
        if self
            .materials
            .is_some_and(|ids| ids.len() != self.indices.len() / 3)
        {
            return Err(Error::new(VG_MESH, "expected one material ID per triangle"));
        }
        let mut seen = BTreeSet::new();
        triplets
            .iter()
            .enumerate()
            .map(|(i, &vertices)| {
                if vertices.iter().any(|&v| v as usize >= self.positions.len()) {
                    return Err(Error::new(
                        VG_MESH,
                        format!("index out of range in triangle {i}"),
                    ));
                }
                let [a, b, c] = vertices.map(|v| self.positions[v as usize]);
                let mut key = vertices;
                key.sort_unstable();
                if normal(a, b, c).length_squared() == 0.0 || !seen.insert(key) {
                    return Err(Error::new(
                        VG_MESH,
                        format!("degenerate or duplicate triangle {i}"),
                    ));
                }
                Ok(Triangle {
                    vertices,
                    material: self.materials.map_or(0, |ids| ids[i]),
                })
            })
            .collect()
    }
}

fn morton(point: DVec3, min: DVec3, span: DVec3) -> u32 {
    let quantized = ((point - min) / span * 1023.0).to_array().map(|v| v as u32);
    let mut key = 0;
    for bit in 0..10 {
        for (axis, value) in quantized.into_iter().enumerate() {
            key |= ((value >> bit) & 1) << (bit * 3 + axis);
        }
    }
    key
}

// Only edges with exactly two incident triangles are allowed to join neighbors.
fn edge_links(faces: impl Iterator<Item = (usize, Triangle)>) -> impl Iterator<Item = [usize; 2]> {
    let mut edges = BTreeMap::new();
    for (id, triangle) in faces {
        for edge in triangle.edges() {
            edges
                .entry(edge)
                .and_modify(|pair: &mut [usize; 3]| {
                    pair[1] = id;
                    pair[2] += 1;
                })
                .or_insert([id, 0, 1]);
        }
    }
    edges
        .into_values()
        .filter(|[a, b, count]| *count == 2 && a != b)
        .map(|[a, b, _]| [a, b])
}

fn partition(
    faces: &[Triangle],
    positions: &[Vec3],
    settings: BuildSettings,
) -> Vec<Vec<Triangle>> {
    let center = |face: Triangle| -> DVec3 {
        let [a, b, c] = face.vertices.map(|v| positions[v as usize].as_dvec3());
        (a + b + c) / 3.0
    };
    let centers: Vec<_> = faces.iter().copied().map(center).collect();
    let (min, max) = centers
        .iter()
        .fold((centers[0], centers[0]), |(min, max), &p| {
            (min.min(p), max.max(p))
        });
    let span = (max - min).max(DVec3::splat(f64::MIN_POSITIVE));
    let mut order: Vec<_> = (0..faces.len()).collect();
    order.sort_unstable_by_key(|&i| (faces[i].material, morton(centers[i], min, span), i));
    let mut rank = vec![0; faces.len()];
    for (i, &face) in order.iter().enumerate() {
        rank[face] = i;
    }
    let mut neighbors = vec![Vec::new(); faces.len()];
    for [a, b] in edge_links(faces.iter().copied().enumerate()) {
        if faces[a].material == faces[b].material {
            neighbors[a].push(b);
            neighbors[b].push(a);
        }
    }

    let mut pending: BTreeSet<_> = (0..faces.len()).collect();
    let mut clusters = Vec::new();
    while let Some(&seed_rank) = pending.first() {
        let seed = order[seed_rank];
        let mut local = BTreeSet::new();
        let mut frontier = BTreeSet::new();
        let mut cluster = Vec::new();
        let mut next = seed;
        loop {
            pending.remove(&rank[next]);
            frontier.remove(&next);
            cluster.push(faces[next]);
            local.extend(faces[next].vertices);
            if cluster.len() == settings.max_triangles {
                break;
            }
            frontier.extend(
                neighbors[next]
                    .iter()
                    .copied()
                    .filter(|&n| pending.contains(&rank[n])),
            );
            let new_vertices = |face: usize| {
                faces[face]
                    .vertices
                    .iter()
                    .filter(|v| !local.contains(v))
                    .count()
            };
            let best = frontier
                .iter()
                .copied()
                .filter(|&face| local.len() + new_vertices(face) <= settings.max_vertices)
                .min_by_key(|&face| {
                    (
                        new_vertices(face),
                        rank[face].abs_diff(seed_rank),
                        rank[face],
                    )
                });
            // Spatial packing keeps disconnected triangles from consuming one meshlet apiece.
            let fallback = || {
                pending.first().map(|&i| order[i]).filter(|&i| {
                    faces[seed].material == faces[i].material
                        && local.len() + new_vertices(i) <= settings.max_vertices
                })
            };
            let Some(best) = best.or_else(fallback) else {
                break;
            };
            next = best;
        }
        clusters.push(cluster);
    }
    clusters
}

struct Active {
    id: GroupId,
    faces: Vec<Triangle>,
}

fn group_frontier(neighbors: &[BTreeMap<usize, usize>], limit: usize) -> Vec<Vec<usize>> {
    let mut pending: BTreeSet<_> = (0..neighbors.len()).collect();
    let mut groups = Vec::new();
    while let Some(seed) = pending.pop_first() {
        let mut group = vec![seed];
        let mut scores = BTreeMap::<usize, usize>::new();
        while group.len() < limit {
            for (&neighbor, &weight) in &neighbors[*group.last().expect("seed")] {
                if pending.contains(&neighbor) {
                    *scores.entry(neighbor).or_default() += weight;
                }
            }
            let Some((&best, _)) = scores
                .iter()
                .max_by_key(|&(&id, &score)| (score, std::cmp::Reverse(id)))
            else {
                break;
            };
            pending.remove(&best);
            scores.remove(&best);
            group.push(best);
        }
        groups.push(group);
    }
    groups
}

impl ClusterDag {
    pub fn build(mesh: Mesh<'_>, settings: BuildSettings) -> Result<Self, Error> {
        if !(3..=MAX_CLUSTER_VERTICES).contains(&settings.max_vertices)
            || !(1..=MAX_CLUSTER_TRIANGLES).contains(&settings.max_triangles)
            || !(2..=8).contains(&settings.group_size)
            || settings.max_levels > 32
            || settings.max_error.is_nan()
            || settings.max_error < 0.0
        {
            return Err(Error::new(
                VG_BUILD,
                "invalid cluster, group, level or error limit",
            ));
        }
        let faces = mesh.triangles()?;
        let mut dag = Self {
            hierarchy: Hierarchy {
                clusters: Vec::new(),
                groups: Vec::new(),
                roots: Vec::new(),
                root_nodes: Vec::new(),
            },
            positions: mesh.positions.to_vec(),
            meshes: Vec::new(),
        };
        // Authored attribute and material splits can duplicate position IDs. Neither side
        // of a positional seam may move, including point contacts and signed-zero aliases.
        let mut locked_seams = BTreeSet::new();
        let mut by_position = BTreeMap::new();
        for id in mesh.indices.iter().copied().collect::<BTreeSet<_>>() {
            let key =
                mesh.positions[id as usize]
                    .to_array()
                    .map(|x| if x == 0.0 { 0 } else { x.to_bits() });
            if let Some(previous) = by_position.insert(key, id) {
                locked_seams.extend([previous, id]);
            }
        }

        let mut active = Vec::new();
        for cluster in partition(&faces, mesh.positions, settings) {
            let bounds = dag.bounds(&cluster);
            let id = dag.add_group(&[&cluster], Vec::new(), bounds, 0.0)?;
            active.push(Active { id, faces: cluster });
        }
        for _ in 0..settings.max_levels {
            let mut neighbors = vec![BTreeMap::new(); active.len()];
            let all_faces = active
                .iter()
                .enumerate()
                .flat_map(|(i, group)| group.faces.iter().copied().map(move |f| (i, f)));
            for [a, b] in edge_links(all_faces) {
                *neighbors[a].entry(b).or_default() += 1;
                *neighbors[b].entry(a).or_default() += 1;
            }
            let mut owners = BTreeMap::<u32, usize>::new();
            let active_vertices: Vec<BTreeSet<_>> = active
                .iter()
                .map(|a| {
                    let ids: BTreeSet<_> = a.faces.iter().flat_map(|face| face.vertices).collect();
                    for &id in &ids {
                        *owners.entry(id).or_default() += 1;
                    }
                    ids
                })
                .collect();

            let mut next = Vec::new();
            let mut changed = false;
            let mut active_slots: Vec<_> = active.into_iter().map(Some).collect();
            for group in group_frontier(&neighbors, settings.group_size) {
                let mut local_owners = BTreeMap::<u32, usize>::new();
                for &i in &group {
                    for &id in &active_vertices[i] {
                        *local_owners.entry(id).or_default() += 1;
                    }
                }
                let locked = local_owners
                    .into_iter()
                    .filter(|(id, count)| owners[id] != *count || locked_seams.contains(id))
                    .map(|(id, _)| id)
                    .collect();
                let children: Vec<_> = group
                    .into_iter()
                    .map(|i| active_slots[i].take().expect("disjoint groups"))
                    .collect();
                let mut max_child_error: f64 = 0.0;
                let mut child_clusters = 0;
                let bounds = children
                    .iter()
                    .map(|child| {
                        let meta = &dag.hierarchy.groups[child.id.0 as usize];
                        max_child_error = max_child_error.max(meta.error);
                        child_clusters += meta.clusters.len();
                        meta.bounds
                    })
                    .reduce(Bounds::union)
                    .expect("nonempty group");
                let patch: Vec<_> = children
                    .iter()
                    .flat_map(|child| child.faces.iter().copied())
                    .collect();
                let before = patch.len();
                let (coarse, error) = simplify(
                    patch,
                    mesh.positions,
                    &locked,
                    settings.max_error - max_child_error,
                );
                let accumulated = (max_child_error + error).next_up();
                if coarse.len() < before && accumulated <= settings.max_error {
                    let clusters = partition(&coarse, mesh.positions, settings);
                    if clusters.len() <= child_clusters.min(settings.group_size) {
                        let partitions: Vec<_> = clusters.iter().map(Vec::as_slice).collect();
                        let id = dag.add_group(
                            &partitions,
                            children.iter().map(|child| child.id).collect(),
                            bounds,
                            accumulated,
                        )?;
                        next.push(Active { id, faces: coarse });
                        changed = true;
                        continue;
                    }
                }
                next.extend(children);
            }
            active = next;
            if !changed {
                break;
            }
        }
        dag.hierarchy.roots = active.into_iter().map(|group| group.id).collect();
        dag.hierarchy.index_roots();
        Ok(dag)
    }

    pub fn hierarchy(&self) -> &Hierarchy {
        &self.hierarchy
    }

    pub fn positions(&self) -> &[Vec3] {
        &self.positions
    }

    pub fn cluster_mesh(&self, id: ClusterId) -> Option<&ClusterMesh> {
        self.meshes.get(id.0 as usize)
    }

    fn bounds(&self, faces: &[Triangle]) -> Bounds {
        Bounds::from_points(
            faces
                .iter()
                .flat_map(|f| f.vertices)
                .map(|v| self.positions[v as usize]),
        )
    }

    fn add_group(
        &mut self,
        partitions: &[&[Triangle]],
        children: Vec<GroupId>,
        bounds: Bounds,
        error: f64,
    ) -> Result<GroupId, Error> {
        let limit = || Error::new(VG_BUILD, "hierarchy exceeds 32-bit ID limits");
        let id = GroupId(u32::try_from(self.hierarchy.groups.len() + 1).map_err(|_| limit())? - 1);
        let start = u32::try_from(self.meshes.len()).map_err(|_| limit())?;
        let end = start
            .checked_add(partitions.len() as u32)
            .ok_or_else(limit)?;
        for &cluster in partitions {
            let mut local = BTreeMap::new();
            let mut vertex_ids = Vec::new();
            let mut triangles = Vec::with_capacity(cluster.len());
            let mut normals = Vec::with_capacity(cluster.len());
            for face in cluster {
                let [a, b, c] = face.vertices.map(|v| self.positions[v as usize]);
                normals.push(normal(a, b, c).normalize());
                triangles.push(face.vertices.map(|id| {
                    *local.entry(id).or_insert_with(|| {
                        let index = vertex_ids.len() as u8;
                        vertex_ids.push(id);
                        index
                    })
                }));
            }
            self.hierarchy.clusters.push(Cluster {
                bounds: self.bounds(cluster),
                cone: normal_cone(&normals),
                material: cluster[0].material,
                vertex_count: vertex_ids.len() as u8,
                triangle_count: triangles.len() as u8,
            });
            self.meshes.push(ClusterMesh {
                vertex_ids,
                triangles,
            });
        }
        self.hierarchy.groups.push(Group {
            clusters: start..end,
            children,
            bounds,
            error,
        });
        Ok(id)
    }
}
