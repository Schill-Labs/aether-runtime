//! `parry3d` rigid-body collision, VHACD convex decomposition, `TriMesh`/`ConvexPolyhedron`
//! shape queries, and deterministic simulation stepping alongside [`crate::physics_ext`].

use glam::Vec3;
use parry3d::math::{Pose, Vector};
use parry3d::query::{cast_shapes, contact, Ray, ShapeCastOptions};
use parry3d::shape::{
    Ball, ConvexPolyhedron, Cuboid, HalfSpace, HeightField, HeightFieldCellStatus, SharedShape,
    TriMesh,
};
use parry3d::utils::Array2;
use parry3d::transformation::vhacd::{VHACDParameters, VHACD};
use std::collections::HashMap;

const MAX_SAFE_RAY_COORD: f32 = 1.0e12;
const MIN_TRI_CROSS_LEN_SQ: f32 = 1.0e-12;

#[inline]
fn to_parry_vec(v: Vec3) -> Vector {
    Vector::new(v.x, v.y, v.z)
}

#[inline]
fn from_parry_vec(v: Vector) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// Contact hit `(optional_entity_id, body_label)` reported by [`ParryPhysicsWorld::resolve_character_sweep`].
pub type CharacterSweepHit = (Option<u64>, String);

/// Result `(resolved_pos, grounded, unique_contacts)` of [`ParryPhysicsWorld::resolve_character_sweep`].
pub type CharacterSweepResult = ([f32; 3], bool, Vec<CharacterSweepHit>);

/// Filter out non-finite, duplicate-vertex, or zero-area/collinear triangles.
pub fn filter_valid_triangles(triangles: &[[Vec3; 3]]) -> Vec<[Vec3; 3]> {
    let mut out = Vec::with_capacity(triangles.len());
    for &tri in triangles {
        if !tri[0].is_finite() || !tri[1].is_finite() || !tri[2].is_finite() {
            continue;
        }
        let e1 = tri[1] - tri[0];
        let e2 = tri[2] - tri[0];
        if e1.cross(e2).length_squared() <= MIN_TRI_CROSS_LEN_SQ {
            continue;
        }
        out.push(tri);
    }
    out
}

fn triangles_to_indexed(triangles: &[[Vec3; 3]]) -> (Vec<Vector>, Vec<[u32; 3]>) {
    let mut vert_map: HashMap<[i64; 3], u32> = HashMap::new();
    let mut vertices: Vec<Vector> = Vec::new();
    let mut indices: Vec<[u32; 3]> = Vec::with_capacity(triangles.len());

    let mut intern = |v: Vec3| -> u32 {
        let key = [
            (v.x * 10_000.0).round() as i64,
            (v.y * 10_000.0).round() as i64,
            (v.z * 10_000.0).round() as i64,
        ];
        *vert_map.entry(key).or_insert_with(|| {
            let id = vertices.len() as u32;
            vertices.push(to_parry_vec(v));
            id
        })
    };

    for &tri in triangles {
        let i0 = intern(tri[0]);
        let i1 = intern(tri[1]);
        let i2 = intern(tri[2]);
        if i0 == i1 || i1 == i2 || i0 == i2 {
            continue;
        }
        indices.push([i0, i1, i2]);
    }
    (vertices, indices)
}

/// Configuration parameters for `parry3d` VHACD convex decomposition.
#[derive(Clone, Copy, Debug)]
pub struct ParryVhacdParams {
    pub resolution: u32,
    pub concavity: f32,
    pub max_convex_hulls: u32,
    pub plane_downsampling: u32,
    pub convex_hull_downsampling: u32,
    pub exact_hulls: bool,
}

impl Default for ParryVhacdParams {
    fn default() -> Self {
        Self {
            resolution: 32,
            concavity: 0.01,
            max_convex_hulls: 16,
            plane_downsampling: 4,
            convex_hull_downsampling: 4,
            exact_hulls: true,
        }
    }
}

/// A decomposed convex hull wrapping [`parry3d::shape::ConvexPolyhedron`].
#[derive(Clone, Debug)]
pub struct ParryConvexHull {
    pub vertices: Vec<Vec3>,
    pub indices: Vec<[u32; 3]>,
    pub polyhedron: ConvexPolyhedron,
}

/// Decompose a triangle mesh into convex hulls using `parry3d`'s `VHACD`.
/// Safely filters degenerate/coplanar triangles and returns `Ok(Vec::new())` if no valid
/// volumetric geometry remains (e.g., degenerate single-line meshes).
pub fn decompose_convex_hulls_vhacd(
    triangles: &[[Vec3; 3]],
    params: &ParryVhacdParams,
) -> Result<Vec<ParryConvexHull>, String> {
    if !params.concavity.is_finite() || params.concavity < 0.0 || params.resolution == 0 {
        return Err("invalid VHACD parameters".to_string());
    }
    let clean = filter_valid_triangles(triangles);
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    let (vertices, indices) = triangles_to_indexed(&clean);
    if vertices.len() < 4 || indices.is_empty() {
        return Ok(Vec::new());
    }

    // Compute mesh AABB; if flat/coplanar with zero thickness on any axis, skip voxel VHACD
    // and try single convex hull (or return empty if <4 non-coplanar vertices).
    let mut bmin = vertices[0];
    let mut bmax = vertices[0];
    for &v in &vertices[1..] {
        bmin = bmin.min(v);
        bmax = bmax.max(v);
    }
    let ext = bmax - bmin;
    if ext.x.min(ext.y).min(ext.z) <= 1e-5 {
        if let Some(poly) = ConvexPolyhedron::from_convex_hull(&vertices) {
            let (pts, idx) = poly.to_trimesh();
            return Ok(vec![ParryConvexHull {
                vertices: pts.into_iter().map(from_parry_vec).collect(),
                indices: idx,
                polyhedron: poly,
            }]);
        }
        return Ok(Vec::new());
    }

    let vhacd_params = VHACDParameters {
        resolution: params.resolution.clamp(8, 256),
        concavity: params.concavity.max(1e-4),
        max_convex_hulls: params.max_convex_hulls.max(1),
        plane_downsampling: params.plane_downsampling.max(1),
        convex_hull_downsampling: params.convex_hull_downsampling.max(1),
        ..Default::default()
    };

    let decomp = VHACD::decompose(&vhacd_params, &vertices, &indices, params.exact_hulls);
    let raw_hulls = if params.exact_hulls {
        decomp.compute_exact_convex_hulls(&vertices, &indices)
    } else {
        decomp.compute_convex_hulls(4)
    };

    let mut out = Vec::with_capacity(raw_hulls.len());
    for (h_verts, h_idx) in raw_hulls {
        if h_verts.len() < 4 || h_idx.is_empty() {
            continue;
        }
        if let Some(poly) = ConvexPolyhedron::from_convex_mesh(h_verts.clone(), &h_idx)
            .or_else(|| ConvexPolyhedron::from_convex_hull(&h_verts))
        {
            let (pts, idx) = poly.to_trimesh();
            out.push(ParryConvexHull {
                vertices: pts.into_iter().map(from_parry_vec).collect(),
                indices: idx,
                polyhedron: poly,
            });
        }
    }
    Ok(out)
}

#[derive(Clone, Debug)]
pub enum ParryColliderKind {
    Sphere { radius: f32 },
    Box { half_extents: [f32; 3] },
    Plane { normal: [f32; 3], offset: f32 },
    TriMesh { triangle_count: usize },
    ConvexHull { vertex_count: usize },
    HeightField { nrows: usize, ncols: usize },
}

/// Ownership tag distinguishing scene-synchronized colliders from external static
/// geometry (e.g. terrain heightfields added by open-world streaming).
///
/// [`ParryPhysicsWorld::clear_scene_bodies`] removes only [`ParryBodyOwner::Scene`]
/// bodies so externally owned geometry survives scene rebuilds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParryBodyOwner {
    /// Owned by an external subsystem (e.g. terrain heightfields); preserved across scene rebuilds.
    #[default]
    External,
    /// Synchronized from `UnifiedScene` by `sim::rebuild_parry_from_scene`.
    Scene,
}

/// Collision/rigid body stored in [`ParryPhysicsWorld`].
///
/// Static geometry constructors that are not tied to a single `UnifiedScene` entity
/// (such as ground planes, greybox slabs, or terrain heightfields like `add_heightfield`)
/// should populate `entity_id: None`, a descriptive `label` (e.g. `"terrain"`),
/// `solid: true`, and `owner: ParryBodyOwner::External` (or use [`ParryPhysicsWorld::push_static_body`]).
#[derive(Clone, Debug)]
pub struct ParryBody {
    pub id: u32,
    /// Owning `UnifiedScene` `EntityId` when synchronized from a scene entity,
    /// or `None` for scene-wide static geometry (ground planes, greybox slabs, terrain heightfields).
    pub entity_id: Option<u64>,
    /// Human-readable diagnostic/contact identifier (e.g. entity name, `"ground_plane"`, `"greybox:<id>"`, or `"terrain"`).
    pub label: String,
    /// `true` when this body physically blocks dynamic bodies and character sweeps
    /// (the default for walls, terrain heightfields, closed doors, and rigid bodies);
    /// `false` for non-solid triggers or opened/disabled doors.
    pub solid: bool,
    /// Ownership tag so [`ParryPhysicsWorld::clear_scene_bodies`] keeps externally owned static bodies (e.g. terrain).
    pub owner: ParryBodyOwner,
    pub dynamic: bool,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub mass: f32,
    pub inv_mass: f32,
    pub restitution: f32,
    pub friction: f32,
    pub linear_damping: f32,
    pub kind: ParryColliderKind,
    pub shape: SharedShape,
}

impl ParryBody {
    fn pose(&self) -> Pose {
        Pose::translation(self.position[0], self.position[1], self.position[2])
    }
}

/// Snapshot of a body inside [`ParryPhysicsWorld`].
#[derive(Clone, Debug)]
pub struct ParryBodyState {
    pub id: u32,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub mass: f32,
}

/// Result of a raycast query against [`ParryPhysicsWorld`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParryRayHit {
    pub body_id: u32,
    pub distance: f32,
    pub point: [f32; 3],
    pub normal: [f32; 3],
}

/// Summary statistics from advancing [`ParryPhysicsWorld`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParryStepStats {
    pub steps: u32,
    pub body_count: usize,
    pub contacts: usize,
}

/// Deterministic `parry3d`-backed collision and rigid-body simulation world.
#[derive(Clone, Debug)]
pub struct ParryPhysicsWorld {
    pub gravity: [f32; 3],
    bodies: Vec<ParryBody>,
    next_id: u64,
    last_contacts: usize,
}

impl Default for ParryPhysicsWorld {
    fn default() -> Self {
        Self::new([0.0, -9.81, 0.0])
    }
}

impl ParryPhysicsWorld {
    pub fn new(gravity: [f32; 3]) -> Self {
        Self {
            gravity,
            bodies: Vec::new(),
            next_id: 1,
            last_contacts: 0,
        }
    }

    pub fn clear(&mut self) {
        self.bodies.clear();
        self.last_contacts = 0;
    }

    /// Remove only bodies owned by `UnifiedScene` (`ParryBodyOwner::Scene`), preserving
    /// externally owned static bodies (such as terrain heightfields).
    pub fn clear_scene_bodies(&mut self) {
        self.bodies.retain(|b| b.owner != ParryBodyOwner::Scene);
        self.last_contacts = 0;
    }

    /// Set the ownership tag of an existing body by its internal ID.
    pub fn set_body_owner(&mut self, body_id: u32, owner: ParryBodyOwner) -> bool {
        if let Some(b) = self.bodies.iter_mut().find(|b| b.id == body_id) {
            b.owner = owner;
            true
        } else {
            false
        }
    }

    /// Mark all bodies currently in the world at index `>= start_index` as owned by `owner`.
    pub fn mark_tail_owner(&mut self, start_index: usize, owner: ParryBodyOwner) {
        if start_index < self.bodies.len() {
            for b in &mut self.bodies[start_index..] {
                b.owner = owner;
            }
        }
    }

    /// Push a static collision body with explicit label and ownership.
    ///
    /// External geometry subsystems (e.g. terrain heightfields with label `"terrain"`)
    /// should use `ParryBodyOwner::External` so `sim::rebuild_parry_from_scene` preserves them.
    pub fn push_static_body(
        &mut self,
        label: impl Into<String>,
        position: [f32; 3],
        kind: ParryColliderKind,
        shape: SharedShape,
        owner: ParryBodyOwner,
    ) -> Result<u32, String> {
        let id = self.alloc_id()?;
        self.bodies.push(ParryBody {
            id,
            entity_id: None,
            label: label.into(),
            solid: true,
            owner,
            dynamic: false,
            position,
            velocity: [0.0; 3],
            mass: 0.0,
            inv_mass: 0.0,
            restitution: 0.2,
            friction: 0.5,
            linear_damping: 0.0,
            kind,
            shape,
        });
        Ok(id)
    }

    /// Returns whether the ID currently refers to a heightfield collider.
    pub fn is_heightfield(&self, id: u32) -> bool {
        // Bodies are appended in ID order and removal preserves that order.
        self.bodies
            .binary_search_by_key(&id, |body| body.id)
            .is_ok_and(|index| {
                matches!(self.bodies[index].kind, ParryColliderKind::HeightField { .. })
            })
    }

    pub fn body_count(&self) -> usize {
        self.bodies.len()
    }

    pub fn last_contacts(&self) -> usize {
        self.last_contacts
    }

    pub fn bodies_state(&self) -> Vec<ParryBodyState> {
        self.bodies
            .iter()
            .map(|b| ParryBodyState {
                id: b.id,
                position: b.position,
                velocity: b.velocity,
                mass: b.mass,
            })
            .collect()
    }

    fn alloc_id(&mut self) -> Result<u32, String> {
        let id = u32::try_from(self.next_id).map_err(|_| "physics body IDs exhausted".to_string())?;
        self.next_id += 1;
        Ok(id)
    }

    /// Add an infinite static ground/wall plane defined by `normal * x = offset`.
    pub fn add_ground_plane(&mut self, normal: [f32; 3], offset: f32) -> Result<u32, String> {
        self.add_ground_plane_with_owner(normal, offset, ParryBodyOwner::External)
    }

    /// Add an infinite static ground/wall plane with explicit ownership.
    pub fn add_ground_plane_with_owner(
        &mut self,
        normal: [f32; 3],
        offset: f32,
        owner: ParryBodyOwner,
    ) -> Result<u32, String> {
        let n = Vec3::from_array(normal);
        if !n.is_finite() || !offset.is_finite() {
            return Err("plane normal and offset must be finite".to_string());
        }
        let n = n
            .try_normalize()
            .ok_or_else(|| "plane normal must be non-zero".to_string())?;
        let pos = (n * offset).to_array();
        let shape = SharedShape::new(HalfSpace::new(to_parry_vec(n)));
        let id = self.push_static_body(
            "ground_plane",
            pos,
            ParryColliderKind::Plane {
                normal: n.to_array(),
                offset,
            },
            shape,
            owner,
        )?;
        Ok(id)
    }

    /// Spawn a dynamic sphere (`mass > 0`) or static sphere (`mass <= 0`).
    pub fn spawn_sphere(
        &mut self,
        position: [f32; 3],
        mass: f32,
        radius: f32,
    ) -> Result<u32, String> {
        self.add_entity_sphere(None, "sphere", position, radius, mass, true)
    }

    /// Spawn an entity-linked sphere collider/rigid body.
    pub fn add_entity_sphere(
        &mut self,
        entity_id: Option<u64>,
        label: impl Into<String>,
        position: [f32; 3],
        radius: f32,
        mass: f32,
        solid: bool,
    ) -> Result<u32, String> {
        let p = Vec3::from_array(position);
        if !p.is_finite() || !mass.is_finite() || !radius.is_finite() {
            return Err("sphere position, mass, and radius must be finite".to_string());
        }
        if p.abs().max_element() > MAX_SAFE_RAY_COORD {
            return Err("sphere position exceeds finite simulation bounds".to_string());
        }
        if radius <= 0.0 {
            return Err(format!("sphere radius must be > 0 (got {radius})"));
        }
        let dynamic = mass > 0.0;
        let inv_mass = if dynamic { 1.0 / mass.max(1e-4) } else { 0.0 };
        let id = self.alloc_id()?;
        let shape = SharedShape::new(Ball::new(radius));
        self.bodies.push(ParryBody {
            id,
            entity_id,
            label: label.into(),
            solid,
            // Entity-bound bodies belong to the scene, so a scene rebuild replaces them
            // instead of leaving a duplicate or a ghost collider behind.
            owner: if entity_id.is_some() {
                ParryBodyOwner::Scene
            } else {
                ParryBodyOwner::External
            },
            dynamic,
            position,
            velocity: [0.0; 3],
            mass: if dynamic { mass.max(1e-4) } else { 0.0 },
            inv_mass,
            restitution: 0.25,
            friction: 0.45,
            linear_damping: 0.02,
            kind: ParryColliderKind::Sphere { radius },
            shape,
        });
        Ok(id)
    }

    /// Spawn a static or dynamic box (`Cuboid`) with given `half_extents`.
    pub fn add_box(
        &mut self,
        position: [f32; 3],
        half_extents: [f32; 3],
        mass: f32,
    ) -> Result<u32, String> {
        self.add_entity_box(None, "box", position, half_extents, mass, true)
    }

    /// Spawn an entity-linked box (`Cuboid`) collider/rigid body.
    pub fn add_entity_box(
        &mut self,
        entity_id: Option<u64>,
        label: impl Into<String>,
        position: [f32; 3],
        half_extents: [f32; 3],
        mass: f32,
        solid: bool,
    ) -> Result<u32, String> {
        let p = Vec3::from_array(position);
        let he = Vec3::from_array(half_extents);
        if !p.is_finite() || !he.is_finite() || !mass.is_finite() {
            return Err("box position, half_extents, and mass must be finite".to_string());
        }
        if he.x <= 0.0 || he.y <= 0.0 || he.z <= 0.0 {
            return Err("box half_extents must be > 0".to_string());
        }
        let dynamic = mass > 0.0;
        let inv_mass = if dynamic { 1.0 / mass.max(1e-4) } else { 0.0 };
        let id = self.alloc_id()?;
        let shape = SharedShape::new(Cuboid::new(to_parry_vec(he)));
        self.bodies.push(ParryBody {
            id,
            entity_id,
            label: label.into(),
            solid,
            // Entity-bound bodies belong to the scene, so a scene rebuild replaces them
            // instead of leaving a duplicate or a ghost collider behind.
            owner: if entity_id.is_some() {
                ParryBodyOwner::Scene
            } else {
                ParryBodyOwner::External
            },
            dynamic,
            position,
            velocity: [0.0; 3],
            mass: if dynamic { mass.max(1e-4) } else { 0.0 },
            inv_mass,
            restitution: 0.25,
            friction: 0.5,
            linear_damping: 0.02,
            kind: ParryColliderKind::Box { half_extents },
            shape,
        });
        Ok(id)
    }

    /// Add a static `parry3d::shape::TriMesh` collider, safely filtering out any degenerate or
    /// non-finite triangles first. Returns `Ok(None)` if no valid triangles remain.
    pub fn add_trimesh(&mut self, triangles: &[[Vec3; 3]]) -> Result<Option<u32>, String> {
        self.add_entity_trimesh(None, "trimesh", triangles, true)
    }

    /// Add an entity-linked static `parry3d::shape::TriMesh` collider.
    pub fn add_entity_trimesh(
        &mut self,
        entity_id: Option<u64>,
        label: impl Into<String>,
        triangles: &[[Vec3; 3]],
        solid: bool,
    ) -> Result<Option<u32>, String> {
        let clean = filter_valid_triangles(triangles);
        if clean.is_empty() {
            return Ok(None);
        }
        let (vertices, indices) = triangles_to_indexed(&clean);
        if indices.is_empty() {
            return Ok(None);
        }
        let tri_count = indices.len();
        let trimesh = TriMesh::new(vertices, indices)
            .map_err(|e| format!("parry3d TriMesh::new failed: {e}"))?;
        let id = self.alloc_id()?;
        self.bodies.push(ParryBody {
            id,
            entity_id,
            label: label.into(),
            solid,
            // Entity-bound bodies belong to the scene, so a scene rebuild replaces them
            // instead of leaving a duplicate or a ghost collider behind.
            owner: if entity_id.is_some() {
                ParryBodyOwner::Scene
            } else {
                ParryBodyOwner::External
            },
            dynamic: false,
            position: [0.0; 3],
            velocity: [0.0; 3],
            mass: 0.0,
            inv_mass: 0.0,
            restitution: 0.25,
            friction: 0.5,
            linear_damping: 0.0,
            kind: ParryColliderKind::TriMesh {
                triangle_count: tri_count,
            },
            shape: SharedShape::new(trimesh),
        });
        Ok(Some(id))
    }

    /// Add one static convex hull collider built from a point cloud.
    ///
    /// Returns `Ok(None)` when the points do not span a volume (fewer than four, or coplanar),
    /// so a caller can fall back to a primitive fit.
    pub fn add_convex_hull_points(
        &mut self,
        label: impl Into<String>,
        points: &[Vec3],
    ) -> Result<Option<u32>, String> {
        if points.iter().any(|p| !p.is_finite()) {
            return Err("convex hull points must be finite".to_string());
        }
        let cloud: Vec<Vector> = points.iter().map(|p| to_parry_vec(*p)).collect();
        let Some(poly) = ConvexPolyhedron::from_convex_hull(&cloud) else {
            return Ok(None);
        };
        let vertex_count = poly.points().len();
        let id = self.alloc_id()?;
        self.bodies.push(ParryBody {
            id,
            entity_id: None,
            label: label.into(),
            solid: true,
            owner: ParryBodyOwner::External,
            dynamic: false,
            position: [0.0; 3],
            velocity: [0.0; 3],
            mass: 0.0,
            inv_mass: 0.0,
            restitution: 0.25,
            friction: 0.5,
            linear_damping: 0.0,
            kind: ParryColliderKind::ConvexHull { vertex_count },
            shape: SharedShape::new(poly),
        });
        Ok(Some(id))
    }

    /// Decompose a triangle mesh via `VHACD` and register each valid convex hull as a static collider.
    pub fn add_vhacd_trimesh(
        &mut self,
        triangles: &[[Vec3; 3]],
        params: &ParryVhacdParams,
    ) -> Result<Vec<u32>, String> {
        let hulls = decompose_convex_hulls_vhacd(triangles, params)?;
        if self.next_id + hulls.len() as u64 > u64::from(u32::MAX) + 1 {
            return Err("physics body IDs exhausted".to_string());
        }
        let mut ids = Vec::with_capacity(hulls.len());
        for hull in hulls {
            let vcount = hull.vertices.len();
            let id = self.alloc_id()?;
            self.bodies.push(ParryBody {
                id,
                entity_id: None,
                label: "vhacd_hull".to_string(),
                solid: true,
                owner: ParryBodyOwner::External,
                dynamic: false,
                position: [0.0; 3],
                velocity: [0.0; 3],
                mass: 0.0,
                inv_mass: 0.0,
                restitution: 0.25,
                friction: 0.5,
                linear_damping: 0.0,
                kind: ParryColliderKind::ConvexHull {
                    vertex_count: vcount,
                },
                shape: SharedShape::new(hull.polyhedron),
            });
            ids.push(id);
        }
        Ok(ids)
    }

    /// Add a static `parry3d::shape::HeightField` collider with optional removed hole cells.
    /// `heights_zx` is row-major with `nrows` rows along Z and `ncols` columns along X (`nrows * ncols`).
    pub fn add_heightfield(
        &mut self,
        center: [f32; 3],
        scale: [f32; 3],
        nrows: usize,
        ncols: usize,
        heights_zx: &[f32],
        hole_cells: &[(usize, usize)],
    ) -> Result<u32, String> {
        if nrows < 2 || ncols < 2 {
            return Err(format!(
                "heightfield requires at least 2x2 samples (got {nrows}x{ncols})"
            ));
        }
        if heights_zx.len() != nrows * ncols {
            return Err(format!(
                "heightfield sample count {} != {nrows}x{ncols}",
                heights_zx.len()
            ));
        }
        if !Vec3::from_array(center).is_finite()
            || !Vec3::from_array(scale).is_finite()
            || scale[0] <= 0.0
            || scale[1] <= 0.0
            || scale[2] <= 0.0
        {
            return Err("heightfield center and positive scale must be finite".to_string());
        }
        if heights_zx.iter().any(|h| !h.is_finite()) {
            return Err("heightfield contains non-finite height value".to_string());
        }
        let mut arr = Array2::repeat(nrows, ncols, 0.0f32);
        for iz in 0..nrows {
            for ix in 0..ncols {
                arr[(iz, ix)] = heights_zx[iz * ncols + ix];
            }
        }
        let mut hf = HeightField::new(arr, to_parry_vec(Vec3::from_array(scale)));
        for &(iz, ix) in hole_cells {
            if iz < nrows - 1 && ix < ncols - 1 {
                hf.set_cell_status(iz, ix, HeightFieldCellStatus::CELL_REMOVED);
            }
        }
        self.add_static_heightfield_body(
            "terrain",
            center,
            0.1,
            0.65,
            ParryColliderKind::HeightField { nrows, ncols },
            SharedShape::new(hf),
        )
    }

    /// Add a static, externally owned terrain heightfield body (kept by `clear_scene_bodies`).
    fn add_static_heightfield_body(
        &mut self,
        label: &str,
        position: [f32; 3],
        restitution: f32,
        friction: f32,
        kind: ParryColliderKind,
        shape: SharedShape,
    ) -> Result<u32, String> {
        let id = self.push_static_body(label, position, kind, shape, ParryBodyOwner::External)?;
        if let Some(body) = self.bodies.iter_mut().find(|b| b.id == id) {
            body.restitution = restitution;
            body.friction = friction;
        }
        Ok(id)
    }

    /// Remove a body by ID. Returns `true` if removed.
    pub fn remove_body(&mut self, id: u32) -> bool {
        let before = self.bodies.len();
        self.bodies.retain(|b| b.id != id);
        self.bodies.len() != before
    }

    /// Set velocity on a body by ID.
    pub fn set_velocity(&mut self, id: u32, velocity: [f32; 3]) -> bool {
        if !Vec3::from_array(velocity).is_finite() {
            return false;
        }
        if let Some(b) = self.bodies.iter_mut().find(|b| b.id == id) {
            b.velocity = velocity;
            true
        } else {
            false
        }
    }

    /// Advance one fixed step `dt` using `parry3d::query::contact`. Returns contacts resolved this step.
    pub fn step(&mut self, dt: f32) -> usize {
        if !dt.is_finite() || dt <= 0.0 {
            self.last_contacts = 0;
            return 0;
        }
        let g = Vec3::from_array(self.gravity);
        let g = if g.is_finite() { g } else { Vec3::new(0.0, -9.81, 0.0) };

        for b in &mut self.bodies {
            if !b.dynamic {
                continue;
            }
            let damp = (1.0 - b.linear_damping.clamp(0.0, 1.0) * dt).max(0.0);
            let mut v = (Vec3::from_array(b.velocity) + g * dt) * damp;
            if !v.is_finite() {
                v = Vec3::ZERO;
            }
            let p = Vec3::from_array(b.position) + v * dt;
            if p.is_finite() {
                b.velocity = v.to_array();
                b.position = p.to_array();
            }
        }

        let n = self.bodies.len();
        let mut contacts = 0usize;
        let prediction = 1.0e-3_f32;

        for i in 0..n {
            if !self.bodies[i].solid {
                continue;
            }
            for j in (i + 1)..n {
                if !self.bodies[j].solid {
                    continue;
                }
                let inv_a = self.bodies[i].inv_mass;
                let inv_b = self.bodies[j].inv_mass;
                let inv_sum = inv_a + inv_b;
                if inv_sum <= 0.0 {
                    continue;
                }
                let pose_a = self.bodies[i].pose();
                let pose_b = self.bodies[j].pose();
                let shape_a = self.bodies[i].shape.as_ref();
                let shape_b = self.bodies[j].shape.as_ref();

                let Ok(Some(c)) = contact(&pose_a, shape_a, &pose_b, shape_b, prediction) else {
                    continue;
                };
                if !c.dist.is_finite() || c.dist > prediction {
                    continue;
                }
                let normal = from_parry_vec(c.normal1).normalize_or_zero();
                if normal.length_squared() < 0.5 || !normal.is_finite() {
                    continue;
                }

                contacts += 1;
                let pen = (-c.dist).max(0.0);
                if pen > 1.0e-5 {
                    let corr = normal * ((pen * 0.85) / inv_sum);
                    let mut pa = Vec3::from_array(self.bodies[i].position) - corr * inv_a;
                    let mut pb = Vec3::from_array(self.bodies[j].position) + corr * inv_b;
                    if !pa.is_finite() {
                        pa = Vec3::from_array(self.bodies[i].position);
                    }
                    if !pb.is_finite() {
                        pb = Vec3::from_array(self.bodies[j].position);
                    }
                    self.bodies[i].position = pa.to_array();
                    self.bodies[j].position = pb.to_array();
                }

                let mut va = Vec3::from_array(self.bodies[i].velocity);
                let mut vb = Vec3::from_array(self.bodies[j].velocity);
                let rv = vb - va;
                let vn = rv.dot(normal);
                if vn < 0.0 {
                    let e = if vn.abs() > 1.0 {
                        self.bodies[i].restitution.min(self.bodies[j].restitution)
                    } else {
                        0.0
                    };
                    let jn = -(1.0 + e) * vn / inv_sum;
                    let impulse = normal * jn;
                    va -= impulse * inv_a;
                    vb += impulse * inv_b;

                    let rv_after = vb - va;
                    let tangent = rv_after - normal * rv_after.dot(normal);
                    let t_len = tangent.length();
                    if t_len > 1.0e-5 {
                        let t_dir = tangent / t_len;
                        let mu = (self.bodies[i].friction * self.bodies[j].friction).sqrt();
                        let jt = (-rv_after.dot(t_dir) / inv_sum).clamp(-jn * mu, jn * mu);
                        let f_imp = t_dir * jt;
                        va -= f_imp * inv_a;
                        vb += f_imp * inv_b;
                    }
                    if va.is_finite() {
                        self.bodies[i].velocity = va.to_array();
                    }
                    if vb.is_finite() {
                        self.bodies[j].velocity = vb.to_array();
                    }
                }
            }
        }

        self.last_contacts = contacts;
        contacts
    }

    /// Advance `steps` sub-steps of `dt` and return total resolved contacts across the batch.
    pub fn step_n(&mut self, dt: f32, steps: u32) -> Result<ParryStepStats, String> {
        if !dt.is_finite() || dt <= 0.0 {
            return Err(format!("dt must be finite and > 0 (got {dt})"));
        }
        let clamped_steps = steps.clamp(1, 240);
        let mut total_contacts = 0usize;
        for _ in 0..clamped_steps {
            total_contacts += self.step(dt);
        }
        Ok(ParryStepStats {
            steps: clamped_steps,
            body_count: self.bodies.len(),
            contacts: total_contacts,
        })
    }

    /// Cast a ray against all shapes in this `ParryPhysicsWorld`, guarding against non-finite
    /// or extreme (> `1e12`) coordinates/distances.
    pub fn raycast(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        max_dist: f32,
    ) -> Result<Option<ParryRayHit>, String> {
        let o = Vec3::from_array(origin);
        let d_raw = Vec3::from_array(direction);
        if !o.is_finite() || !d_raw.is_finite() || !max_dist.is_finite() || max_dist < 0.0 {
            return Err("raycast origin, direction, and max_dist must be finite and valid".to_string());
        }
        if o.abs().max_element() > MAX_SAFE_RAY_COORD || max_dist > MAX_SAFE_RAY_COORD {
            return Err(format!(
                "raycast coordinates/max_dist exceed safe simulation bounds ({MAX_SAFE_RAY_COORD:e})"
            ));
        }
        let d = d_raw
            .try_normalize()
            .ok_or_else(|| "raycast direction must be non-zero".to_string())?;
        if max_dist == 0.0 {
            return Ok(None);
        }

        let ray = Ray::new(to_parry_vec(o), to_parry_vec(d));
        let mut best: Option<ParryRayHit> = None;
        let mut best_toi = max_dist;

        for b in &self.bodies {
            let pose = b.pose();
            if let Some(hit) = b
                .shape
                .cast_ray_and_get_normal(&pose, &ray, best_toi, true)
            {
                let toi = hit.time_of_impact;
                if !toi.is_finite() || toi < 0.0 || toi > best_toi {
                    continue;
                }
                let pt = o + d * toi;
                let n = from_parry_vec(hit.normal).normalize_or_zero();
                if !pt.is_finite() || !n.is_finite() {
                    continue;
                }
                best_toi = toi;
                best = Some(ParryRayHit {
                    body_id: b.id,
                    distance: toi,
                    point: pt.to_array(),
                    normal: n.to_array(),
                });
            }
        }
        Ok(best)
    }

    /// Borrow all registered `ParryBody` records in deterministic insertion order.
    pub fn bodies(&self) -> &[ParryBody] {
        &self.bodies
    }

    /// Update solid/passable state for all bodies owned by `entity_id`.
    pub fn set_entity_solid(&mut self, entity_id: u64, solid: bool) {
        for b in &mut self.bodies {
            if b.entity_id == Some(entity_id) {
                b.solid = solid;
            }
        }
    }

    /// Update world position for all bodies owned by `entity_id`.
    pub fn set_entity_position(&mut self, entity_id: u64, position: [f32; 3]) {
        if !Vec3::from_array(position).is_finite() {
            return;
        }
        for b in &mut self.bodies {
            if b.entity_id == Some(entity_id) {
                b.position = position;
            }
        }
    }

    /// Apply a linear velocity impulse to all dynamic bodies owned by `entity_id`.
    pub fn apply_entity_impulse(&mut self, entity_id: u64, impulse: [f32; 3]) -> bool {
        let imp = Vec3::from_array(impulse);
        if !imp.is_finite() {
            return false;
        }
        let mut hit = false;
        for b in &mut self.bodies {
            if b.entity_id == Some(entity_id) && b.dynamic {
                let v = Vec3::from_array(b.velocity) + imp * b.inv_mass;
                if v.is_finite() {
                    b.velocity = v.to_array();
                    hit = true;
                }
            }
        }
        hit
    }

    /// Remove all bodies owned by `entity_id`.
    pub fn remove_entity(&mut self, entity_id: u64) {
        self.bodies.retain(|b| b.entity_id != Some(entity_id));
    }

    /// Return `(entity_id, position, velocity)` for all dynamic entity-linked bodies.
    pub fn dynamic_entity_positions(&self) -> Vec<(u64, [f32; 3], [f32; 3])> {
        self.bodies
            .iter()
            .filter_map(|b| {
                if b.dynamic {
                    b.entity_id.map(|eid| (eid, b.position, b.velocity))
                } else {
                    None
                }
            })
            .collect()
    }

    /// Swept micro-step character controller collision resolution against all solid bodies in
    /// this `ParryPhysicsWorld`.
    ///
    /// - Horizontal motion `(delta[0], delta[2])` is subdivided into micro-steps of `<= 0.10 m`
    ///   so high speeds or large timesteps cannot tunnel through walls or closed doors.
    /// - Vertical support is resolved against real solid bodies (floor slabs, platforms,
    ///   trimeshes, or an explicit ground `Plane`), never a hardcoded `y = 0` clamp.
    ///
    /// Returns `(resolved_pos, grounded, unique_contacts)`.
    pub fn resolve_character_sweep(
        &self,
        start_pos: [f32; 3],
        delta: [f32; 3],
        half_extents: [f32; 3],
        ignore_entity: Option<u64>,
    ) -> CharacterSweepResult {
        let hx = half_extents[0].max(0.1);
        let hy = half_extents[1].max(0.2);
        let hz = half_extents[2].max(0.1);
        // Leave 5 cm clearance above feet so horizontal wall push-out never snags on floor slabs.
        let floor_clear = 0.05_f32.min(hy * 0.25);
        let hy_inner = (hy - floor_clear * 0.5).max(0.15);
        let player_shape = Cuboid::new(Vector::new(hx, hy_inner, hz));

        let mut pos = start_pos;
        let mut contacts: Vec<(Option<u64>, String)> = Vec::new();
        let mut push_contact = |eid: Option<u64>, label: &str| {
            if !contacts.iter().any(|(e, l)| *e == eid && l == label) {
                contacts.push((eid, label.to_string()));
            }
        };

        let is_ignored = |b: &ParryBody| -> bool {
            ignore_entity.is_some_and(|ig| b.entity_id == Some(ig))
        };

        // 1. Horizontal swept micro-steps (bounded at MAX_SWEEP_SUBSTEPS = 256;
        //    for long displacements > 25.6 m, run a continuous TOI cast_shapes clamp
        //    first so arbitrarily long steps cannot tunnel and stay O(bodies) bounded).
        const MAX_SWEEP_SUBSTEPS: u32 = 256;
        const MAX_MICRO_STEP_M: f32 = 0.10;
        let mut h_dx = delta[0];
        let mut h_dz = delta[2];
        let mut horiz_dist = (h_dx * h_dx + h_dz * h_dz).sqrt();

        if horiz_dist > (MAX_SWEEP_SUBSTEPS as f32) * MAX_MICRO_STEP_M {
            let center_y = pos[1] + floor_clear + hy_inner;
            let start_pose = Pose::translation(pos[0], center_y, pos[2]);
            let vel_vec = Vector::new(h_dx, 0.0, h_dz);
            let opts = ShapeCastOptions::with_max_time_of_impact(1.0);
            let mut min_toi = 1.0_f32;
            let mut toi_hit: Option<(Option<u64>, String)> = None;
            for b in &self.bodies {
                if !b.solid || is_ignored(b) {
                    continue;
                }
                if matches!(b.kind, ParryColliderKind::Plane { .. }) {
                    continue;
                }
                let b_pose = b.pose();
                if let Ok(Some(hit)) = cast_shapes(
                    &start_pose,
                    vel_vec,
                    &player_shape,
                    &b_pose,
                    Vector::ZERO,
                    b.shape.as_ref(),
                    opts,
                ) {
                    if hit.time_of_impact.is_finite()
                        && hit.time_of_impact >= 0.0
                        && hit.time_of_impact < min_toi
                    {
                        min_toi = hit.time_of_impact;
                        toi_hit = Some((b.entity_id, b.label.clone()));
                    }
                }
            }
            if let Some((eid, lbl)) = toi_hit {
                push_contact(eid, &lbl);
                let safe_t = (min_toi - (0.01 / horiz_dist)).clamp(0.0, 1.0);
                h_dx *= safe_t;
                h_dz *= safe_t;
                horiz_dist = (h_dx * h_dx + h_dz * h_dz).sqrt();
            }
        }

        let substeps = if horiz_dist > 1.0e-6 {
            ((horiz_dist / MAX_MICRO_STEP_M).ceil() as u32).clamp(1, MAX_SWEEP_SUBSTEPS)
        } else {
            1
        };
        let step_x = h_dx / (substeps as f32);
        let step_z = h_dz / (substeps as f32);

        for _ in 0..substeps {
            pos[0] += step_x;
            pos[2] += step_z;

            for _iter in 0..4 {
                let mut any_push = false;
                let center_y = pos[1] + floor_clear + hy_inner;
                let player_pose = Pose::translation(pos[0], center_y, pos[2]);

                for b in &self.bodies {
                    if !b.solid || is_ignored(b) {
                        continue;
                    }
                    if matches!(b.kind, ParryColliderKind::Plane { .. }) {
                        continue;
                    }
                    let b_pose = b.pose();
                    let Ok(Some(c)) = contact(&player_pose, &player_shape, &b_pose, b.shape.as_ref(), 0.0)
                    else {
                        continue;
                    };
                    if !c.dist.is_finite() || c.dist >= 0.0 {
                        continue;
                    }
                    let n = from_parry_vec(c.normal1).normalize_or_zero();
                    if !n.is_finite() || n.y.abs() > 0.7 {
                        continue;
                    }
                    let nh = Vec3::new(n.x, 0.0, n.z);
                    let nh_len = nh.length();
                    if nh_len <= 1.0e-4 {
                        continue;
                    }
                    let dir = nh / nh_len;
                    let pen = -c.dist + 1.0e-4;
                    pos[0] -= dir.x * pen;
                    pos[2] -= dir.z * pen;
                    push_contact(b.entity_id, &b.label);
                    any_push = true;
                }
                if !any_push {
                    break;
                }
            }
        }

        // 2. Vertical motion & real floor/ceiling support from ParryPhysicsWorld
        let prev_y = pos[1];
        let next_y = prev_y + delta[1];
        let mut grounded = false;

        if delta[1] <= 0.0 {
            let probe_origin_y = prev_y + 0.35;
            let max_probe_dist = (probe_origin_y - next_y).max(0.45) + 0.05;
            let offsets = [
                (0.0_f32, 0.0_f32),
                (hx * 0.7, hz * 0.7),
                (-hx * 0.7, hz * 0.7),
                (hx * 0.7, -hz * 0.7),
                (-hx * 0.7, -hz * 0.7),
            ];
            let mut best_ground: Option<f32> = None;
            for (ox, oz) in offsets {
                let ray = Ray::new(
                    Vector::new(pos[0] + ox, probe_origin_y, pos[2] + oz),
                    Vector::new(0.0, -1.0, 0.0),
                );
                for b in &self.bodies {
                    if !b.solid || is_ignored(b) {
                        continue;
                    }
                    let b_pose = b.pose();
                    if let Some(hit) =
                        b.shape
                            .cast_ray_and_get_normal(&b_pose, &ray, max_probe_dist, true)
                    {
                        let n = from_parry_vec(hit.normal);
                        if hit.time_of_impact.is_finite() && hit.time_of_impact >= 0.0 && n.y > 0.5 {
                            let hit_y = probe_origin_y - hit.time_of_impact;
                            if hit_y <= prev_y + 0.35 {
                                best_ground = Some(match best_ground {
                                    Some(cur) => cur.max(hit_y),
                                    None => hit_y,
                                });
                            }
                        }
                    }
                }
            }
            if let Some(gy) = best_ground {
                if next_y <= gy + 1.0e-3 {
                    pos[1] = gy;
                    grounded = true;
                } else {
                    pos[1] = next_y;
                }
            } else {
                pos[1] = next_y;
            }
        } else {
            // Moving upward: clamp against solid ceilings
            let head_origin_y = prev_y + hy * 2.0 - 0.1;
            let ray = Ray::new(
                Vector::new(pos[0], head_origin_y, pos[2]),
                Vector::new(0.0, 1.0, 0.0),
            );
            let mut clamped_y = next_y;
            for b in &self.bodies {
                if !b.solid || is_ignored(b) {
                    continue;
                }
                if matches!(b.kind, ParryColliderKind::Plane { .. }) {
                    continue;
                }
                let b_pose = b.pose();
                if let Some(hit) =
                    b.shape
                        .cast_ray_and_get_normal(&b_pose, &ray, delta[1] + 0.15, true)
                {
                    if hit.time_of_impact.is_finite() && hit.time_of_impact >= 0.0 {
                        let ceil_y = head_origin_y + hit.time_of_impact - hy * 2.0;
                        clamped_y = clamped_y.min(ceil_y.max(prev_y));
                    }
                }
            }
            pos[1] = clamped_y;
        }

        (pos, grounded, contacts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parry_falling_sphere_contacts_and_raycast_t1_p15_02() {
        let mut world = ParryPhysicsWorld::default();
        world.add_ground_plane([0.0, 1.0, 0.0], 0.0).unwrap();
        let sphere_id = world.spawn_sphere([0.0, 2.0, 0.0], 1.0, 0.5).unwrap();
        let stats = world.step_n(1.0 / 60.0, 60).unwrap();
        assert!(stats.contacts >= 1, "falling sphere must contact ground");
        let st = world
            .bodies_state()
            .into_iter()
            .find(|b| b.id == sphere_id)
            .unwrap();
        assert!(st.position[1].is_finite() && st.position[1] >= 0.45);

        let hit = world
            .raycast([0.0, 5.0, 0.0], [0.0, -1.0, 0.0], 20.0)
            .unwrap()
            .expect("raycast should hit sphere or ground");
        assert!(hit.distance.is_finite() && hit.distance > 0.0);
    }

    #[test]
    fn parry_rejects_degenerate_coplanar_triangles_t2_p15_03() {
        let degenerate = vec![[
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ]];
        assert!(filter_valid_triangles(&degenerate).is_empty());

        let mut world = ParryPhysicsWorld::default();
        assert_eq!(world.add_trimesh(&degenerate).unwrap(), None);
        assert!(world
            .add_vhacd_trimesh(&degenerate, &ParryVhacdParams::default())
            .unwrap()
            .is_empty());
        let stats = world.step_n(1.0 / 60.0, 5).unwrap();
        assert_eq!(stats.contacts, 0);
    }

    #[test]
    fn parry_guards_extreme_and_non_finite_raycast_t2_p15_04() {
        let mut world = ParryPhysicsWorld::default();
        world.add_ground_plane([0.0, 1.0, 0.0], 0.0).unwrap();

        let res_extreme = world.raycast([1e30, 1e30, 1e30], [0.0, -1.0, 0.0], 1e30);
        assert!(res_extreme.is_err(), "1e30 raycast must cleanly Err");

        let res_nan = world.raycast([f32::NAN, 0.0, 0.0], [0.0, -1.0, 0.0], 10.0);
        assert!(res_nan.is_err(), "NaN raycast must cleanly Err");
    }

    #[test]
    fn parry_vhacd_decomposes_l_shaped_concave_mesh() {
        // Concave L-shape built from two overlapping boxes' triangle soups
        let mut tris = Vec::new();
        let push_box = |min: Vec3, max: Vec3, out: &mut Vec<[Vec3; 3]>| {
            let p000 = Vec3::new(min.x, min.y, min.z);
            let p100 = Vec3::new(max.x, min.y, min.z);
            let p010 = Vec3::new(min.x, max.y, min.z);
            let p110 = Vec3::new(max.x, max.y, min.z);
            let p001 = Vec3::new(min.x, min.y, max.z);
            let p101 = Vec3::new(max.x, min.y, max.z);
            let p011 = Vec3::new(min.x, max.y, max.z);
            let p111 = Vec3::new(max.x, max.y, max.z);
            out.extend_from_slice(&[
                [p010, p011, p111],
                [p010, p111, p110],
                [p000, p100, p101],
                [p000, p101, p001],
                [p100, p110, p111],
                [p100, p111, p101],
                [p000, p001, p011],
                [p000, p011, p010],
                [p001, p101, p111],
                [p001, p111, p011],
                [p000, p010, p110],
                [p000, p110, p100],
            ]);
        };
        push_box(Vec3::new(0.0, 0.0, 0.0), Vec3::new(3.0, 1.0, 1.0), &mut tris);
        push_box(Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.0, 3.0, 1.0), &mut tris);

        let hulls = decompose_convex_hulls_vhacd(&tris, &ParryVhacdParams::default()).unwrap();
        assert!(!hulls.is_empty(), "VHACD must generate >= 1 convex hull");

        let mut world = ParryPhysicsWorld::default();
        let ids = world
            .add_vhacd_trimesh(&tris, &ParryVhacdParams::default())
            .unwrap();
        assert_eq!(ids.len(), hulls.len());
        let hit = world
            .raycast([2.0, 5.0, 0.5], [0.0, -1.0, 0.0], 10.0)
            .unwrap()
            .expect("raycast should hit decomposed L-shape base");
        assert!((hit.point[1] - 1.0).abs() < 0.15);
    }

    #[test]
    fn parry_simulation_is_deterministic_across_runs_t1_p15_05() {
        let run = || {
            let mut w = ParryPhysicsWorld::default();
            w.add_ground_plane([0.0, 1.0, 0.0], 0.0).unwrap();
            w.spawn_sphere([0.0, 3.0, 0.0], 1.5, 0.5).unwrap();
            w.spawn_sphere([0.2, 4.5, 0.0], 2.0, 0.4).unwrap();
            let stats = w.step_n(1.0 / 60.0, 90).unwrap();
            (stats, w.bodies_state())
        };
        let (s1, b1) = run();
        let (s2, b2) = run();
        assert_eq!(s1, s2);
        assert_eq!(b1.len(), b2.len());
        for (a, b) in b1.iter().zip(b2.iter()) {
            assert_eq!(a.position, b.position);
            assert_eq!(a.velocity, b.velocity);
        }
    }

    #[test]
    fn clear_scene_bodies_preserves_external_terrain_body() {
        let mut w = ParryPhysicsWorld::default();
        let terrain_shape = SharedShape::new(Cuboid::new(Vector::new(50.0, 0.5, 50.0)));
        w.push_static_body(
            "terrain",
            [0.0, -0.5, 0.0],
            ParryColliderKind::Box {
                half_extents: [50.0, 0.5, 50.0],
            },
            terrain_shape,
            ParryBodyOwner::External,
        )
        .unwrap();
        let scene_box = w
            .add_entity_box(Some(10), "wall", [5.0, 1.0, 0.0], [0.5, 2.0, 5.0], 0.0, true)
            .unwrap();
        w.set_body_owner(scene_box, ParryBodyOwner::Scene);
        assert_eq!(w.body_count(), 2);

        w.clear_scene_bodies();
        assert_eq!(w.body_count(), 1, "external terrain body must survive clear_scene_bodies");
        let (pos, grounded, _) = w.resolve_character_sweep([0.0, 0.2, 0.0], [0.0, -0.5, 0.0], [0.35, 0.9, 0.35], None);
        assert!(grounded, "ignore_entity=None must still collide with entity_id=None terrain");
        assert!(pos[1].abs() < 0.05, "expected landing on terrain top y=0, got {}", pos[1]);
    }

    #[test]
    fn entity_bound_bodies_default_to_scene_ownership() {
        let mut w = ParryPhysicsWorld::default();
        w.add_entity_sphere(Some(7), "ball", [0.0, 2.0, 0.0], 1.0, 0.5, true).unwrap();
        w.add_entity_box(Some(8), "crate", [2.0, 1.0, 0.0], [0.5, 0.5, 0.5], 1.0, true).unwrap();
        w.add_entity_sphere(None, "probe", [4.0, 2.0, 0.0], 1.0, 0.5, true).unwrap();
        w.clear_scene_bodies();
        assert_eq!(
            w.body_count(),
            1,
            "entity-bound bodies must be cleared by a scene rebuild; only the unbound one stays"
        );
    }

    #[test]
    fn character_sweep_handles_long_step_without_tunneling_and_respects_none_ignore() {
        let mut w = ParryPhysicsWorld::default();
        w.add_ground_plane([0.0, 1.0, 0.0], 0.0).unwrap();
        w.add_entity_box(None, "thin_wall", [5.0, 1.5, 0.0], [0.2, 2.0, 5.0], 0.0, true)
            .unwrap();
        // 100 m single-tick step (> 256 * 0.10m cap) with ignore_entity = None
        let (pos, _, hits) =
            w.resolve_character_sweep([0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [0.35, 0.9, 0.35], None);
        assert!(pos[0] < 4.9, "100m single-tick step tunneled through thin wall: x={}", pos[0]);
        assert!(!hits.is_empty(), "expected wall contact hit");
    }
}
