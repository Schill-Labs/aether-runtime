//! Sector save/load and class-specific navigation over the existing multilayer voxel bake.

use super::recast3d::{bake_area_tile, NavMesh3D, NavPoly3D, NavTile3D, OffMeshLink, RecastConfig};
use crate::world_partition::CellCoord;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Ground,
    ShallowWater,
    NoGo,
}

impl Area {
    fn voxel(self) -> u8 {
        match self {
            Self::Ground => 1,
            Self::ShallowWater => 2,
            Self::NoGo => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentClass {
    pub radius: f32,
    pub height: f32,
    pub climb: f32,
    pub slope_degrees: f32,
    pub leap_distance: f32,
    pub shallow_water_cost: f32,
}

impl AgentClass {
    pub fn is_valid(self) -> bool {
        self.radius.is_finite()
            && self.radius > 0.0
            && self.height.is_finite()
            && self.height > 0.0
            && self.climb.is_finite()
            && self.climb >= 0.0
            && (0.0..90.0).contains(&self.slope_degrees)
            && self.leap_distance.is_finite()
            && self.leap_distance >= 0.0
            && self.shallow_water_cost.is_finite()
            && self.shallow_water_cost >= 1.0
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Surface {
    pub vertices: [[f32; 3]; 3],
    pub area: Area,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Leap,
    Drop,
    Door,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct TraversalLink {
    pub id: u64,
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub kind: LinkKind,
    pub bidirectional: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SectorGeometry {
    /// Include neighboring geometry within max class radius plus two voxels of each seam.
    pub surfaces: Vec<Surface>,
    /// Declare each link once, in its source sector.
    pub links: Vec<TraversalLink>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathStep {
    Walk(Vec3),
    Traverse {
        kind: LinkKind,
        start: Vec3,
        end: Vec3,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SectorGrid {
    pub origin: [f32; 3],
    pub cell_size: f32,
    pub cell_height: f32,
    pub cells_per_sector: usize,
}

impl SectorGrid {
    pub fn width(self) -> f32 {
        self.cell_size * self.cells_per_sector as f32
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StructureBounds {
    pub min: Vec3,
    pub max: Vec3,
}

#[derive(Clone, Copy, Debug)]
pub enum CarveEvent {
    Placed { id: u64, bounds: StructureBounds },
    Removed { id: u64 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct BakedPoly {
    area: u8,
    vertices: [[f32; 3]; 4],
}

/// Versioned JSON tile. Includes source geometry so loaded tiles can be carved.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SectorTile {
    version: u32,
    sector: CellCoord,
    grid: SectorGrid,
    classes: Vec<AgentClass>,
    geometry: SectorGeometry,
    baked: Vec<Vec<BakedPoly>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileError {
    InvalidGrid,
    InvalidGeometry,
    InvalidTile,
    DuplicateLink,
}

pub struct SectorNav {
    grid: SectorGrid,
    classes: Vec<AgentClass>,
    meshes: Vec<NavMesh3D>,
    tiles: BTreeMap<CellCoord, SectorTile>,
    carved: BTreeMap<CellCoord, Vec<Vec<BakedPoly>>>,
    obstacles: BTreeMap<u64, StructureBounds>,
    closed_doors: BTreeSet<u64>,
    links: BTreeMap<u64, TraversalLink>,
    revision: u64,
}

impl SectorNav {
    pub fn new(grid: SectorGrid, classes: Vec<AgentClass>) -> Result<Self, TileError> {
        if !Vec3::from_array(grid.origin).is_finite()
            || !(0.05..=16.0).contains(&grid.cell_size)
            || !(0.02..=16.0).contains(&grid.cell_height)
            || !(4..=512).contains(&grid.cells_per_sector)
            || classes.is_empty()
            || classes.iter().any(|class| {
                !class.is_valid()
                    || class.radius / grid.cell_size > 128.0
                    || class.height / grid.cell_height > 16_384.0
                    || class.climb / grid.cell_height > 16_384.0
            })
        {
            return Err(TileError::InvalidGrid);
        }
        let meshes = classes
            .iter()
            .map(|class| {
                NavMesh3D::streamed(
                    RecastConfig {
                        bounds_min: Vec3::from_array(grid.origin),
                        cell_size: grid.cell_size,
                        cell_height: grid.cell_height,
                        tile_size: grid.cells_per_sector,
                        agent_radius: class.radius,
                        agent_height: class.height,
                        agent_climb: class.climb,
                        max_slope_deg: class.slope_degrees,
                        ..RecastConfig::default()
                    },
                    class.leap_distance,
                )
            })
            .collect();
        Ok(Self {
            grid,
            classes,
            meshes,
            tiles: BTreeMap::new(),
            carved: BTreeMap::new(),
            obstacles: BTreeMap::new(),
            closed_doors: BTreeSet::new(),
            links: BTreeMap::new(),
            revision: 0,
        })
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn class(&self, index: usize) -> Option<AgentClass> {
        self.classes.get(index).copied()
    }

    /// Build immutable sector data. Runtime obstacles are overlaid when the tile is loaded.
    pub fn build_tile(
        &self,
        sector: CellCoord,
        geometry: SectorGeometry,
    ) -> Result<SectorTile, TileError> {
        self.validate_geometry(&geometry)?;
        let baked = self.bake(sector, &geometry, &[]);
        Ok(SectorTile {
            version: 1,
            sector,
            grid: self.grid,
            classes: self.classes.clone(),
            geometry,
            baked,
        })
    }

    pub fn load_tile(&mut self, tile: SectorTile) -> Result<(), TileError> {
        if tile.version != 1
            || tile.grid != self.grid
            || tile.classes != self.classes
            || tile.baked.len() != self.classes.len()
        {
            return Err(TileError::InvalidTile);
        }
        self.validate_geometry(&tile.geometry)?;
        let origin = Vec3::from_array(self.grid.origin);
        let width = self.grid.width();
        let x = origin.x + width * tile.sector.x as f32;
        let z = origin.z + width * tile.sector.z as f32;
        let y_max = origin.y + self.grid.cell_height * f32::from(u16::MAX);
        if tile.baked.iter().flatten().any(|poly| {
            !matches!(poly.area, 1 | 2)
                || poly.vertices.iter().any(|v| {
                    !Vec3::from_array(*v).is_finite()
                        || v[0] < x - 0.01
                        || v[0] > x + width + 0.01
                        || v[2] < z - 0.01
                        || v[2] > z + width + 0.01
                        || !(origin.y..=y_max).contains(&v[1])
                })
                || poly.vertices[0][0] >= poly.vertices[2][0]
                || poly.vertices[0][2] >= poly.vertices[2][2]
        }) {
            return Err(TileError::InvalidTile);
        }
        let mut ids = BTreeSet::new();
        for link in self
            .tiles
            .iter()
            .filter(|(coord, _)| **coord != tile.sector)
            .flat_map(|(_, tile)| &tile.geometry.links)
            .chain(&tile.geometry.links)
        {
            if !ids.insert(link.id) {
                return Err(TileError::DuplicateLink);
            }
        }
        let sector = tile.sector;
        self.tiles.insert(sector, tile);
        self.refresh_carve(sector);
        self.stitch();
        Ok(())
    }

    pub fn unload_tile(&mut self, sector: CellCoord) -> bool {
        if self.tiles.remove(&sector).is_none() {
            return false;
        }
        self.carved.remove(&sector);
        self.stitch();
        true
    }

    /// Change connectivity of a door link. Buildings may also carve the door slab separately.
    pub fn set_door_open(&mut self, id: u64, open: bool) {
        let changed = if open {
            self.closed_doors.remove(&id)
        } else {
            self.closed_doors.insert(id)
        };
        if changed {
            self.stitch();
        }
    }

    /// Insert, move, or remove a world structure. Returns the count of dirty sectors rebuilt.
    pub fn carve(&mut self, event: CarveEvent) -> Result<usize, TileError> {
        let (previous, current) = match event {
            CarveEvent::Placed { id, bounds } => {
                if !bounds.min.is_finite()
                    || !bounds.max.is_finite()
                    || !bounds.min.cmplt(bounds.max).all()
                {
                    return Err(TileError::InvalidGeometry);
                }
                (self.obstacles.insert(id, bounds), Some(bounds))
            }
            CarveEvent::Removed { id } => (self.obstacles.remove(&id), None),
        };
        let dirty: Vec<_> = self
            .tiles
            .keys()
            .copied()
            .filter(|&sector| {
                previous
                    .into_iter()
                    .chain(current)
                    .any(|bounds| self.overlaps(sector, bounds))
            })
            .collect();
        for &sector in &dirty {
            self.refresh_carve(sector);
        }
        if !dirty.is_empty() {
            self.stitch();
        }
        Ok(dirty.len())
    }

    pub fn path(&self, class: usize, start: Vec3, goal: Vec3) -> Option<Vec<PathStep>> {
        let mesh = self.meshes.get(class)?;
        if !start.is_finite() || !goal.is_finite() {
            return None;
        }
        let extents = Vec3::new(
            self.grid.cell_size * 3.0,
            self.grid.cell_height * 3.0,
            self.grid.cell_size * 3.0,
        );
        let route = mesh.trace_path(
            start,
            goal,
            extents,
            [1.0, 1.0, self.classes[class].shallow_water_cost],
        )?;
        let mut path = vec![PathStep::Walk(route.start)];
        let mut from = route.start;
        for (index, (edge, id)) in route.links.iter().enumerate() {
            if let Some(id) = id {
                path.push(PathStep::Traverse {
                    kind: self.links[id].kind,
                    start: edge.portal_a,
                    end: edge.portal_b,
                });
                from = edge.portal_b;
            } else {
                let goal = route.links[index + 1..]
                    .iter()
                    .find(|(_, id)| id.is_some())
                    .map_or(route.end, |(edge, _)| edge.portal_a);
                let portal = edge.portal_b - edge.portal_a;
                let line = goal - from;
                let determinant = line.x * portal.z - line.z * portal.x;
                let fraction = if determinant.abs() > 1e-5 {
                    let offset = from - edge.portal_a;
                    ((line.x * offset.z - line.z * offset.x) / determinant).clamp(0.12, 0.88)
                } else {
                    0.5
                };
                from = edge.portal_a.lerp(edge.portal_b, fraction);
                path.push(PathStep::Walk(from));
            }
        }
        path.push(PathStep::Walk(route.end));
        Some(path)
    }

    /// Sample an already-eroded navigation surface at a mover's XZ position.
    pub fn surface(&self, class: usize, point: Vec3, vertical: f32) -> Option<Vec3> {
        let mesh = self.meshes.get(class)?;
        mesh.nearest_poly(point, Vec3::new(0.0001, vertical, 0.0001))
            .map(|(_, p)| p)
    }

    /// Authored doors provide their own walkable surface between mesh endpoints.
    /// Reject a crossing if a runtime structure intersects the capsule sweep.
    pub fn door_clear(&self, class: usize, from: Vec3, to: Vec3) -> bool {
        self.class(class).is_some_and(|profile| {
            !self
                .obstacles
                .values()
                .any(|&bounds| blocks_link(bounds, profile, from, to))
        })
    }

    /// Sample a ground move in increments no larger than half a voxel.
    pub fn ground_move(&self, class: usize, from: Vec3, to: Vec3) -> Option<(Vec3, Vec3)> {
        let mesh = self.meshes.get(class)?;
        let profile = self.classes[class];
        let steps = (from.distance(to) / (self.grid.cell_size * 0.5))
            .ceil()
            .max(1.0) as usize;
        let mut contact = (from, Vec3::Y);
        for step in 1..=steps {
            let mut sample = from.lerp(to, step as f32 / steps as f32);
            sample.y = contact.0.y;
            let (id, point) =
                mesh.nearest_poly(sample, Vec3::new(1e-4, profile.climb + 1e-4, 1e-4))?;
            let normal = mesh.poly_normal(id);
            if normal.y < profile.slope_degrees.to_radians().cos() {
                return None;
            }
            contact = (point, normal);
        }
        Some(contact)
    }

    fn validate_geometry(&self, geometry: &SectorGeometry) -> Result<(), TileError> {
        let floor = self.grid.origin[1];
        let ceiling = floor + self.grid.cell_height * f32::from(u16::MAX - 3);
        if geometry
            .surfaces
            .iter()
            .flat_map(|s| s.vertices)
            .any(|v| !Vec3::from_array(v).is_finite() || !(floor..=ceiling).contains(&v[1]))
            || geometry.links.iter().any(|link| {
                let start = Vec3::from_array(link.start);
                let end = Vec3::from_array(link.end);
                !start.is_finite()
                    || !end.is_finite()
                    || !(floor..=ceiling).contains(&start.y)
                    || !(floor..=ceiling).contains(&end.y)
                    || start == end
                    || (link.kind == LinkKind::Drop && (link.bidirectional || end.y >= start.y))
            })
        {
            return Err(TileError::InvalidGeometry);
        }
        Ok(())
    }

    fn bake(
        &self,
        sector: CellCoord,
        geometry: &SectorGeometry,
        obstacles: &[super::DynamicObstacle3D],
    ) -> Vec<Vec<BakedPoly>> {
        self.meshes
            .iter()
            .map(|mesh| {
                let tris = geometry
                    .surfaces
                    .iter()
                    .map(|s| (s.vertices.map(Vec3::from_array), s.area.voxel()));
                bake_area_tile(&mesh.config, (sector.x, sector.z), tris, obstacles, true)
                    .polys
                    .into_iter()
                    .map(|poly| BakedPoly {
                        area: poly.area,
                        vertices: std::array::from_fn(|i| poly.verts[i].to_array()),
                    })
                    .collect()
            })
            .collect()
    }

    fn overlaps(&self, sector: CellCoord, bounds: StructureBounds) -> bool {
        let width = self.grid.width();
        let pad = self
            .classes
            .iter()
            .map(|class| class.radius)
            .fold(0.0, f32::max)
            + 2.0 * self.grid.cell_size;
        let corner = Vec3::from_array(self.grid.origin)
            + Vec3::new(sector.x as f32 * width, 0.0, sector.z as f32 * width);
        bounds.max.x >= corner.x - pad
            && bounds.min.x <= corner.x + width + pad
            && bounds.max.z >= corner.z - pad
            && bounds.min.z <= corner.z + width + pad
    }

    fn refresh_carve(&mut self, sector: CellCoord) {
        let obstacles: Vec<_> = self
            .obstacles
            .iter()
            .filter(|(_, bounds)| self.overlaps(sector, **bounds))
            .map(|(&id, bounds)| super::DynamicObstacle3D::aabb(id, bounds.min, bounds.max))
            .collect();
        if obstacles.is_empty() {
            self.carved.remove(&sector);
        } else {
            let baked = self.bake(sector, &self.tiles[&sector].geometry, &obstacles);
            self.carved.insert(sector, baked);
        }
    }

    fn stitch(&mut self) {
        self.links = self
            .tiles
            .values()
            .flat_map(|tile| &tile.geometry.links)
            .map(|link| (link.id, *link))
            .collect();
        for (index, mesh) in self.meshes.iter_mut().enumerate() {
            let class = self.classes[index];
            let links = self
                .links
                .values()
                .filter_map(|link| {
                    let start = Vec3::from_array(link.start);
                    let end = Vec3::from_array(link.end);
                    match link.kind {
                        LinkKind::Door
                            if self.closed_doors.contains(&link.id)
                                || self
                                    .obstacles
                                    .values()
                                    .any(|bounds| blocks_link(*bounds, class, start, end)) =>
                        {
                            return None
                        }
                        LinkKind::Leap if start.distance(end) > class.leap_distance => return None,
                        _ => {}
                    }
                    Some(OffMeshLink {
                        id: link.id,
                        start,
                        end,
                        bidirectional: link.bidirectional,
                        radius: self.grid.cell_size,
                        area: 1,
                        tag: match link.kind {
                            LinkKind::Leap => "leap",
                            LinkKind::Drop => "drop",
                            LinkKind::Door => "door",
                        }
                        .into(),
                    })
                })
                .collect();
            let tiles = self
                .tiles
                .values()
                .map(|tile| {
                    let key = (tile.sector.x, tile.sector.z);
                    let polys = &self.carved.get(&tile.sector).unwrap_or(&tile.baked)[index];
                    NavTile3D {
                        tile: key,
                        polys: polys
                            .iter()
                            .map(|poly| {
                                let verts = poly.vertices.map(Vec3::from_array);
                                let normal = (verts[2] - verts[0])
                                    .cross(verts[1] - verts[0])
                                    .normalize_or_zero();
                                NavPoly3D {
                                    id: 0,
                                    tile: key,
                                    area: poly.area,
                                    layer: 0,
                                    region: 0,
                                    center: verts.iter().copied().sum::<Vec3>() * 0.25,
                                    normal,
                                    verts: verts.to_vec(),
                                    neighbors: Vec::new(),
                                }
                            })
                            .collect(),
                    }
                })
                .collect();
            mesh.set_streamed_tiles(tiles, links);
        }
        self.revision = self.revision.wrapping_add(1);
    }
}

fn blocks_link(bounds: StructureBounds, class: AgentClass, start: Vec3, end: Vec3) -> bool {
    let min = bounds.min - Vec3::new(class.radius, class.height, class.radius);
    let max = bounds.max + Vec3::new(class.radius, 0.0, class.radius);
    let delta = end - start;
    let mut near = 0.0_f32;
    let mut far = 1.0_f32;
    for axis in 0..3 {
        if delta[axis].abs() < 1e-6 {
            if start[axis] < min[axis] || start[axis] > max[axis] {
                return false;
            }
        } else {
            let low = (min[axis] - start[axis]) / delta[axis];
            let high = (max[axis] - start[axis]) / delta[axis];
            near = near.max(low.min(high));
            far = far.min(low.max(high));
        }
    }
    near <= far
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn grid() -> SectorGrid {
        SectorGrid {
            origin: [0.0, -2.0, 0.0],
            cell_size: 0.25,
            cell_height: 0.25,
            cells_per_sector: 32,
        }
    }

    fn class() -> AgentClass {
        AgentClass {
            radius: 0.25,
            height: 1.0,
            climb: 0.25,
            slope_degrees: 45.0,
            leap_distance: 6.0,
            shallow_water_cost: 8.0,
        }
    }

    fn floor(x0: f32, z0: f32, x1: f32, z1: f32, y: f32, area: Area) -> [Surface; 2] {
        let a = [x0, y, z0];
        let b = [x1, y, z0];
        let c = [x1, y, z1];
        let d = [x0, y, z1];
        [
            Surface {
                vertices: [a, c, b],
                area,
            },
            Surface {
                vertices: [a, d, c],
                area,
            },
        ]
    }

    #[test]
    fn sector_round_trip_stitches_and_unloading_breaks_the_route() {
        let mut nav = SectorNav::new(grid(), vec![class()]).unwrap();
        let terrain = SectorGeometry {
            surfaces: floor(-2.0, -2.0, 18.0, 10.0, 0.0, Area::Ground).into(),
            links: vec![],
        };
        let right = CellCoord { x: 1, z: 0 };
        nav.load_tile(
            nav.build_tile(CellCoord { x: 0, z: 0 }, terrain.clone())
                .unwrap(),
        )
        .unwrap();
        let start = Vec3::new(2.0, 0.25, 4.0);
        let goal = Vec3::new(14.0, 0.25, 4.0);
        assert!(nav.path(0, start, goal).is_none());

        let bytes = serde_json::to_vec(&nav.build_tile(right, terrain).unwrap()).unwrap();
        nav.load_tile(serde_json::from_slice(&bytes).unwrap())
            .unwrap();
        assert_eq!(
            nav.path(0, start, goal).unwrap().last(),
            Some(&PathStep::Walk(goal))
        );
        assert!(nav.unload_tile(right));
        assert!(nav.path(0, start, goal).is_none());
    }

    #[test]
    fn radius_height_and_climb_filter_the_same_geometry_by_class() {
        let mut nav = SectorNav::new(
            grid(),
            vec![
                class(),
                AgentClass {
                    radius: 0.8,
                    ..class()
                },
                AgentClass {
                    height: 1.8,
                    ..class()
                },
                AgentClass {
                    climb: 0.0,
                    ..class()
                },
            ],
        )
        .unwrap();
        let sector = CellCoord { x: 0, z: 0 };
        let mut surfaces = Vec::new();
        surfaces.extend(floor(-2.0, 3.3, 4.0, 4.7, 0.0, Area::Ground));
        surfaces.extend(floor(4.0, 3.3, 10.0, 4.7, 0.25, Area::Ground));
        surfaces.extend(floor(1.0, 3.3, 3.0, 4.7, 1.25, Area::NoGo));
        let tile = nav
            .build_tile(
                sector,
                SectorGeometry {
                    surfaces,
                    links: vec![],
                },
            )
            .unwrap();
        nav.load_tile(tile).unwrap();
        let start = Vec3::new(2.0, 0.25, 4.0);
        let goal = Vec3::new(6.0, 0.5, 4.0);
        assert!(nav.surface(0, start, 0.35).is_some());
        assert!(nav.surface(1, start, 0.35).is_none());
        assert!(nav.surface(2, start, 0.35).is_none());
        assert!(nav.path(0, start, goal).is_some());
        assert!(nav.path(3, start, goal).is_none());
    }

    #[test]
    fn area_cost_changes_route_and_no_go_has_no_surface() {
        let mut nav = SectorNav::new(
            grid(),
            vec![
                class(),
                AgentClass {
                    shallow_water_cost: 1.0,
                    ..class()
                },
            ],
        )
        .unwrap();
        let mut surfaces = Vec::new();
        surfaces.extend(floor(-2.0, -2.0, 3.0, 10.0, 0.0, Area::Ground));
        surfaces.extend(floor(3.0, -2.0, 5.0, 5.5, 0.0, Area::ShallowWater));
        surfaces.extend(floor(3.0, 5.5, 5.0, 10.0, 0.0, Area::Ground));
        surfaces.extend(floor(3.0, 7.0, 5.0, 10.0, 0.0, Area::NoGo));
        surfaces.extend(floor(5.0, -2.0, 10.0, 10.0, 0.0, Area::Ground));
        nav.load_tile(
            nav.build_tile(
                CellCoord { x: 0, z: 0 },
                SectorGeometry {
                    surfaces,
                    links: vec![],
                },
            )
            .unwrap(),
        )
        .unwrap();
        let start = Vec3::new(2.0, 0.25, 2.0);
        let goal = Vec3::new(6.0, 0.25, 2.0);
        let detours = |steps: Vec<PathStep>| {
            steps
                .iter()
                .any(|step| matches!(step, PathStep::Walk(p) if p.z >= 5.5))
        };
        assert!(detours(nav.path(0, start, goal).unwrap()));
        assert!(!detours(nav.path(1, start, goal).unwrap()));
        assert!(nav.surface(0, Vec3::new(4.0, 0.25, 7.75), 0.5).is_none());
    }

    #[test]
    fn leap_range_drop_direction_and_door_state_gate_links() {
        let mut nav = SectorNav::new(
            SectorGrid {
                cells_per_sector: 64,
                ..grid()
            },
            vec![
                class(),
                AgentClass {
                    leap_distance: 5.0,
                    ..class()
                },
            ],
        )
        .unwrap();
        let a = [3.0, 1.25, 4.0];
        let b = [9.0, 1.25, 4.0];
        let c = [13.0, 0.25, 4.0];
        let d = [13.0, 0.25, 9.0];
        let mut surfaces = Vec::new();
        surfaces.extend(floor(0.0, 1.0, 4.0, 7.0, 1.0, Area::Ground));
        surfaces.extend(floor(8.0, 1.0, 10.0, 7.0, 1.0, Area::Ground));
        surfaces.extend(floor(12.0, 1.0, 15.0, 6.0, 0.0, Area::Ground));
        surfaces.extend(floor(12.0, 8.0, 15.0, 11.0, 0.0, Area::Ground));
        let links = vec![
            TraversalLink {
                id: 1,
                start: a,
                end: b,
                kind: LinkKind::Leap,
                bidirectional: true,
            },
            TraversalLink {
                id: 2,
                start: b,
                end: c,
                kind: LinkKind::Drop,
                bidirectional: false,
            },
            TraversalLink {
                id: 3,
                start: c,
                end: d,
                kind: LinkKind::Door,
                bidirectional: true,
            },
        ];
        nav.load_tile(
            nav.build_tile(CellCoord { x: 0, z: 0 }, SectorGeometry { surfaces, links })
                .unwrap(),
        )
        .unwrap();
        let [a, b, c, d] = [a, b, c, d].map(Vec3::from_array);
        assert_eq!(
            nav.path(0, a, b).unwrap()[1],
            PathStep::Traverse {
                kind: LinkKind::Leap,
                start: a,
                end: b
            }
        );
        assert!(nav.path(1, a, b).is_none());
        assert!(nav.path(0, c, b).is_none());
        assert!(nav.path(0, a, d).is_some());
        nav.set_door_open(3, false);
        assert!(nav.path(0, a, d).is_none());
        nav.set_door_open(3, true);
        assert!(nav.path(0, d, c).is_some());
        let slab = StructureBounds {
            min: Vec3::new(12.0, 0.0, 6.8),
            max: Vec3::new(14.0, 2.0, 7.2),
        };
        assert!(nav
            .carve(CarveEvent::Placed {
                id: 9,
                bounds: slab
            })
            .is_ok());
        assert!(nav.path(0, d, c).is_none());
        assert!(nav.carve(CarveEvent::Removed { id: 9 }).is_ok());
        assert!(nav.path(0, d, c).is_some());
    }

    #[test]
    fn moving_and_removing_a_wall_rebuilds_its_old_and_new_seams() {
        let mut nav = SectorNav::new(
            grid(),
            vec![
                class(),
                AgentClass {
                    radius: 0.5,
                    ..class()
                },
            ],
        )
        .unwrap();
        let terrain = SectorGeometry {
            surfaces: floor(-2.0, -2.0, 26.0, 10.0, 0.0, Area::Ground).into(),
            links: vec![],
        };
        for x in 0..=2 {
            nav.load_tile(
                nav.build_tile(CellCoord { x, z: 0 }, terrain.clone())
                    .unwrap(),
            )
            .unwrap();
        }
        let mut wall = StructureBounds {
            min: Vec3::new(7.75, 0.0, 2.0),
            max: Vec3::new(8.25, 2.0, 5.0),
        };
        let old = Vec3::new(8.0, 0.25, 3.0);
        assert!(nav.surface(0, old, 0.5).is_some());
        let time = Instant::now();
        let placed = nav
            .carve(CarveEvent::Placed {
                id: 12,
                bounds: wall,
            })
            .unwrap();
        let elapsed = time.elapsed();
        println!(
            "wall placement across {placed} sectors and two classes: {:.3} ms",
            elapsed.as_secs_f64() * 1000.0
        );
        assert_eq!(placed, 2);
        assert!(elapsed.as_secs_f32() < 1.0);
        assert!(nav.surface(0, old, 0.5).is_none());

        wall.min.x += 8.0;
        wall.max.x += 8.0;
        assert_eq!(
            nav.carve(CarveEvent::Placed {
                id: 12,
                bounds: wall
            }),
            Ok(3)
        );
        assert!(nav.surface(0, old, 0.5).is_some());
        assert!(nav.surface(0, old + Vec3::X * 8.0, 0.5).is_none());
        let time = Instant::now();
        let removed = nav.carve(CarveEvent::Removed { id: 12 }).unwrap();
        println!(
            "wall removal across {removed} sectors and two classes: {:.3} ms",
            time.elapsed().as_secs_f64() * 1000.0
        );
        assert_eq!(removed, 2);
        assert!(nav.surface(0, old + Vec3::X * 8.0, 0.5).is_some());
    }
}
