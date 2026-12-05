//! Data-driven socketed lattice building core with deterministic structural stability,
//! free-placed foundations on slopes, ghost previews, in-place upgrades, repair, demolish,
//! warning-period creaking, and collapse to physics debris + material piles.
//!
//! All dimensions, limits, HP, costs, drop ratios, and timers are read from [`DefRegistry`].
//! Saves store stable string definition IDs, never numeric indices.

use crate::defs::{DefRegistry, ItemStackSpec, LatticeSocketKind};
use crate::inventory::{dedup_container_ids, InventoryStore};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::f32::consts::FRAC_PI_2;
use std::fmt;

/// Edge side of a lattice cell before canonicalization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EdgeSide {
    North,
    East,
    South,
    West,
}

/// Canonical edge axis: North runs along X at cell `z`; West runs along Z at cell `x`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EdgeAxis {
    North,
    West,
}

/// Corner of a lattice cell before canonicalization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CornerSide {
    NorthWest,
    NorthEast,
    SouthWest,
    SouthEast,
}

pub fn canonicalize_edge(cell: [i32; 3], side: EdgeSide) -> ([i32; 3], EdgeAxis) {
    match side {
        EdgeSide::North => (cell, EdgeAxis::North),
        EdgeSide::South => ([cell[0], cell[1], cell[2] + 1], EdgeAxis::North),
        EdgeSide::West => (cell, EdgeAxis::West),
        EdgeSide::East => ([cell[0] + 1, cell[1], cell[2]], EdgeAxis::West),
    }
}

pub fn canonicalize_corner(cell: [i32; 3], side: CornerSide) -> [i32; 3] {
    match side {
        CornerSide::NorthWest => cell,
        CornerSide::NorthEast => [cell[0] + 1, cell[1], cell[2]],
        CornerSide::SouthWest => [cell[0], cell[1], cell[2] + 1],
        CornerSide::SouthEast => [cell[0] + 1, cell[1], cell[2] + 1],
    }
}

/// Canonical lattice socket address. Multiple pieces coexist in the same cell across different sockets.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SocketKey {
    Foundation {
        cluster: u64,
        cell: [i32; 3],
    },
    Face {
        cluster: u64,
        cell: [i32; 3],
    },
    Edge {
        cluster: u64,
        cell: [i32; 3],
        axis: EdgeAxis,
    },
    Corner {
        cluster: u64,
        corner: [i32; 3],
    },
    Opening {
        cluster: u64,
        cell: [i32; 3],
        axis: EdgeAxis,
        slot_kind: String,
    },
    OpeningFace {
        cluster: u64,
        cell: [i32; 3],
    },
    Free {
        id: u64,
    },
}

/// Local grid cluster anchored by a free-placed or origin foundation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuildCluster {
    pub id: u64,
    pub origin: [f32; 3],
    pub yaw_rad: f32,
}

/// Terrain sample supplied for foundation slope, stilt reach, and no-build checks.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TerrainSample {
    #[serde(default)]
    pub ground_y: f32,
    #[serde(default)]
    pub slope_deg: f32,
    #[serde(default)]
    pub is_water: bool,
    #[serde(default)]
    pub in_no_build_zone: bool,
    #[serde(default)]
    pub blocked_by_obstacle: bool,
}

impl Default for TerrainSample {
    fn default() -> Self {
        Self {
            ground_y: 0.0,
            slope_deg: 0.0,
            is_water: false,
            in_no_build_zone: false,
            blocked_by_obstacle: false,
        }
    }
}

/// Placement request for either a snapped lattice socket or a free-placed foundation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaceRequest {
    pub piece_def_id: String,
    pub cluster: u64,
    pub cell: [i32; 3],
    pub edge_side: Option<EdgeSide>,
    pub corner_side: Option<CornerSide>,
    pub rotation_90: u8,
    pub free_world_pos: Option<[f32; 3]>,
    pub free_yaw_deg: f32,
    pub terrain: TerrainSample,
    pub as_ghost: bool,
    #[serde(default)]
    pub actor_level: Option<u32>,
}

impl PlaceRequest {
    pub fn snapped_foundation(piece_def_id: impl Into<String>, cell: [i32; 3]) -> Self {
        Self {
            piece_def_id: piece_def_id.into(),
            cluster: 0,
            cell,
            edge_side: None,
            corner_side: None,
            rotation_90: 0,
            free_world_pos: None,
            free_yaw_deg: 0.0,
            terrain: TerrainSample::default(),
            as_ghost: false,
            actor_level: None,
        }
    }

    pub fn snapped_edge(
        piece_def_id: impl Into<String>,
        cell: [i32; 3],
        side: EdgeSide,
        rotation_90: u8,
    ) -> Self {
        Self {
            piece_def_id: piece_def_id.into(),
            cluster: 0,
            cell,
            edge_side: Some(side),
            corner_side: None,
            rotation_90: rotation_90 & 3,
            free_world_pos: None,
            free_yaw_deg: 0.0,
            terrain: TerrainSample::default(),
            as_ghost: false,
            actor_level: None,
        }
    }

    pub fn snapped_face(piece_def_id: impl Into<String>, cell: [i32; 3], rotation_90: u8) -> Self {
        Self {
            piece_def_id: piece_def_id.into(),
            cluster: 0,
            cell,
            edge_side: None,
            corner_side: None,
            rotation_90: rotation_90 & 3,
            free_world_pos: None,
            free_yaw_deg: 0.0,
            terrain: TerrainSample::default(),
            as_ghost: false,
            actor_level: None,
        }
    }

    pub fn snapped_corner(piece_def_id: impl Into<String>, cell: [i32; 3], side: CornerSide) -> Self {
        Self {
            piece_def_id: piece_def_id.into(),
            cluster: 0,
            cell,
            edge_side: None,
            corner_side: Some(side),
            rotation_90: 0,
            free_world_pos: None,
            free_yaw_deg: 0.0,
            terrain: TerrainSample::default(),
            as_ghost: false,
            actor_level: None,
        }
    }

    pub fn free_foundation(
        piece_def_id: impl Into<String>,
        world_pos: [f32; 3],
        yaw_deg: f32,
        terrain: TerrainSample,
    ) -> Self {
        Self {
            piece_def_id: piece_def_id.into(),
            cluster: 0,
            cell: [0, 0, 0],
            edge_side: None,
            corner_side: None,
            rotation_90: 0,
            free_world_pos: Some(world_pos),
            free_yaw_deg: yaw_deg,
            terrain,
            as_ghost: false,
            actor_level: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PieceState {
    Built,
    Ghost { paid: Vec<ItemStackSpec> },
    Creaking { remaining_s: f32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StabilityInfo {
    pub supported: bool,
    pub vertical_grounded: bool,
    pub storey: u8,
    pub max_storeys: u8,
    pub cantilever_cells: u8,
    pub max_cantilever_cells: u8,
    pub stability_pct: f32,
    pub support_reason: String,
}

impl Default for StabilityInfo {
    fn default() -> Self {
        Self {
            supported: false,
            vertical_grounded: false,
            storey: 0,
            max_storeys: 0,
            cantilever_cells: 0,
            max_cantilever_cells: 0,
            stability_pct: 0.0,
            support_reason: "unsolved".to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuildingPieceInstance {
    pub id: u64,
    pub piece_def_id: String,
    pub socket: SocketKey,
    pub occupied_sockets: Vec<SocketKey>,
    pub rotation_90: u8,
    pub hp: f32,
    pub max_hp: f32,
    pub state: PieceState,
    pub is_open: bool,
    pub world_pos: [f32; 3],
    pub world_yaw_rad: f32,
    pub box_extents_m: [f32; 3],
    pub stability: StabilityInfo,
    /// Exact materials paid when placed/upgraded, so refunds remain accurate even after def renames.
    #[serde(default)]
    pub paid_cost: Vec<ItemStackSpec>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlacedStationInstance {
    pub id: u64,
    pub station_def_id: String,
    pub position: [f32; 3],
    pub yaw_rad: f32,
    pub box_extents_m: [f32; 3],
    pub hp: f32,
    pub max_hp: f32,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DebrisEvent {
    pub piece_id: u64,
    pub piece_def_id: String,
    pub position: [f32; 3],
    pub box_extents_m: [f32; 3],
    pub initial_velocity: [f32; 3],
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlacementReason {
    pub code: String,
    pub message: String,
}

impl PlacementReason {
    fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GhostPreviewResult {
    pub valid: bool,
    pub reasons: Vec<PlacementReason>,
    pub cost: Vec<ItemStackSpec>,
    pub world_pos: [f32; 3],
    pub world_yaw_rad: f32,
    pub box_extents_m: [f32; 3],
    pub projected_stability: Option<StabilityInfo>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DamageOutcome {
    pub piece_id: u64,
    pub remaining_hp: f32,
    pub destroyed: bool,
    pub dropped_pile_id: Option<String>,
    pub newly_creaking_ids: Vec<u64>,
    pub debris: Vec<DebrisEvent>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuildingTickReport {
    pub collapsed_ids: Vec<u64>,
    pub stabilized_ids: Vec<u64>,
    pub dropped_pile_ids: Vec<String>,
    pub debris: Vec<DebrisEvent>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeatherDamageReport {
    pub damaged_pieces: Vec<(u64, f32, f32)>,
    pub destroyed_ids: Vec<u64>,
    pub newly_creaking_ids: Vec<u64>,
    pub dropped_pile_ids: Vec<String>,
    pub debris: Vec<DebrisEvent>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShelterReport {
    pub is_sheltered: bool,
    pub closure_ratio: f32,
    pub closed_faces: u32,
    pub total_faces: u32,
    pub worst_insulation: f32,
    pub min_sound_db: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BuildingError(pub String);

impl fmt::Display for BuildingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BuildingError {}

/// Authoritative lattice building world.
///
/// === INTEGRATION POINT (`ag/oneworld`) ===
/// - Component store: `pieces` (`BTreeMap<u64, BuildingPieceInstance>`) and `stations` (`BTreeMap<u64, PlacedStationInstance>`).
/// - Save/load hooks: [`BuildingWorld::to_save_json`] / [`BuildingWorld::from_save_json`].
/// - Tick hook: [`BuildingWorld::tick`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuildingWorld {
    pub clusters: BTreeMap<u64, BuildCluster>,
    pub pieces: BTreeMap<u64, BuildingPieceInstance>,
    pub stations: BTreeMap<u64, PlacedStationInstance>,
    #[serde(skip)]
    pub socket_index: BTreeMap<SocketKey, u64>,
    pub next_piece_id: u64,
    pub next_cluster_id: u64,
    pub next_station_id: u64,
}

impl Default for BuildingWorld {
    fn default() -> Self {
        Self::new()
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

impl BuildingWorld {
    pub fn new() -> Self {
        let mut clusters = BTreeMap::new();
        clusters.insert(
            0,
            BuildCluster {
                id: 0,
                origin: [0.0, 0.0, 0.0],
                yaw_rad: 0.0,
            },
        );
        Self {
            clusters,
            pieces: BTreeMap::new(),
            stations: BTreeMap::new(),
            socket_index: BTreeMap::new(),
            next_piece_id: 1,
            next_cluster_id: 1,
            next_station_id: 1,
        }
    }

    #[allow(clippy::type_complexity)]
    fn resolve_sockets_and_pose(
        &self,
        req: &PlaceRequest,
        defs: &DefRegistry,
    ) -> Result<(SocketKey, Vec<SocketKey>, [f32; 3], f32, [f32; 3]), PlacementReason> {
        let piece_def = defs
            .building_pieces
            .get(&req.piece_def_id)
            .ok_or_else(|| {
                PlacementReason::new(
                    "unknown_piece_id",
                    format!("unknown building_piece '{}'", req.piece_def_id),
                )
            })?;

        if !req.free_yaw_deg.is_finite()
            || !req.terrain.ground_y.is_finite()
            || !req.terrain.slope_deg.is_finite()
        {
            return Err(PlacementReason::new(
                "non_finite_input",
                "placement yaw and terrain values must be finite",
            ));
        }
        if let Some(wpos) = req.free_world_pos {
            if wpos.iter().any(|v| !v.is_finite()) {
                return Err(PlacementReason::new(
                    "non_finite_input",
                    "free_world_pos must contain finite coordinates",
                ));
            }
        }

        let cell_size = defs.tunable_f32("building.cell_size_m", 2.5);
        let storey_h = defs.tunable_f32("building.storey_height_m", 2.8);
        let fnd_top = 0.35_f32;
        let extents = piece_def.box_extents_m;
        let rot = req.rotation_90 & 3;

        // Free-placed foundation creates a new cluster anchor at world_pos.
        if let Some(wpos) = req.free_world_pos {
            if !piece_def.is_foundation {
                return Err(PlacementReason::new(
                    "free_placement_not_allowed",
                    format!("piece '{}' cannot be free-placed; only foundations free-place", req.piece_def_id),
                ));
            }
            let cid = self.next_cluster_id;
            let sock = SocketKey::Foundation {
                cluster: cid,
                cell: [0, 0, 0],
            };
            let yaw = req.free_yaw_deg.to_radians();
            let center = [wpos[0], wpos[1] + extents[1] * 0.5, wpos[2]];
            return Ok((sock.clone(), vec![sock], center, yaw, extents));
        }

        let cluster = self.clusters.get(&req.cluster).ok_or_else(|| {
            PlacementReason::new(
                "unknown_cluster",
                format!("unknown build cluster {}", req.cluster),
            )
        })?;

        let (primary, occupied, local_pos, local_yaw) = match piece_def.socket {
            LatticeSocketKind::Foundation => {
                let s = SocketKey::Foundation {
                    cluster: req.cluster,
                    cell: req.cell,
                };
                let lp = [
                    (req.cell[0] as f32 + 0.5) * cell_size,
                    req.cell[1] as f32 * storey_h + extents[1] * 0.5,
                    (req.cell[2] as f32 + 0.5) * cell_size,
                ];
                (s.clone(), vec![s], lp, (rot as f32) * FRAC_PI_2)
            }
            LatticeSocketKind::Face => {
                let s = SocketKey::Face {
                    cluster: req.cluster,
                    cell: req.cell,
                };
                let y = if req.cell[1] == 0 {
                    fnd_top + extents[1] * 0.5
                } else {
                    fnd_top + (req.cell[1] as f32) * storey_h + extents[1] * 0.5
                };
                let lp = [
                    (req.cell[0] as f32 + 0.5) * cell_size,
                    y,
                    (req.cell[2] as f32 + 0.5) * cell_size,
                ];
                (s.clone(), vec![s], lp, (rot as f32) * FRAC_PI_2)
            }
            LatticeSocketKind::Edge => {
                let side = req.edge_side.unwrap_or(match rot {
                    0 => EdgeSide::North,
                    1 => EdgeSide::East,
                    2 => EdgeSide::South,
                    _ => EdgeSide::West,
                });
                let (ecell, axis) = canonicalize_edge(req.cell, side);
                let s = SocketKey::Edge {
                    cluster: req.cluster,
                    cell: ecell,
                    axis,
                };
                let mut occ = vec![s.clone()];
                let span_w = piece_def.footprint_cells[0].max(1) as i32;
                for extra in 1..span_w {
                    let next_cell = match axis {
                        EdgeAxis::North => [ecell[0] + extra, ecell[1], ecell[2]],
                        EdgeAxis::West => [ecell[0], ecell[1], ecell[2] + extra],
                    };
                    occ.push(SocketKey::Edge {
                        cluster: req.cluster,
                        cell: next_cell,
                        axis,
                    });
                }
                let base_y = fnd_top + ((ecell[1] - 1).max(0) as f32) * storey_h + extents[1] * 0.5;
                let half_span = (span_w as f32) * 0.5 * cell_size;
                let (lp, lyaw) = match axis {
                    EdgeAxis::North => (
                        [ecell[0] as f32 * cell_size + half_span, base_y, ecell[2] as f32 * cell_size],
                        0.0,
                    ),
                    EdgeAxis::West => (
                        [ecell[0] as f32 * cell_size, base_y, ecell[2] as f32 * cell_size + half_span],
                        FRAC_PI_2,
                    ),
                };
                (s, occ, lp, lyaw)
            }
            LatticeSocketKind::Corner => {
                let side = req.corner_side.unwrap_or(match rot {
                    0 => CornerSide::NorthWest,
                    1 => CornerSide::NorthEast,
                    2 => CornerSide::SouthEast,
                    _ => CornerSide::SouthWest,
                });
                let corner = canonicalize_corner(req.cell, side);
                let s = SocketKey::Corner {
                    cluster: req.cluster,
                    corner,
                };
                let base_y = fnd_top + ((corner[1] - 1).max(0) as f32) * storey_h + extents[1] * 0.5;
                let lp = [
                    corner[0] as f32 * cell_size,
                    base_y,
                    corner[2] as f32 * cell_size,
                ];
                (s.clone(), vec![s], lp, (rot as f32) * FRAC_PI_2)
            }
            LatticeSocketKind::Opening => {
                let side = req.edge_side.unwrap_or(match rot {
                    0 => EdgeSide::North,
                    1 => EdgeSide::East,
                    2 => EdgeSide::South,
                    _ => EdgeSide::West,
                });
                let (ecell, axis) = canonicalize_edge(req.cell, side);
                let s = SocketKey::Opening {
                    cluster: req.cluster,
                    cell: ecell,
                    axis,
                    slot_kind: piece_def.piece_family.clone(),
                };
                let base_y = if piece_def.piece_family.contains("window")
                    || piece_def.piece_family.contains("glass")
                    || piece_def.piece_family.contains("shutter")
                {
                    fnd_top + ((ecell[1] - 1).max(0) as f32) * storey_h + 1.35
                } else {
                    fnd_top + ((ecell[1] - 1).max(0) as f32) * storey_h + extents[1] * 0.5
                };
                let (lp, lyaw) = match axis {
                    EdgeAxis::North => (
                        [(ecell[0] as f32 + 0.5) * cell_size, base_y, ecell[2] as f32 * cell_size],
                        0.0,
                    ),
                    EdgeAxis::West => (
                        [ecell[0] as f32 * cell_size, base_y, (ecell[2] as f32 + 0.5) * cell_size],
                        FRAC_PI_2,
                    ),
                };
                (s.clone(), vec![s], lp, lyaw)
            }
            LatticeSocketKind::OpeningFace => {
                let s = SocketKey::OpeningFace {
                    cluster: req.cluster,
                    cell: req.cell,
                };
                let y = fnd_top + (req.cell[1] as f32) * storey_h + extents[1] * 0.5;
                let lp = [
                    (req.cell[0] as f32 + 0.5) * cell_size,
                    y,
                    (req.cell[2] as f32 + 0.5) * cell_size,
                ];
                (s.clone(), vec![s], lp, (rot as f32) * FRAC_PI_2)
            }
            LatticeSocketKind::Free => {
                let s = SocketKey::Free { id: self.next_piece_id };
                let lp = req.free_world_pos.unwrap_or([
                    (req.cell[0] as f32 + 0.5) * cell_size,
                    req.cell[1] as f32 * storey_h + extents[1] * 0.5,
                    (req.cell[2] as f32 + 0.5) * cell_size,
                ]);
                (s.clone(), vec![s], lp, req.free_yaw_deg.to_radians())
            }
        };

        // Transform local pose by cluster origin + yaw
        let (sin_y, cos_y) = cluster.yaw_rad.sin_cos();
        let wx = cluster.origin[0] + local_pos[0] * cos_y + local_pos[2] * sin_y;
        let wy = cluster.origin[1] + local_pos[1];
        let wz = cluster.origin[2] - local_pos[0] * sin_y + local_pos[2] * cos_y;
        let wyaw = cluster.yaw_rad + local_yaw;

        Ok((primary, occupied, [wx, wy, wz], wyaw, extents))
    }

    /// Pure read-only ghost preview: returns `valid` or the exact reasons placement is invalid.
    pub fn preview(
        &self,
        req: &PlaceRequest,
        inventories: Option<(&InventoryStore, &[String])>,
        defs: &DefRegistry,
    ) -> GhostPreviewResult {
        let mut reasons = Vec::new();
        let Some(piece_def) = defs.building_pieces.get(&req.piece_def_id) else {
            return GhostPreviewResult {
                valid: false,
                reasons: vec![PlacementReason::new(
                    "unknown_piece_id",
                    format!("unknown building_piece '{}'", req.piece_def_id),
                )],
                cost: vec![],
                world_pos: [0.0; 3],
                world_yaw_rad: 0.0,
                box_extents_m: [1.0; 3],
                projected_stability: None,
            };
        };

        let cost = match defs.effective_piece_cost(&req.piece_def_id) {
            Ok(c) => c,
            Err(e) => {
                reasons.push(PlacementReason::new("invalid_definition", e));
                vec![]
            }
        };

        let (primary, occupied, world_pos, world_yaw_rad, box_extents_m) =
            match self.resolve_sockets_and_pose(req, defs) {
                Ok(v) => v,
                Err(r) => {
                    reasons.push(r);
                    return GhostPreviewResult {
                        valid: false,
                        reasons,
                        cost,
                        world_pos: [0.0; 3],
                        world_yaw_rad: 0.0,
                        box_extents_m: piece_def.box_extents_m,
                        projected_stability: None,
                    };
                }
            };

        // 1. No-build zone & obstacle clearance
        if req.terrain.in_no_build_zone {
            reasons.push(PlacementReason::new(
                "no_build_zone",
                "placement is inside a no-build zone",
            ));
        }
        if req.terrain.blocked_by_obstacle {
            reasons.push(PlacementReason::new(
                "blocked_by_obstacle",
                "placement overlaps terrain or world obstacle",
            ));
        }

        // 2. Socket occupancy check
        for sock in &occupied {
            if self.socket_index.contains_key(sock) {
                reasons.push(PlacementReason::new(
                    "socket_occupied",
                    format!("socket {sock:?} is already occupied"),
                ));
            }
        }

        // 3. Foundation terrain slope & stilt reach rules
        if piece_def.is_foundation {
            let max_slope = defs
                .tunable_f32("building.max_foundation_slope_deg", piece_def.max_slope_deg)
                .min(piece_def.max_slope_deg.max(0.0));
            if req.terrain.slope_deg > max_slope + 1e-4 {
                reasons.push(PlacementReason::new(
                    "slope_too_steep",
                    format!(
                        "terrain slope {:.1} deg exceeds max {:.1} deg",
                        req.terrain.slope_deg, max_slope
                    ),
                ));
            }
            let base_y = world_pos[1] - box_extents_m[1] * 0.5;
            let gap = base_y - req.terrain.ground_y;
            if piece_def.stilt_reach_m > 0.0 {
                let max_reach = defs
                    .tunable_f32("building.stilt_max_reach_m", piece_def.stilt_reach_m)
                    .min(piece_def.stilt_reach_m);
                if gap < -1.0 || gap > max_reach + 1e-4 {
                    reasons.push(PlacementReason::new(
                        "stilt_reach_exceeded",
                        format!("stilt height gap {gap:.2} m outside allowed [-1.0, {max_reach:.2}] m"),
                    ));
                }
            } else {
                if req.terrain.is_water {
                    reasons.push(PlacementReason::new(
                        "water_requires_stilt",
                        "standard foundations cannot sit in water; use a stilt foundation",
                    ));
                }
                if gap.abs() > 1.0 + 1e-4 {
                    reasons.push(PlacementReason::new(
                        "foundation_not_grounded",
                        format!("foundation base is {gap:.2} m from terrain (max 1.0 m)"),
                    ));
                }
            }
        }

        // 4. Opening host attachment check
        if let Some(host_fam) = &piece_def.attaches_to_family {
            let host_key = match &primary {
                SocketKey::Opening { cluster, cell, axis, .. } => Some(SocketKey::Edge {
                    cluster: *cluster,
                    cell: *cell,
                    axis: *axis,
                }),
                SocketKey::OpeningFace { cluster, cell } => Some(SocketKey::Face {
                    cluster: *cluster,
                    cell: *cell,
                }),
                _ => None,
            };
            let host_ok = host_key
                .and_then(|hk| self.socket_index.get(&hk))
                .and_then(|pid| self.pieces.get(pid))
                .and_then(|p| defs.building_pieces.get(&p.piece_def_id))
                .is_some_and(|d| d.piece_family == *host_fam);
            if !host_ok {
                reasons.push(PlacementReason::new(
                    "missing_host_piece",
                    format!("'{}' must attach to a '{}' piece", req.piece_def_id, host_fam),
                ));
            }
        }

        // 4b. Tier required_station_id & unlock_level enforcement
        if let Some(tier) = defs.effective_piece_tier(&req.piece_def_id) {
            if let Some(req_station) = &tier.required_station_id {
                let radius = defs.tunable_f32("crafting.storage_radius_m", 18.0);
                let r2 = radius * radius;
                let has_station = self.stations.values().any(|st| {
                    if !st.active || st.station_def_id != *req_station {
                        return false;
                    }
                    let dx = st.position[0] - world_pos[0];
                    let dy = st.position[1] - world_pos[1];
                    let dz = st.position[2] - world_pos[2];
                    dx * dx + dy * dy + dz * dz <= r2 + 1e-4
                });
                if !has_station {
                    reasons.push(PlacementReason::new(
                        "missing_required_station",
                        format!(
                            "tier '{}' requires an active '{}' station within {:.1} m",
                            tier.id, req_station, radius
                        ),
                    ));
                }
            }
            if let Some(lv) = req.actor_level {
                let needed = piece_def.unlock_level.max(tier.unlock_level);
                if lv < needed {
                    reasons.push(PlacementReason::new(
                        "unlock_level_required",
                        format!("piece '{}' requires level {} (actor level {})", req.piece_def_id, needed, lv),
                    ));
                }
            }
        } else if let Some(lv) = req.actor_level {
            if lv < piece_def.unlock_level {
                reasons.push(PlacementReason::new(
                    "unlock_level_required",
                    format!(
                        "piece '{}' requires level {} (actor level {})",
                        req.piece_def_id, piece_def.unlock_level, lv
                    ),
                ));
            }
        }

        // 5. Material cost check (deduplicating container IDs so duplicates are never double-counted)
        if !req.as_ghost {
            if let Some((store, cids)) = inventories {
                let unique_cids = dedup_container_ids(cids);
                for spec in &cost {
                    let avail: u64 = unique_cids
                        .iter()
                        .filter_map(|cid| store.containers.get(cid))
                        .map(|c| c.count_item(&spec.item_id))
                        .sum();
                    if avail < u64::from(spec.count) {
                        reasons.push(PlacementReason::new(
                            "insufficient_materials",
                            format!(
                                "need {}x '{}', have {} across provided inventories",
                                spec.count, spec.item_id, avail
                            ),
                        ));
                    }
                }
            }
        }

        // 6. Trial stability simulation WITHOUT cloning the entire BuildingWorld
        let mut projected_stability = None;
        if !reasons.iter().any(|r| r.code == "socket_occupied" || r.code == "unknown_piece_id") {
            let trial_id = self.next_piece_id;
            let max_hp = defs.effective_piece_max_hp(&req.piece_def_id).unwrap_or(120.0);
            let inst = BuildingPieceInstance {
                id: trial_id,
                piece_def_id: req.piece_def_id.clone(),
                socket: primary.clone(),
                occupied_sockets: occupied.clone(),
                rotation_90: req.rotation_90 & 3,
                hp: max_hp,
                max_hp,
                state: PieceState::Built,
                is_open: false,
                world_pos,
                world_yaw_rad,
                box_extents_m,
                stability: StabilityInfo::default(),
                paid_cost: vec![],
            };
            let stab_map = self.compute_stability_map(Some(&inst), defs);
            let stab = stab_map.get(&trial_id).cloned().unwrap_or_default();
            if !stab.supported {
                let code = if stab.support_reason.starts_with("exceeds_max_storeys") {
                    "exceeds_max_storeys"
                } else if stab.support_reason.starts_with("exceeds_cantilever") {
                    "exceeds_cantilever"
                } else {
                    "no_path_to_foundation"
                };
                reasons.push(PlacementReason::new(code, stab.support_reason.clone()));
            }
            projected_stability = Some(stab);
        }

        GhostPreviewResult {
            valid: reasons.is_empty(),
            reasons,
            cost,
            world_pos,
            world_yaw_rad,
            box_extents_m,
            projected_stability,
        }
    }

    /// Place a building piece (or unpaid ghost), paying materials atomically from `actor_containers`.
    pub fn place(
        &mut self,
        req: &PlaceRequest,
        inventories: &mut InventoryStore,
        actor_containers: &[String],
        defs: &DefRegistry,
    ) -> Result<BuildingPieceInstance, BuildingError> {
        let preview = self.preview(req, Some((inventories, actor_containers)), defs);
        if !preview.valid {
            let msg = preview
                .reasons
                .iter()
                .map(|r| format!("{}: {}", r.code, r.message))
                .collect::<Vec<_>>()
                .join("; ");
            return Err(BuildingError(msg));
        }

        let (primary, occupied, world_pos, world_yaw_rad, box_extents_m) = self
            .resolve_sockets_and_pose(req, defs)
            .map_err(|r| BuildingError(r.message))?;

        if !req.as_ghost && !preview.cost.is_empty() {
            inventories
                .consume_across_containers(actor_containers, &preview.cost)
                .map_err(|e| BuildingError(e.to_string()))?;
        }

        if let Some(wpos) = req.free_world_pos {
            let cid = self.next_cluster_id;
            self.next_cluster_id += 1;
            self.clusters.insert(
                cid,
                BuildCluster {
                    id: cid,
                    origin: wpos,
                    yaw_rad: req.free_yaw_deg.to_radians(),
                },
            );
        }

        let id = self.next_piece_id;
        self.next_piece_id += 1;
        let max_hp = defs
            .effective_piece_max_hp(&req.piece_def_id)
            .map_err(BuildingError)?;
        let state = if req.as_ghost {
            PieceState::Ghost { paid: Vec::new() }
        } else {
            PieceState::Built
        };

        let paid_cost = if req.as_ghost {
            Vec::new()
        } else {
            preview.cost.clone()
        };
        let inst = BuildingPieceInstance {
            id,
            piece_def_id: req.piece_def_id.clone(),
            socket: primary,
            occupied_sockets: occupied.clone(),
            rotation_90: req.rotation_90 & 3,
            hp: max_hp,
            max_hp,
            state,
            is_open: false,
            world_pos,
            world_yaw_rad,
            box_extents_m,
            stability: StabilityInfo::default(),
            paid_cost,
        };
        for sock in &occupied {
            self.socket_index.insert(sock.clone(), id);
        }
        self.pieces.insert(id, inst);
        self.recompute_stability_only(defs);
        Ok(self.pieces[&id].clone())
    }

    /// Feed materials from `actor_containers` into a `Ghost` piece; turns it `Built` when fully paid.
    pub fn feed_ghost(
        &mut self,
        piece_id: u64,
        inventories: &mut InventoryStore,
        actor_containers: &[String],
        defs: &DefRegistry,
    ) -> Result<BuildingPieceInstance, BuildingError> {
        let piece = self
            .pieces
            .get(&piece_id)
            .ok_or_else(|| BuildingError(format!("unknown piece_id {piece_id}")))?
            .clone();
        let PieceState::Ghost { paid } = piece.state else {
            return Err(BuildingError(format!("piece {piece_id} is not a ghost")));
        };
        let total_cost = defs
            .effective_piece_cost(&piece.piece_def_id)
            .map_err(BuildingError)?;

        let mut remaining = Vec::new();
        for spec in &total_cost {
            let already: u32 = paid
                .iter()
                .filter(|p| p.item_id == spec.item_id)
                .map(|p| p.count)
                .sum();
            if spec.count > already {
                remaining.push(ItemStackSpec::new(&spec.item_id, spec.count - already));
            }
        }
        if !remaining.is_empty() {
            inventories
                .consume_across_containers(actor_containers, &remaining)
                .map_err(|e| BuildingError(e.to_string()))?;
        }
        if let Some(p) = self.pieces.get_mut(&piece_id) {
            p.state = PieceState::Built;
            p.paid_cost = total_cost;
        }
        self.recompute_stability_only(defs);
        Ok(self.pieces[&piece_id].clone())
    }

    /// Upgrade a placed piece in place to `target_piece_def_id`: pay new tier cost and refund 100%
    /// of old materials atomically. Preserves HP ratio.
    pub fn upgrade(
        &mut self,
        piece_id: u64,
        target_piece_def_id: &str,
        actor_level: Option<u32>,
        inventories: &mut InventoryStore,
        actor_containers: &[String],
        defs: &DefRegistry,
    ) -> Result<BuildingPieceInstance, BuildingError> {
        let existing = self
            .pieces
            .get(&piece_id)
            .ok_or_else(|| BuildingError(format!("unknown piece_id {piece_id}")))?
            .clone();
        if !matches!(existing.state, PieceState::Built) {
            return Err(BuildingError("only built pieces can be upgraded".into()));
        }
        let old_def = defs
            .building_pieces
            .get(&existing.piece_def_id)
            .ok_or_else(|| BuildingError(format!("unknown piece def '{}'", existing.piece_def_id)))?;
        let new_def = defs
            .building_pieces
            .get(target_piece_def_id)
            .ok_or_else(|| BuildingError(format!("unknown target piece def '{target_piece_def_id}'")))?;
        if old_def.piece_family != new_def.piece_family {
            return Err(BuildingError(format!(
                "cannot upgrade '{}' ({}) to '{}' ({})",
                old_def.id, old_def.piece_family, new_def.id, new_def.piece_family
            )));
        }
        let old_tier_idx = defs
            .effective_piece_tier(&old_def.id)
            .map(|t| t.tier_index)
            .unwrap_or(0);
        let new_tier = defs.effective_piece_tier(&new_def.id);
        let new_tier_idx = new_tier.map(|t| t.tier_index).unwrap_or(0);
        if new_tier_idx <= old_tier_idx {
            return Err(BuildingError(format!(
                "target tier {new_tier_idx} must be higher than current tier {old_tier_idx}"
            )));
        }
        if let Some(tier) = new_tier {
            if let Some(req_station) = &tier.required_station_id {
                let radius = defs.tunable_f32("crafting.storage_radius_m", 18.0);
                let r2 = radius * radius;
                let has_station = self.stations.values().any(|st| {
                    if !st.active || st.station_def_id != *req_station {
                        return false;
                    }
                    let dx = st.position[0] - existing.world_pos[0];
                    let dy = st.position[1] - existing.world_pos[1];
                    let dz = st.position[2] - existing.world_pos[2];
                    dx * dx + dy * dy + dz * dz <= r2 + 1e-4
                });
                if !has_station {
                    return Err(BuildingError(format!(
                        "tier '{}' requires an active '{}' station within {:.1} m",
                        tier.id, req_station, radius
                    )));
                }
            }
            if let Some(lv) = actor_level {
                let needed = new_def.unlock_level.max(tier.unlock_level);
                if lv < needed {
                    return Err(BuildingError(format!(
                        "upgrade '{}' requires level {} (actor level {})",
                        new_def.id, needed, lv
                    )));
                }
            }
        }

        let old_cost = if !existing.paid_cost.is_empty() {
            existing.paid_cost.clone()
        } else {
            defs.effective_piece_cost(&old_def.id).map_err(BuildingError)?
        };
        let new_cost = defs.effective_piece_cost(&new_def.id).map_err(BuildingError)?;
        let new_max_hp = defs.effective_piece_max_hp(&new_def.id).map_err(BuildingError)?;

        // Transactional material swap on staged inventory store:
        // Pay new_cost, refund old_cost (to first actor container or fallback pile so nothing is ever lost).
        let unique_cids = dedup_container_ids(actor_containers);
        let mut staged_inv = inventories.clone();
        staged_inv
            .consume_across_containers(&unique_cids, &new_cost)
            .map_err(|e| BuildingError(e.to_string()))?;
        let refund_target = unique_cids.first().map(String::as_str);
        staged_inv
            .refund_or_pile(refund_target, existing.world_pos, &old_cost, defs)
            .map_err(|e| BuildingError(e.to_string()))?;

        let hp_ratio = if existing.max_hp > 0.0 {
            (existing.hp / existing.max_hp).clamp(0.0, 1.0)
        } else {
            1.0
        };
        *inventories = staged_inv;
        if let Some(p) = self.pieces.get_mut(&piece_id) {
            p.piece_def_id = target_piece_def_id.to_string();
            p.max_hp = new_max_hp;
            p.hp = (new_max_hp * hp_ratio).clamp(1.0, new_max_hp);
            p.box_extents_m = new_def.box_extents_m;
            p.paid_cost = new_cost;
        }
        self.recompute_stability_only(defs);
        Ok(self.pieces[&piece_id].clone())
    }

    fn piece_effective_paid_cost(piece: &BuildingPieceInstance, defs: &DefRegistry) -> Vec<ItemStackSpec> {
        if !piece.paid_cost.is_empty() {
            piece.paid_cost.clone()
        } else {
            defs.effective_piece_cost(&piece.piece_def_id).unwrap_or_default()
        }
    }

    /// Damage a piece transactionally. At 0 HP it breaks, drops `destroy_drop_ratio` into a pile,
    /// emits debris, and transitions any newly unsupported dependents to `Creaking`.
    /// If pile spawning fails, the piece is NOT deleted or mutated.
    pub fn damage(
        &mut self,
        piece_id: u64,
        amount: f32,
        inventories: &mut InventoryStore,
        defs: &DefRegistry,
    ) -> Result<DamageOutcome, BuildingError> {
        if !amount.is_finite() || amount < 0.0 {
            return Err(BuildingError("damage amount must be finite and >= 0".into()));
        }
        let existing = self
            .pieces
            .get(&piece_id)
            .ok_or_else(|| BuildingError(format!("unknown piece_id {piece_id}")))?
            .clone();
        let remaining_hp = (existing.hp - amount).max(0.0);
        if remaining_hp > 0.0 {
            if let Some(p) = self.pieces.get_mut(&piece_id) {
                p.hp = remaining_hp;
            }
            return Ok(DamageOutcome {
                piece_id,
                remaining_hp,
                destroyed: false,
                dropped_pile_id: None,
                newly_creaking_ids: vec![],
                debris: vec![],
            });
        }

        // Stage pile creation BEFORE removing piece so failures never delete the piece!
        let drop_ratio = defs.tunable_f32("building.destroy_drop_ratio", 0.6).clamp(0.0, 1.0);
        let dropped_items = match &existing.state {
            PieceState::Ghost { paid } => scaled_material_drop(paid, drop_ratio),
            _ => scaled_material_drop(&Self::piece_effective_paid_cost(&existing, defs), drop_ratio),
        };
        let mut staged_inv = inventories.clone();
        let dropped_pile_id = staged_inv
            .spawn_pile(existing.world_pos, &dropped_items, defs)
            .map_err(|e| BuildingError(e.to_string()))?;

        // Commit inventory + piece removal atomically
        *inventories = staged_inv;
        let removed = self.remove_piece_internal(piece_id).unwrap();
        let debris = vec![DebrisEvent {
            piece_id: removed.id,
            piece_def_id: removed.piece_def_id,
            position: removed.world_pos,
            box_extents_m: removed.box_extents_m,
            initial_velocity: [0.0, 0.5, 0.0],
            reason: "destroyed_zero_hp".to_string(),
        }];
        let newly_creaking_ids = self.mark_unsupported_as_creaking(defs);

        Ok(DamageOutcome {
            piece_id,
            remaining_hp: 0.0,
            destroyed: true,
            dropped_pile_id,
            newly_creaking_ids,
            debris,
        })
    }

    /// Apply generic hazard damage (sky-exposed hazards + intensity-threshold hazards) in O(N) time.
    pub fn apply_hazard_damage(
        &mut self,
        dt_s: f32,
        active_sky_hazards: &[String],
        hazard_intensities: &BTreeMap<String, f32>,
        inventories: &mut InventoryStore,
        defs: &DefRegistry,
    ) -> Result<WeatherDamageReport, BuildingError> {
        if !dt_s.is_finite() || dt_s < 0.0 {
            return Err(BuildingError("dt_s must be finite and >= 0".into()));
        }
        let dt = dt_s.max(0.0);
        let mut damaged_pieces = Vec::new();
        let mut destroyed_ids = Vec::new();
        let mut newly_creaking_ids = Vec::new();
        let mut dropped_pile_ids = Vec::new();
        let mut debris = Vec::new();

        // Precompute O(N) map of (cluster, x, z) -> highest built Face storey y
        let mut max_face_y: BTreeMap<(u64, i32, i32), i32> = BTreeMap::new();
        for p in self.pieces.values() {
            if !matches!(p.state, PieceState::Built) {
                continue;
            }
            if let SocketKey::Face { cluster, cell } = p.socket {
                max_face_y
                    .entry((cluster, cell[0], cell[2]))
                    .and_modify(|y| *y = (*y).max(cell[1]))
                    .or_insert(cell[1]);
            }
        }

        let ids: Vec<u64> = self.pieces.keys().copied().collect();
        for pid in ids {
            let Some(piece) = self.pieces.get(&pid) else {
                continue;
            };
            if !matches!(piece.state, PieceState::Built) {
                continue;
            }
            let Some(tier) = defs.effective_piece_tier(&piece.piece_def_id) else {
                continue;
            };
            let mut dmg = 0.0_f32;
            if !active_sky_hazards.is_empty() && Self::is_sky_exposed_with_map(piece, &max_face_y) {
                for haz in active_sky_hazards {
                    if let Some(&rate) = tier.sky_hazard_hp_per_s.get(haz) {
                        dmg += rate.max(0.0) * dt;
                    }
                }
            }
            for (haz, &intensity) in hazard_intensities {
                if !intensity.is_finite() {
                    return Err(BuildingError(format!("non-finite intensity for hazard '{haz}'")));
                }
                if let Some(&thresh) = tier.intensity_hazard_thresholds.get(haz) {
                    if intensity > thresh {
                        dmg += ((intensity - thresh) / 10.0) * dt;
                    }
                }
            }
            if dmg > 0.0 {
                let out = self.damage(pid, dmg, inventories, defs)?;
                damaged_pieces.push((pid, dmg, out.remaining_hp));
                if out.destroyed {
                    destroyed_ids.push(pid);
                }
                if let Some(pile) = out.dropped_pile_id {
                    dropped_pile_ids.push(pile);
                }
                newly_creaking_ids.extend(out.newly_creaking_ids);
                debris.extend(out.debris);
            }
        }

        Ok(WeatherDamageReport {
            damaged_pieces,
            destroyed_ids,
            newly_creaking_ids,
            dropped_pile_ids,
            debris,
        })
    }

    /// Repair a damaged piece paying proportional materials (up to `repair_full_cost_ratio`).
    pub fn repair(
        &mut self,
        piece_id: u64,
        hp_to_restore: Option<f32>,
        inventories: &mut InventoryStore,
        actor_containers: &[String],
        defs: &DefRegistry,
    ) -> Result<(f32, Vec<ItemStackSpec>), BuildingError> {
        let piece = self
            .pieces
            .get(&piece_id)
            .ok_or_else(|| BuildingError(format!("unknown piece_id {piece_id}")))?
            .clone();
        let missing = (piece.max_hp - piece.hp).max(0.0);
        if missing <= 1e-4 {
            return Ok((piece.hp, vec![]));
        }
        let restore = hp_to_restore.unwrap_or(missing).clamp(0.0, missing);
        if restore <= 1e-4 {
            return Ok((piece.hp, vec![]));
        }

        let ratio = (restore / piece.max_hp).clamp(0.0, 1.0);
        let full_repair_frac = defs
            .tunable_f32("building.repair_full_cost_ratio", 0.30)
            .clamp(0.0, 1.0);
        let base_cost = Self::piece_effective_paid_cost(&piece, defs);
        let repair_cost: Vec<ItemStackSpec> = base_cost
            .iter()
            .filter_map(|spec| {
                let raw = (spec.count as f64) * (full_repair_frac as f64) * (ratio as f64);
                let qty = raw.ceil() as u32;
                if qty > 0 {
                    Some(ItemStackSpec::new(&spec.item_id, qty))
                } else {
                    None
                }
            })
            .collect();

        if !repair_cost.is_empty() {
            inventories
                .consume_across_containers(actor_containers, &repair_cost)
                .map_err(|e| BuildingError(e.to_string()))?;
        }
        let new_hp = (piece.hp + restore).min(piece.max_hp);
        if let Some(p) = self.pieces.get_mut(&piece_id) {
            p.hp = new_hp;
        }
        Ok((new_hp, repair_cost))
    }

    /// Demolish a piece transactionally: refunds `demolish_refund_ratio` of its stored `paid_cost`
    /// to `refund_container` or a fallback drop pile BEFORE deleting the piece, then marks
    /// unsupported dependents as `Creaking`.
    #[allow(clippy::type_complexity)]
    pub fn remove(
        &mut self,
        piece_id: u64,
        refund_container: Option<&str>,
        inventories: &mut InventoryStore,
        defs: &DefRegistry,
    ) -> Result<(Vec<ItemStackSpec>, Option<String>, Vec<u64>), BuildingError> {
        let existing = self
            .pieces
            .get(&piece_id)
            .ok_or_else(|| BuildingError(format!("unknown piece_id {piece_id}")))?
            .clone();
        let refund_ratio = defs
            .tunable_f32("building.demolish_refund_ratio", 1.0)
            .clamp(0.0, 1.0);
        let refund_items = match &existing.state {
            PieceState::Ghost { paid } => paid.clone(),
            _ => scaled_material_drop(&Self::piece_effective_paid_cost(&existing, defs), refund_ratio),
        };
        let mut staged_inv = inventories.clone();
        let pile_id = staged_inv
            .refund_or_pile(refund_container, existing.world_pos, &refund_items, defs)
            .map_err(|e| BuildingError(e.to_string()))?;

        // Commit inventory + piece deletion atomically
        *inventories = staged_inv;
        let _ = self.remove_piece_internal(piece_id);
        let newly_creaking = self.mark_unsupported_as_creaking(defs);
        Ok((refund_items, pile_id, newly_creaking))
    }

    /// === INTEGRATION POINT (`ag/oneworld` tick hook) ===
    /// Advance creaking collapse timers. Pieces whose support was restored recover to `Built`.
    /// Pieces whose timer expires collapse into physics debris and drop `collapse_drop_ratio` (100%)
    /// of their materials as world piles.
    pub fn tick(
        &mut self,
        dt_s: f32,
        inventories: &mut InventoryStore,
        defs: &DefRegistry,
    ) -> Result<BuildingTickReport, BuildingError> {
        let dt = dt_s.max(0.0);
        let mut collapsed_ids = Vec::new();
        let mut stabilized_ids = Vec::new();
        let mut dropped_pile_ids = Vec::new();
        let mut debris = Vec::new();

        // Check if any creaking piece now has support again.
        let creaking_ids: Vec<u64> = self
            .pieces
            .iter()
            .filter_map(|(&id, p)| matches!(p.state, PieceState::Creaking { .. }).then_some(id))
            .collect();
        if !creaking_ids.is_empty() {
            // Temporarily test support treating creaking pieces as built
            let mut probe = self.clone();
            for &id in &creaking_ids {
                if let Some(p) = probe.pieces.get_mut(&id) {
                    p.state = PieceState::Built;
                }
            }
            probe.recompute_stability_only(defs);
            for &id in &creaking_ids {
                if probe.pieces.get(&id).is_some_and(|p| p.stability.supported) {
                    if let Some(p) = self.pieces.get_mut(&id) {
                        p.state = PieceState::Built;
                        stabilized_ids.push(id);
                    }
                }
            }
            if !stabilized_ids.is_empty() {
                self.recompute_stability_only(defs);
            }
        }

        // Advance timers on remaining creaking pieces.
        let mut to_collapse = Vec::new();
        for (&id, p) in &mut self.pieces {
            if let PieceState::Creaking { remaining_s } = &mut p.state {
                *remaining_s -= dt;
                if *remaining_s <= 1e-5 {
                    to_collapse.push(id);
                }
            }
        }

        let collapse_ratio = defs
            .tunable_f32("building.collapse_drop_ratio", 1.0)
            .clamp(0.0, 1.0);
        for id in to_collapse {
            let Some(existing) = self.pieces.get(&id).cloned() else {
                continue;
            };
            let items = scaled_material_drop(&Self::piece_effective_paid_cost(&existing, defs), collapse_ratio);
            let mut staged_inv = inventories.clone();
            let pile_opt = staged_inv
                .spawn_pile(existing.world_pos, &items, defs)
                .map_err(|e| BuildingError(e.to_string()))?;
            *inventories = staged_inv;
            if let Some(removed) = self.remove_piece_internal(id) {
                collapsed_ids.push(id);
                if let Some(pid) = pile_opt {
                    dropped_pile_ids.push(pid);
                }
                debris.push(DebrisEvent {
                    piece_id: removed.id,
                    piece_def_id: removed.piece_def_id,
                    position: removed.world_pos,
                    box_extents_m: removed.box_extents_m,
                    initial_velocity: [0.0, -1.5, 0.0],
                    reason: "structural_collapse".to_string(),
                });
            }
        }

        if !collapsed_ids.is_empty() {
            let _ = self.mark_unsupported_as_creaking(defs);
        }

        Ok(BuildingTickReport {
            collapsed_ids,
            stabilized_ids,
            dropped_pile_ids,
            debris,
        })
    }

    /// Place a station (e.g. hearth, workbench) checking shelter, floor tier, and ventilation rules,
    /// and optionally consuming its placeable item from `actor_containers`.
    #[allow(clippy::too_many_arguments)]
    pub fn place_station(
        &mut self,
        station_def_id: &str,
        position: [f32; 3],
        yaw_deg: f32,
        consume_item: bool,
        inventories: &mut InventoryStore,
        actor_containers: &[String],
        defs: &DefRegistry,
    ) -> Result<PlacedStationInstance, BuildingError> {
        if position.iter().any(|v| !v.is_finite()) || !yaw_deg.is_finite() {
            return Err(BuildingError(
                "station position and yaw_deg must be finite".into(),
            ));
        }
        let st_def = defs
            .stations
            .get(station_def_id)
            .ok_or_else(|| BuildingError(format!("unknown station '{}'", station_def_id)))?;

        let (shelter, floor_tier, has_vent) = self.evaluate_room_at(position, defs);

        if st_def.needs_shelter && !st_def.outdoors_allowed && !shelter.is_sheltered {
            let threshold = defs.tunable_f32("building.shelter_closure_threshold", 0.75);
            return Err(BuildingError(format!(
                "station '{}' requires shelter (>= {:.0}% closure, currently {:.0}%)",
                station_def_id,
                threshold * 100.0,
                shelter.closure_ratio * 100.0
            )));
        }
        if st_def.min_floor_tier > 0 && floor_tier < st_def.min_floor_tier {
            return Err(BuildingError(format!(
                "station '{}' requires floor tier >= {} (found tier {})",
                station_def_id, st_def.min_floor_tier, floor_tier
            )));
        }
        if st_def.requires_vent && shelter.is_sheltered && !has_vent {
            return Err(BuildingError(format!(
                "station '{}' requires ventilation (doorway, window, or piece tagged 'vent')",
                station_def_id
            )));
        }

        if consume_item {
            if let Some(item_id) = &st_def.item_id {
                inventories
                    .consume_across_containers(actor_containers, &[ItemStackSpec::new(item_id, 1)])
                    .map_err(|e| BuildingError(e.to_string()))?;
            }
        }

        let id = self.next_station_id;
        self.next_station_id += 1;
        let inst = PlacedStationInstance {
            id,
            station_def_id: station_def_id.to_string(),
            position,
            yaw_rad: yaw_deg.to_radians(),
            box_extents_m: st_def.box_extents_m,
            hp: 100.0,
            max_hp: 100.0,
            active: true,
        };
        self.stations.insert(id, inst.clone());
        Ok(inst)
    }

    /// Evaluate room shelter closure around `world_pos` across ANY cluster and ANY storey.
    pub fn shelter_closure_at(&self, world_pos: [f32; 3], defs: &DefRegistry) -> ShelterReport {
        self.evaluate_room_at(world_pos, defs).0
    }

    /// Returns `(ShelterReport, supporting_floor_tier_index, room_has_vent_or_opening)`.
    fn evaluate_room_at(&self, world_pos: [f32; 3], defs: &DefRegistry) -> (ShelterReport, u8, bool) {
        let empty = ShelterReport {
            is_sheltered: false,
            closure_ratio: 0.0,
            closed_faces: 0,
            total_faces: 6,
            worst_insulation: 0.0,
            min_sound_db: 0.0,
        };
        if world_pos.iter().any(|v| !v.is_finite()) {
            return (empty, 0, false);
        }
        let cell_size = defs.tunable_f32("building.cell_size_m", 2.5);
        let storey_h = defs.tunable_f32("building.storey_height_m", 2.8);
        let fnd_top = 0.35_f32;

        // Locate the cluster & (cx, floor_y, cz) whose foundation (y=0) or built face (y>=1)
        // contains `world_pos` in that cluster's local space.
        let mut matched: Option<(u64, i32, i32, i32, u8)> = None;
        for (&cid, cluster) in &self.clusters {
            let dx = world_pos[0] - cluster.origin[0];
            let dy = world_pos[1] - cluster.origin[1];
            let dz = world_pos[2] - cluster.origin[2];
            let (sin_y, cos_y) = cluster.yaw_rad.sin_cos();
            // Inverse of: wx = ox + lx*cos + lz*sin; wz = oz - lx*sin + lz*cos
            let lx = dx * cos_y - dz * sin_y;
            let lz = dx * sin_y + dz * cos_y;
            let cx = (lx / cell_size).floor() as i32;
            let cz = (lz / cell_size).floor() as i32;
            let floor_y = ((dy - fnd_top).max(0.0) / storey_h).floor() as i32;

            let floor_sock = if floor_y <= 0 {
                SocketKey::Foundation {
                    cluster: cid,
                    cell: [cx, 0, cz],
                }
            } else {
                SocketKey::Face {
                    cluster: cid,
                    cell: [cx, floor_y, cz],
                }
            };
            if let Some(&pid) = self.socket_index.get(&floor_sock) {
                if let Some(p) = self.pieces.get(&pid) {
                    if matches!(p.state, PieceState::Built) {
                        let tier_idx = defs
                            .effective_piece_tier(&p.piece_def_id)
                            .map(|t| t.tier_index)
                            .unwrap_or(0);
                        matched = Some((cid, cx, floor_y.max(0), cz, tier_idx));
                        break;
                    }
                }
            }
        }

        let Some((cluster_id, cx, floor_y, cz, floor_tier)) = matched else {
            return (empty, 0, false);
        };
        let wall_y = floor_y + 1;

        let has_floor_cell = |x: i32, z: i32| -> bool {
            let sk = if floor_y == 0 {
                SocketKey::Foundation {
                    cluster: cluster_id,
                    cell: [x, 0, z],
                }
            } else {
                SocketKey::Face {
                    cluster: cluster_id,
                    cell: [x, floor_y, z],
                }
            };
            self.socket_index
                .get(&sk)
                .and_then(|pid| self.pieces.get(pid))
                .is_some_and(|p| matches!(p.state, PieceState::Built))
        };

        let mut room_cells = BTreeSet::new();
        let mut q = VecDeque::new();
        room_cells.insert((cx, cz));
        q.push_back((cx, cz));

        let edge_info = |x: i32, z: i32, side: EdgeSide| -> (bool, Option<f32>, Option<f32>, bool) {
            let (ecell, axis) = canonicalize_edge([x, wall_y, z], side);
            let ek = SocketKey::Edge {
                cluster: cluster_id,
                cell: ecell,
                axis,
            };
            let Some(&pid) = self.socket_index.get(&ek) else {
                return (false, None, None, false);
            };
            let Some(p) = self.pieces.get(&pid) else {
                return (false, None, None, false);
            };
            if !matches!(p.state, PieceState::Built) {
                return (false, None, None, false);
            }
            let Some(def) = defs.building_pieces.get(&p.piece_def_id) else {
                return (false, None, None, false);
            };
            let tier = defs.effective_piece_tier(&p.piece_def_id);
            let ins = tier.map(|t| t.insulation);
            let snd = tier.map(|t| t.sound_attenuation_db);
            let is_vent = def.tags.iter().any(|t| t == "vent" || t == "opening_frame")
                || def.piece_family.contains("doorway")
                || def.piece_family.contains("window");
            if def.seals_shelter {
                return (true, ins, snd, is_vent);
            }
            // Check if an attached opening (closed door or glass pane) seals this doorway/window
            let sealed_by_opening = self.pieces.values().any(|op| {
                if !matches!(op.state, PieceState::Built) || op.is_open {
                    return false;
                }
                matches!(
                    &op.socket,
                    SocketKey::Opening { cluster, cell, axis: a, .. }
                        if *cluster == cluster_id && *cell == ecell && *a == axis
                ) && defs
                    .building_pieces
                    .get(&op.piece_def_id)
                    .is_some_and(|od| od.seals_shelter)
            });
            (sealed_by_opening, ins, snd, is_vent)
        };

        // Expand room across unsealed edges to adjacent floor cells (bounded to 64 cells)
        while let Some((x, z)) = q.pop_front() {
            if room_cells.len() >= 64 {
                break;
            }
            let neighbors = [
                (x, z - 1, EdgeSide::North),
                (x + 1, z, EdgeSide::East),
                (x, z + 1, EdgeSide::South),
                (x - 1, z, EdgeSide::West),
            ];
            for (nx, nz, side) in neighbors {
                if room_cells.contains(&(nx, nz)) {
                    continue;
                }
                let (sealed, _, _, _) = edge_info(x, z, side);
                if !sealed && has_floor_cell(nx, nz) {
                    room_cells.insert((nx, nz));
                    q.push_back((nx, nz));
                }
            }
        }

        let mut closed_faces = 0u32;
        let mut total_faces = 0u32;
        let mut worst_ins = 1.0_f32;
        let mut min_sound = f32::MAX;
        let mut any_tier = false;
        let mut has_vent = false;

        for &(x, z) in &room_cells {
            // Floor
            total_faces += 1;
            closed_faces += 1;
            // Ceiling / Roof overhead at wall_y
            total_faces += 1;
            if let Some(&rpid) = self.socket_index.get(&SocketKey::Face {
                cluster: cluster_id,
                cell: [x, wall_y, z],
            }) {
                if let Some(rp) = self.pieces.get(&rpid) {
                    if matches!(rp.state, PieceState::Built) {
                        if let Some(rdef) = defs.building_pieces.get(&rp.piece_def_id) {
                            if rdef.tags.iter().any(|t| t == "vent") {
                                has_vent = true;
                            }
                            if rdef.seals_shelter {
                                closed_faces += 1;
                                if let Some(t) = defs.effective_piece_tier(&rp.piece_def_id) {
                                    worst_ins = worst_ins.min(t.insulation);
                                    min_sound = min_sound.min(t.sound_attenuation_db);
                                    any_tier = true;
                                }
                            }
                        }
                    }
                }
            }
            // Perimeter walls (only edges not shared with another cell in room_cells)
            let sides = [
                (x, z - 1, EdgeSide::North),
                (x + 1, z, EdgeSide::East),
                (x, z + 1, EdgeSide::South),
                (x - 1, z, EdgeSide::West),
            ];
            for (nx, nz, side) in sides {
                if room_cells.contains(&(nx, nz)) {
                    continue;
                }
                total_faces += 1;
                let (sealed, ins, snd, vent) = edge_info(x, z, side);
                if vent {
                    has_vent = true;
                }
                if sealed {
                    closed_faces += 1;
                    if let Some(i) = ins {
                        worst_ins = worst_ins.min(i);
                        any_tier = true;
                    }
                    if let Some(s) = snd {
                        min_sound = min_sound.min(s);
                    }
                }
            }
        }

        let closure_ratio = if total_faces > 0 {
            closed_faces as f32 / total_faces as f32
        } else {
            0.0
        };
        let threshold = defs.tunable_f32("building.shelter_closure_threshold", 0.75);
        (
            ShelterReport {
                is_sheltered: closure_ratio + 1e-4 >= threshold,
                closure_ratio,
                closed_faces,
                total_faces,
                worst_insulation: if any_tier { worst_ins } else { 0.0 },
                min_sound_db: if any_tier { min_sound } else { 0.0 },
            },
            floor_tier,
            has_vent,
        )
    }

    /// Symmetric O(1) sky-exposure check using the precomputed `(cluster, x, z) -> max_face_y` map.
    /// Edges/openings border two adjacent columns and are shielded if EITHER column has an intact roof
    /// at `y >= cell[1]`. Corners border four columns and are shielded if ANY has a roof at `y >= corner[1]`.
    fn is_sky_exposed_with_map(
        piece: &BuildingPieceInstance,
        max_face_y: &BTreeMap<(u64, i32, i32), i32>,
    ) -> bool {
        let col_has_roof_at_or_above = |cluster: u64, x: i32, z: i32, min_y: i32| -> bool {
            max_face_y
                .get(&(cluster, x, z))
                .is_some_and(|&top_y| top_y >= min_y)
        };
        match &piece.socket {
            SocketKey::Foundation { cluster, cell } => {
                !col_has_roof_at_or_above(*cluster, cell[0], cell[2], 1)
            }
            SocketKey::Face { cluster, cell } | SocketKey::OpeningFace { cluster, cell } => {
                !col_has_roof_at_or_above(*cluster, cell[0], cell[2], cell[1] + 1)
            }
            SocketKey::Edge { cluster, cell, axis }
            | SocketKey::Opening { cluster, cell, axis, .. } => {
                let min_y = cell[1].max(1);
                let (c1, c2) = match axis {
                    EdgeAxis::North => ((cell[0], cell[2]), (cell[0], cell[2] - 1)),
                    EdgeAxis::West => ((cell[0], cell[2]), (cell[0] - 1, cell[2])),
                };
                !(col_has_roof_at_or_above(*cluster, c1.0, c1.1, min_y)
                    || col_has_roof_at_or_above(*cluster, c2.0, c2.1, min_y))
            }
            SocketKey::Corner { cluster, corner } => {
                let min_y = corner[1].max(1);
                ![(0, 0), (-1, 0), (0, -1), (-1, -1)].iter().any(|&(dx, dz)| {
                    col_has_roof_at_or_above(*cluster, corner[0] + dx, corner[2] + dz, min_y)
                })
            }
            SocketKey::Free { .. } => true,
        }
    }

    fn remove_piece_internal(&mut self, piece_id: u64) -> Option<BuildingPieceInstance> {
        let inst = self.pieces.remove(&piece_id)?;
        for sock in &inst.occupied_sockets {
            if self.socket_index.get(sock) == Some(&piece_id) {
                self.socket_index.remove(sock);
            }
        }
        Some(inst)
    }

    fn mark_unsupported_as_creaking(&mut self, defs: &DefRegistry) -> Vec<u64> {
        self.recompute_stability_only(defs);
        let creak_s = defs.tunable_f32("building.creak_warning_s", 3.5);
        let mut newly = Vec::new();
        for (&id, p) in &mut self.pieces {
            if matches!(p.state, PieceState::Built) && !p.stability.supported {
                p.state = PieceState::Creaking { remaining_s: creak_s };
                newly.push(id);
            }
        }
        newly
    }

    /// Two-pass deterministic structural stability solver (grounded vertical columns -> horizontal
    /// cantilever BFS -> cantilevered superstructure, roofs on cantilevered walls, & openings).
    pub fn recompute_stability_only(&mut self, defs: &DefRegistry) {
        let state = self.compute_stability_map(None, defs);
        for (id, info) in state {
            if let Some(p) = self.pieces.get_mut(&id) {
                p.stability = info;
            }
        }
    }

    /// Read-only stability solver supporting an optional trial `extra_piece` without cloning `BuildingWorld`.
    fn compute_stability_map(
        &self,
        extra_piece: Option<&BuildingPieceInstance>,
        defs: &DefRegistry,
    ) -> BTreeMap<u64, StabilityInfo> {
        let get_piece = |id: u64| -> Option<&BuildingPieceInstance> {
            if let Some(ep) = extra_piece {
                if ep.id == id {
                    return Some(ep);
                }
            }
            self.pieces.get(&id)
        };
        let lookup_socket = |sk: &SocketKey| -> Option<u64> {
            if let Some(ep) = extra_piece {
                if ep.occupied_sockets.iter().any(|s| s == sk) {
                    return Some(ep.id);
                }
            }
            self.socket_index.get(sk).copied()
        };
        let is_built = |id: u64| -> bool {
            get_piece(id).is_some_and(|p| matches!(p.state, PieceState::Built))
        };

        let mut all_ids: Vec<u64> = self.pieces.keys().copied().collect();
        if let Some(ep) = extra_piece {
            if !self.pieces.contains_key(&ep.id) {
                all_ids.push(ep.id);
            }
        }

        let mut state: BTreeMap<u64, StabilityInfo> = BTreeMap::new();
        let mut max_y: u8 = 1;
        for &id in &all_ids {
            let p = get_piece(id).unwrap();
            let py = match &p.socket {
                SocketKey::Edge { cell, .. } | SocketKey::Face { cell, .. } => cell[1].clamp(0, 254) as u8,
                SocketKey::Corner { corner, .. } => corner[1].clamp(0, 254) as u8,
                _ => 0,
            };
            max_y = max_y.max(py);
            let tier = defs.effective_piece_tier(&p.piece_def_id);
            state.insert(
                id,
                StabilityInfo {
                    supported: false,
                    vertical_grounded: false,
                    storey: 0,
                    max_storeys: tier.map(|t| t.max_storeys).unwrap_or(8),
                    cantilever_cells: 0,
                    max_cantilever_cells: tier.map(|t| t.cantilever_cells).unwrap_or(6),
                    stability_pct: 0.0,
                    support_reason: "no_path_to_foundation".to_string(),
                },
            );
        }

        // --- Pass 1: Grounded Foundations & Grounded Vertical Columns ---
        for &id in &all_ids {
            let p = get_piece(id).unwrap();
            if !matches!(p.state, PieceState::Built) {
                continue;
            }
            let Some(def) = defs.building_pieces.get(&p.piece_def_id) else {
                continue;
            };
            if def.is_foundation {
                let tier = defs.effective_piece_tier(&p.piece_def_id);
                let ms = tier.map(|t| t.max_storeys).unwrap_or(3);
                let mc = tier.map(|t| t.cantilever_cells).unwrap_or(2);
                state.insert(
                    id,
                    StabilityInfo {
                        supported: true,
                        vertical_grounded: true,
                        storey: 0,
                        max_storeys: ms,
                        cantilever_cells: 0,
                        max_cantilever_cells: mc,
                        stability_pct: 100.0,
                        support_reason: "grounded_foundation".to_string(),
                    },
                );
            }
        }

        // Propagate vertical grounded columns storey by storey dynamically up to `max_y`
        for storey in 1u8..=max_y {
            let sy = i32::from(storey);
            let mut updates: Vec<(u64, StabilityInfo)> = Vec::new();
            for &id in &all_ids {
                let p = get_piece(id).unwrap();
                if !matches!(p.state, PieceState::Built) {
                    continue;
                }
                let Some(def) = defs.building_pieces.get(&p.piece_def_id) else {
                    continue;
                };
                if !def.is_structural_vertical {
                    continue;
                }
                let piece_storey_y = match &p.socket {
                    SocketKey::Edge { cell, .. } => cell[1],
                    SocketKey::Corner { corner, .. } => corner[1],
                    SocketKey::Face { cell, .. } => cell[1],
                    _ => continue,
                };
                if piece_storey_y != sy {
                    continue;
                }

                // Gather grounded vertical supporters directly below this piece.
                let mut best_cap: Option<u8> = None;
                let mut check_supporter = |sup_key: SocketKey| {
                    if let Some(sup_id) = lookup_socket(&sup_key) {
                        if is_built(sup_id) {
                            if let Some(st) = state.get(&sup_id) {
                                if st.vertical_grounded {
                                    best_cap = Some(best_cap.map_or(st.max_storeys, |b| b.max(st.max_storeys)));
                                }
                            }
                        }
                    }
                };

                match &p.socket {
                    SocketKey::Edge { cluster, cell, axis } => {
                        if storey == 1 {
                            for sock in &p.occupied_sockets {
                                if let SocketKey::Edge { cell: ec, axis: ea, .. } = sock {
                                    check_supporter(SocketKey::Foundation {
                                        cluster: *cluster,
                                        cell: [ec[0], 0, ec[2]],
                                    });
                                    let adj = match ea {
                                        EdgeAxis::North => [ec[0], 0, ec[2] - 1],
                                        EdgeAxis::West => [ec[0] - 1, 0, ec[2]],
                                    };
                                    check_supporter(SocketKey::Foundation {
                                        cluster: *cluster,
                                        cell: adj,
                                    });
                                }
                            }
                        } else {
                            check_supporter(SocketKey::Edge {
                                cluster: *cluster,
                                cell: [cell[0], sy - 1, cell[2]],
                                axis: *axis,
                            });
                        }
                    }
                    SocketKey::Corner { cluster, corner } => {
                        if storey == 1 {
                            for (dx, dz) in [(0, 0), (-1, 0), (0, -1), (-1, -1)] {
                                check_supporter(SocketKey::Foundation {
                                    cluster: *cluster,
                                    cell: [corner[0] + dx, 0, corner[2] + dz],
                                });
                            }
                        } else {
                            check_supporter(SocketKey::Corner {
                                cluster: *cluster,
                                corner: [corner[0], sy - 1, corner[2]],
                            });
                        }
                    }
                    SocketKey::Face { cluster, cell } => {
                        if storey == 1 {
                            check_supporter(SocketKey::Foundation {
                                cluster: *cluster,
                                cell: [cell[0], 0, cell[2]],
                            });
                        } else {
                            check_supporter(SocketKey::Face {
                                cluster: *cluster,
                                cell: [cell[0], sy - 1, cell[2]],
                            });
                        }
                    }
                    _ => {}
                }

                if let Some(sup_cap) = best_cap {
                    let tier = defs.effective_piece_tier(&p.piece_def_id);
                    let my_ms = tier.map(|t| t.max_storeys).unwrap_or(3);
                    let my_mc = tier.map(|t| t.cantilever_cells).unwrap_or(2);
                    let eff_ms = sup_cap.min(my_ms);
                    if storey <= eff_ms {
                        updates.push((
                            id,
                            StabilityInfo {
                                supported: true,
                                vertical_grounded: true,
                                storey,
                                max_storeys: eff_ms,
                                cantilever_cells: 0,
                                max_cantilever_cells: my_mc,
                                stability_pct: 100.0,
                                support_reason: format!(
                                    "vertical_column_storey_{storey}_of_{eff_ms}"
                                ),
                            },
                        ));
                    } else {
                        updates.push((
                            id,
                            StabilityInfo {
                                supported: false,
                                vertical_grounded: false,
                                storey,
                                max_storeys: eff_ms,
                                cantilever_cells: 0,
                                max_cantilever_cells: my_mc,
                                stability_pct: 0.0,
                                support_reason: format!(
                                    "exceeds_max_storeys({storey} > {eff_ms})"
                                ),
                            },
                        ));
                    }
                }
            }
            for (id, info) in updates {
                state.insert(id, info);
            }
        }

        // --- Pass 2: Horizontal Span & Cantilever BFS ---
        let mut queue: VecDeque<u64> = VecDeque::new();
        for &id in &all_ids {
            let p = get_piece(id).unwrap();
            if !matches!(p.state, PieceState::Built) {
                continue;
            }
            let Some(def) = defs.building_pieces.get(&p.piece_def_id) else {
                continue;
            };
            if !def.is_horizontal_span {
                continue;
            }
            let tier = defs.effective_piece_tier(&p.piece_def_id);
            let my_ms = tier.map(|t| t.max_storeys).unwrap_or(3);
            let my_mc = tier.map(|t| t.cantilever_cells).unwrap_or(2);

            let (y_storey, best_sup_ms) = match &p.socket {
                SocketKey::Face { cluster, cell } => {
                    let y = cell[1].max(0) as u8;
                    let mut best: Option<u8> = None;
                    let mut check = |sk: SocketKey| {
                        if let Some(sid) = lookup_socket(&sk) {
                            if is_built(sid) {
                                if let Some(st) = state.get(&sid) {
                                    if st.vertical_grounded {
                                        best = Some(best.map_or(st.max_storeys, |b| b.max(st.max_storeys)));
                                    }
                                }
                            }
                        }
                    };
                    if y == 0 {
                        check(SocketKey::Foundation {
                            cluster: *cluster,
                            cell: *cell,
                        });
                    } else {
                        check(SocketKey::Edge { cluster: *cluster, cell: [cell[0], cell[1], cell[2]], axis: EdgeAxis::North });
                        check(SocketKey::Edge { cluster: *cluster, cell: [cell[0], cell[1], cell[2] + 1], axis: EdgeAxis::North });
                        check(SocketKey::Edge { cluster: *cluster, cell: [cell[0], cell[1], cell[2]], axis: EdgeAxis::West });
                        check(SocketKey::Edge { cluster: *cluster, cell: [cell[0] + 1, cell[1], cell[2]], axis: EdgeAxis::West });
                        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                            check(SocketKey::Corner {
                                cluster: *cluster,
                                corner: [cell[0] + dx, cell[1], cell[2] + dz],
                            });
                        }
                    }
                    (y, best)
                }
                SocketKey::Edge { cluster, cell, axis } => {
                    let y = cell[1].max(0) as u8;
                    let mut best: Option<u8> = None;
                    let mut check = |sk: SocketKey| {
                        if let Some(sid) = lookup_socket(&sk) {
                            if is_built(sid) {
                                if let Some(st) = state.get(&sid) {
                                    if st.vertical_grounded {
                                        best = Some(best.map_or(st.max_storeys, |b| b.max(st.max_storeys)));
                                    }
                                }
                            }
                        }
                    };
                    check(SocketKey::Corner { cluster: *cluster, corner: *cell });
                    let end2 = match axis {
                        EdgeAxis::North => [cell[0] + 1, cell[1], cell[2]],
                        EdgeAxis::West => [cell[0], cell[1], cell[2] + 1],
                    };
                    check(SocketKey::Corner { cluster: *cluster, corner: end2 });
                    (y, best)
                }
                _ => continue,
            };

            if let Some(sup_ms) = best_sup_ms {
                let eff_ms = sup_ms.min(my_ms);
                if y_storey <= eff_ms {
                    state.insert(
                        id,
                        StabilityInfo {
                            supported: true,
                            vertical_grounded: false,
                            storey: y_storey,
                            max_storeys: eff_ms,
                            cantilever_cells: 0,
                            max_cantilever_cells: my_mc,
                            stability_pct: 100.0,
                            support_reason: format!("direct_vertical_support_storey_{y_storey}"),
                        },
                    );
                    queue.push_back(id);
                } else {
                    state.insert(
                        id,
                        StabilityInfo {
                            supported: false,
                            vertical_grounded: false,
                            storey: y_storey,
                            max_storeys: eff_ms,
                            cantilever_cells: 0,
                            max_cantilever_cells: my_mc,
                            stability_pct: 0.0,
                            support_reason: format!(
                                "exceeds_max_storeys({y_storey} > {eff_ms})"
                            ),
                        },
                    );
                }
            }
        }

        // Orthogonal cantilever propagation across Face pieces at the same storey
        while let Some(curr_id) = queue.pop_front() {
            let curr_st = state[&curr_id].clone();
            let SocketKey::Face { cluster, cell } = get_piece(curr_id).unwrap().socket else {
                continue;
            };
            let neighbors = [
                [cell[0] + 1, cell[1], cell[2]],
                [cell[0] - 1, cell[1], cell[2]],
                [cell[0], cell[1], cell[2] + 1],
                [cell[0], cell[1], cell[2] - 1],
            ];
            for ncell in neighbors {
                let nkey = SocketKey::Face { cluster, cell: ncell };
                let Some(nid) = lookup_socket(&nkey) else {
                    continue;
                };
                if !is_built(nid) {
                    continue;
                }
                let np = get_piece(nid).unwrap();
                let Some(ndef) = defs.building_pieces.get(&np.piece_def_id) else {
                    continue;
                };
                if !ndef.is_horizontal_span {
                    continue;
                }
                let ntier = defs.effective_piece_tier(&np.piece_def_id);
                let n_ms = ntier.map(|t| t.max_storeys).unwrap_or(3);
                let n_mc = ntier.map(|t| t.cantilever_cells).unwrap_or(2);
                let next_cant = curr_st.cantilever_cells.saturating_add(1);
                let eff_mc = curr_st.max_cantilever_cells.min(n_mc);
                let eff_ms = curr_st.max_storeys.min(n_ms);
                let y = ncell[1].max(0) as u8;

                if y > eff_ms {
                    if !state[&nid].supported {
                        state.get_mut(&nid).unwrap().support_reason =
                            format!("exceeds_max_storeys({y} > {eff_ms})");
                    }
                    continue;
                }
                if next_cant > eff_mc {
                    if !state[&nid].supported {
                        state.get_mut(&nid).unwrap().support_reason =
                            format!("exceeds_cantilever({next_cant} > {eff_mc})");
                    }
                    continue;
                }

                let prev = &state[&nid];
                let improves = !prev.supported
                    || next_cant < prev.cantilever_cells
                    || (next_cant == prev.cantilever_cells && eff_mc > prev.max_cantilever_cells);
                if improves {
                    let pct = (100.0 * (1.0 - (f32::from(next_cant) / f32::from(eff_mc + 1)))).max(10.0);
                    state.insert(
                        nid,
                        StabilityInfo {
                            supported: true,
                            vertical_grounded: false,
                            storey: y,
                            max_storeys: eff_ms,
                            cantilever_cells: next_cant,
                            max_cantilever_cells: eff_mc,
                            stability_pct: pct,
                            support_reason: format!("cantilever_{next_cant}_of_{eff_mc}"),
                        },
                    );
                    queue.push_back(nid);
                }
            }
        }

        // --- Pass 3: Superstructure on cantilevered floors + roofs on cantilevered walls + Openings + Ramps ---
        for _ in 0..16 {
            let mut changed = false;
            for &id in &all_ids {
                if state[&id].supported || !is_built(id) {
                    continue;
                }
                let p = get_piece(id).unwrap();
                let Some(def) = defs.building_pieces.get(&p.piece_def_id) else {
                    continue;
                };
                let tier = defs.effective_piece_tier(&p.piece_def_id);
                let my_ms = tier.map(|t| t.max_storeys).unwrap_or(3);
                let my_mc = tier.map(|t| t.cantilever_cells).unwrap_or(2);

                // Openings inherit host support
                match &p.socket {
                    SocketKey::Opening { cluster, cell, axis, .. } => {
                        let hk = SocketKey::Edge {
                            cluster: *cluster,
                            cell: *cell,
                            axis: *axis,
                        };
                        if let Some(hid) = lookup_socket(&hk) {
                            if state.get(&hid).is_some_and(|s| s.supported) {
                                let mut info = state[&hid].clone();
                                info.support_reason = format!("attached_to_host_{hid}");
                                state.insert(id, info);
                                changed = true;
                                continue;
                            }
                        }
                    }
                    SocketKey::OpeningFace { cluster, cell } => {
                        let hk = SocketKey::Face {
                            cluster: *cluster,
                            cell: *cell,
                        };
                        if let Some(hid) = lookup_socket(&hk) {
                            if state.get(&hid).is_some_and(|s| s.supported) {
                                let mut info = state[&hid].clone();
                                info.support_reason = format!("attached_to_face_{hid}");
                                state.insert(id, info);
                                changed = true;
                                continue;
                            }
                        }
                    }
                    SocketKey::Face { cluster, cell } if def.piece_family == "ramp" && cell[1] == 0 => {
                        let adj = [
                            [cell[0] + 1, 0, cell[2]],
                            [cell[0] - 1, 0, cell[2]],
                            [cell[0], 0, cell[2] + 1],
                            [cell[0], 0, cell[2] - 1],
                        ];
                        if adj.iter().any(|&ac| {
                            lookup_socket(&SocketKey::Foundation { cluster: *cluster, cell: ac })
                                .is_some_and(|fid| state.get(&fid).is_some_and(|s| s.supported))
                        }) {
                            state.insert(
                                id,
                                StabilityInfo {
                                    supported: true,
                                    vertical_grounded: false,
                                    storey: 0,
                                    max_storeys: my_ms,
                                    cantilever_cells: 0,
                                    max_cantilever_cells: my_mc,
                                    stability_pct: 100.0,
                                    support_reason: "ramp_on_foundation".to_string(),
                                },
                            );
                            changed = true;
                            continue;
                        }
                    }
                    _ => {}
                }

                // Roof / Floor (horizontal span Face) supported by supported non-grounded walls/pillars
                // standing on a cantilevered floor (inherits cantilever_cells without resetting it!).
                if def.is_horizontal_span {
                    if let SocketKey::Face { cluster, cell } = p.socket {
                        let y = cell[1].max(0) as u8;
                        if y >= 1 {
                            let supporters = [
                                SocketKey::Edge { cluster, cell: [cell[0], cell[1], cell[2]], axis: EdgeAxis::North },
                                SocketKey::Edge { cluster, cell: [cell[0], cell[1], cell[2] + 1], axis: EdgeAxis::North },
                                SocketKey::Edge { cluster, cell: [cell[0], cell[1], cell[2]], axis: EdgeAxis::West },
                                SocketKey::Edge { cluster, cell: [cell[0] + 1, cell[1], cell[2]], axis: EdgeAxis::West },
                                SocketKey::Corner { cluster, corner: [cell[0], cell[1], cell[2]] },
                                SocketKey::Corner { cluster, corner: [cell[0] + 1, cell[1], cell[2]] },
                                SocketKey::Corner { cluster, corner: [cell[0], cell[1], cell[2] + 1] },
                                SocketKey::Corner { cluster, corner: [cell[0] + 1, cell[1], cell[2] + 1] },
                            ];
                            let mut best_sup: Option<&StabilityInfo> = None;
                            for sk in supporters {
                                if let Some(sid) = lookup_socket(&sk) {
                                    if is_built(sid) {
                                        if let Some(sst) = state.get(&sid) {
                                            if sst.supported {
                                                let better = best_sup.is_none_or(|b| sst.cantilever_cells < b.cantilever_cells);
                                                if better {
                                                    best_sup = Some(sst);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            if let Some(sst) = best_sup {
                                let eff_ms = sst.max_storeys.min(my_ms);
                                let eff_mc = sst.max_cantilever_cells.min(my_mc);
                                if y <= eff_ms && sst.cantilever_cells <= eff_mc {
                                    state.insert(
                                        id,
                                        StabilityInfo {
                                            supported: true,
                                            vertical_grounded: false,
                                            storey: y,
                                            max_storeys: eff_ms,
                                            cantilever_cells: sst.cantilever_cells,
                                            max_cantilever_cells: eff_mc,
                                            stability_pct: sst.stability_pct,
                                            support_reason: format!(
                                                "roof_on_cantilevered_wall_storey_{y}"
                                            ),
                                        },
                                    );
                                    changed = true;
                                    continue;
                                }
                            }
                        }
                    }
                }

                // Non-grounded vertical piece (or railing) standing on a supported cantilevered Face
                // Inherits cantilever distance without resetting it!
                if def.is_structural_vertical || matches!(p.socket, SocketKey::Edge { .. }) {
                    if let SocketKey::Edge { cluster, cell, axis } = p.socket {
                        let y = cell[1].max(0) as u8;
                        if y >= 1 {
                            let adj_faces = match axis {
                                EdgeAxis::North => [[cell[0], cell[1] - 1, cell[2]], [cell[0], cell[1] - 1, cell[2] - 1]],
                                EdgeAxis::West => [[cell[0], cell[1] - 1, cell[2]], [cell[0] - 1, cell[1] - 1, cell[2]]],
                            };
                            for fcell in adj_faces {
                                if let Some(fid) = lookup_socket(&SocketKey::Face { cluster, cell: fcell }) {
                                    let fst = &state[&fid];
                                    if fst.supported {
                                        let eff_ms = fst.max_storeys.min(my_ms);
                                        let eff_mc = fst.max_cantilever_cells.min(my_mc);
                                        if y <= eff_ms && fst.cantilever_cells <= eff_mc {
                                            state.insert(
                                                id,
                                                StabilityInfo {
                                                    supported: true,
                                                    vertical_grounded: false,
                                                    storey: y,
                                                    max_storeys: eff_ms,
                                                    cantilever_cells: fst.cantilever_cells,
                                                    max_cantilever_cells: eff_mc,
                                                    stability_pct: fst.stability_pct,
                                                    support_reason: format!(
                                                        "on_cantilevered_floor_storey_{y}"
                                                    ),
                                                },
                                            );
                                            changed = true;
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    } else if let SocketKey::Corner { cluster, corner } = p.socket {
                        let y = corner[1].max(0) as u8;
                        if y >= 1 {
                            for (dx, dz) in [(0, 0), (-1, 0), (0, -1), (-1, -1)] {
                                let fcell = [corner[0] + dx, corner[1] - 1, corner[2] + dz];
                                if let Some(fid) = lookup_socket(&SocketKey::Face { cluster, cell: fcell }) {
                                    let fst = &state[&fid];
                                    if fst.supported {
                                        let eff_ms = fst.max_storeys.min(my_ms);
                                        let eff_mc = fst.max_cantilever_cells.min(my_mc);
                                        if y <= eff_ms && fst.cantilever_cells <= eff_mc {
                                            state.insert(
                                                id,
                                                StabilityInfo {
                                                    supported: true,
                                                    vertical_grounded: false,
                                                    storey: y,
                                                    max_storeys: eff_ms,
                                                    cantilever_cells: fst.cantilever_cells,
                                                    max_cantilever_cells: eff_mc,
                                                    stability_pct: fst.stability_pct,
                                                    support_reason: format!(
                                                        "pillar_on_cantilevered_floor_storey_{y}"
                                                    ),
                                                },
                                            );
                                            changed = true;
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }

        state
    }

    /// === INTEGRATION POINT (`ag/oneworld` save hook) ===
    pub fn to_save_json(&self) -> Value {
        serde_json::to_value(self).expect("BuildingWorld serializes cleanly")
    }

    /// === INTEGRATION POINT (`ag/oneworld` load hook) ===
    pub fn from_save_json(val: &Value, defs: &DefRegistry) -> Result<Self, String> {
        let mut world: Self =
            serde_json::from_value(val.clone()).map_err(|e| format!("invalid building save data: {e}"))?;
        for (&cid, c) in &world.clusters {
            if c.origin.iter().any(|v| !v.is_finite()) || !c.yaw_rad.is_finite() {
                return Err(format!("cluster {cid} has non-finite transform"));
            }
        }
        for (&pid, p) in &world.pieces {
            if p.world_pos.iter().any(|v| !v.is_finite())
                || !p.world_yaw_rad.is_finite()
                || !p.hp.is_finite()
                || !p.max_hp.is_finite()
                || p.box_extents_m.iter().any(|v| !v.is_finite())
            {
                return Err(format!("piece {pid} has non-finite values"));
            }
        }
        for (&sid, st) in &world.stations {
            if st.position.iter().any(|v| !v.is_finite())
                || !st.yaw_rad.is_finite()
                || !st.hp.is_finite()
                || !st.max_hp.is_finite()
            {
                return Err(format!("station {sid} has non-finite values"));
            }
        }
        // Rebuild socket_index deterministically from pieces
        world.socket_index.clear();
        for (&id, p) in &world.pieces {
            for sock in &p.occupied_sockets {
                world.socket_index.insert(sock.clone(), id);
            }
        }
        world.recompute_stability_only(defs);
        Ok(world)
    }

    pub fn deterministic_hash(&self) -> String {
        let bytes = serde_json::to_vec(self).expect("BuildingWorld serializes cleanly");
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        hex_encode(&hasher.finalize())
    }
}

fn scaled_material_drop(cost: &[ItemStackSpec], ratio: f32) -> Vec<ItemStackSpec> {
    cost.iter()
        .filter_map(|spec| {
            let qty = ((spec.count as f64) * (ratio as f64)).floor() as u32;
            if qty > 0 {
                Some(ItemStackSpec::new(&spec.item_id, qty))
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::ContainerKind;
    use proptest::prelude::*;

    fn stocked_env() -> (DefRegistry, InventoryStore, Vec<String>) {
        let defs = DefRegistry::sample_neutral_pack();
        let mut inv = InventoryStore::new();
        inv.create_container("p1", ContainerKind::Player, [0.0; 3], 128, None, false)
            .unwrap();
        for (item, qty) in [
            ("plank", 400),
            ("stone_block", 400),
            ("iron_bar", 200),
            ("fastener", 600),
            ("sealant", 200),
            ("steel_plate", 200),
            ("glass_sheet", 50),
            ("hinge", 50),
            ("hearth_kit", 5),
        ] {
            inv.insert_items("p1", item, qty, &defs).unwrap();
        }
        (defs, inv, vec!["p1".to_string()])
    }

    #[test]
    fn cantilever_limits_pass_at_exact_limit_and_fail_at_limit_plus_one_for_all_four_tiers() {
        let cases = [(1u8, 1i32), (2, 2), (3, 4), (4, 6)];
        for (tier, max_cant) in cases {
            let (defs, mut inv, actors) = stocked_env();
            let mut b = BuildingWorld::new();
            let fnd = format!("foundation_t{tier}");
            let wall = format!("full_wall_t{tier}");
            let floor = format!("floor_t{tier}");

            b.place(&PlaceRequest::snapped_foundation(&fnd, [0, 0, 0]), &mut inv, &actors, &defs)
                .unwrap();
            b.place(
                &PlaceRequest::snapped_edge(&wall, [0, 1, 0], EdgeSide::North, 0),
                &mut inv,
                &actors,
                &defs,
            )
            .unwrap();
            // Cell 0 floor sits directly on grounded wall -> cantilever 0
            b.place(&PlaceRequest::snapped_face(&floor, [0, 1, 0], 0), &mut inv, &actors, &defs)
                .unwrap();

            // Cantilever cells 1..=max_cant must ALL succeed
            for dx in 1..=max_cant {
                let placed = b
                    .place(&PlaceRequest::snapped_face(&floor, [dx, 1, 0], 0), &mut inv, &actors, &defs)
                    .unwrap_or_else(|e| panic!("tier {tier} cantilever {dx}/{max_cant} must succeed: {e}"));
                assert_eq!(placed.stability.cantilever_cells, dx as u8);
            }

            // Cantilever max_cant + 1 MUST fail!
            let preview = b.preview(
                &PlaceRequest::snapped_face(&floor, [max_cant + 1, 1, 0], 0),
                Some((&inv, &actors)),
                &defs,
            );
            assert!(
                !preview.valid,
                "tier {tier} cantilever {} must fail (limit {max_cant})",
                max_cant + 1
            );
            assert!(
                preview.reasons.iter().any(|r| r.code == "exceeds_cantilever"),
                "expected exceeds_cantilever, got {:?}",
                preview.reasons
            );
        }
    }

    #[test]
    fn max_storey_height_passes_at_exact_limit_and_fails_at_limit_plus_one_for_all_four_tiers() {
        let cases = [(1u8, 3i32), (2, 5), (3, 7), (4, 9)];
        for (tier, max_storeys) in cases {
            let (defs, mut inv, actors) = stocked_env();
            let mut b = BuildingWorld::new();
            let fnd = format!("foundation_t{tier}");
            let wall = format!("full_wall_t{tier}");

            b.place(&PlaceRequest::snapped_foundation(&fnd, [0, 0, 0]), &mut inv, &actors, &defs)
                .unwrap();
            for y in 1..=max_storeys {
                let p = b
                    .place(
                        &PlaceRequest::snapped_edge(&wall, [0, y, 0], EdgeSide::North, 0),
                        &mut inv,
                        &actors,
                        &defs,
                    )
                    .unwrap_or_else(|e| panic!("tier {tier} storey {y}/{max_storeys} must succeed: {e}"));
                assert_eq!(p.stability.storey, y as u8);
            }

            let over = b.preview(
                &PlaceRequest::snapped_edge(&wall, [0, max_storeys + 1, 0], EdgeSide::North, 0),
                Some((&inv, &actors)),
                &defs,
            );
            assert!(!over.valid, "tier {tier} storey {} must fail", max_storeys + 1);
            assert!(
                over.reasons.iter().any(|r| r.code == "exceeds_max_storeys"),
                "expected exceeds_max_storeys, got {:?}",
                over.reasons
            );
        }
    }

    #[test]
    fn mixed_tier_and_pillar_on_cantilever_exploits_are_rejected() {
        let (defs, mut inv, actors) = stocked_env();
        let mut b = BuildingWorld::new();

        // T1 foundation + T1 walls up to storey 3 (T1 max_storeys = 3)
        b.place(&PlaceRequest::snapped_foundation("foundation_t1", [0, 0, 0]), &mut inv, &actors, &defs).unwrap();
        for y in 1..=3 {
            b.place(&PlaceRequest::snapped_edge("full_wall_t1", [0, y, 0], EdgeSide::North, 0), &mut inv, &actors, &defs).unwrap();
        }

        // Attempting a T4 wall at storey 4 on top of T1 walls MUST fail!
        let tall_t4 = b.preview(
            &PlaceRequest::snapped_edge("full_wall_t4", [0, 4, 0], EdgeSide::North, 0),
            Some((&inv, &actors)),
            &defs,
        );
        assert!(!tall_t4.valid);
        assert!(tall_t4.reasons.iter().any(|r| r.code == "exceeds_max_storeys"));

        // Cantilever T1 floor out 1 cell (neutral limit 1), put a pillar on cell 1, then try cell 2 -> pillar must NOT reset cantilever!
        b.place(&PlaceRequest::snapped_face("floor_t1", [0, 1, 0], 0), &mut inv, &actors, &defs).unwrap();
        b.place(&PlaceRequest::snapped_face("floor_t1", [1, 1, 0], 0), &mut inv, &actors, &defs).unwrap();
        b.place(&PlaceRequest::snapped_corner("pillar_t1", [1, 2, 0], CornerSide::NorthWest), &mut inv, &actors, &defs).unwrap();

        let cell2 = b.preview(
            &PlaceRequest::snapped_face("floor_t1", [2, 1, 0], 0),
            Some((&inv, &actors)),
            &defs,
        );
        assert!(!cell2.valid, "pillar on cantilevered floor must not reset cantilever");
    }

    #[test]
    fn free_placed_foundations_enforce_slope_stilt_no_build_and_midair_rules() {
        let (defs, mut inv, actors) = stocked_env();
        let mut b = BuildingWorld::new();

        // Mid-air wall with no foundation -> rejected
        let midair = b.preview(
            &PlaceRequest::snapped_edge("full_wall_t1", [5, 1, 5], EdgeSide::North, 0),
            Some((&inv, &actors)),
            &defs,
        );
        assert!(!midair.valid);
        assert!(midair.reasons.iter().any(|r| r.code == "no_path_to_foundation"));

        // 20 deg slope succeeds (neutral max 22 deg)
        let ok_slope = PlaceRequest::free_foundation(
            "foundation_t1",
            [10.0, 2.0, 10.0],
            35.0,
            TerrainSample { ground_y: 2.0, slope_deg: 20.0, ..Default::default() },
        );
        b.place(&ok_slope, &mut inv, &actors, &defs).unwrap();

        // 23 deg slope fails
        let bad_slope = PlaceRequest::free_foundation(
            "foundation_t1",
            [20.0, 2.0, 10.0],
            0.0,
            TerrainSample { ground_y: 2.0, slope_deg: 23.0, ..Default::default() },
        );
        let prev = b.preview(&bad_slope, Some((&inv, &actors)), &defs);
        assert!(!prev.valid && prev.reasons.iter().any(|r| r.code == "slope_too_steep"));

        // Stilt foundation 3.2m over water succeeds, 4.0m fails (neutral max 3.5m)
        let ok_stilt = PlaceRequest::free_foundation(
            "stilt_foundation_t1",
            [30.0, 3.2, 10.0],
            0.0,
            TerrainSample { ground_y: 0.0, slope_deg: 0.0, is_water: true, ..Default::default() },
        );
        b.place(&ok_stilt, &mut inv, &actors, &defs).unwrap();

        let bad_stilt = PlaceRequest::free_foundation(
            "stilt_foundation_t1",
            [40.0, 4.0, 10.0],
            0.0,
            TerrainSample { ground_y: 0.0, slope_deg: 0.0, is_water: true, ..Default::default() },
        );
        let prev2 = b.preview(&bad_stilt, Some((&inv, &actors)), &defs);
        assert!(!prev2.valid && prev2.reasons.iter().any(|r| r.code == "stilt_reach_exceeded"));
    }

    #[test]
    fn multiple_pieces_coexist_in_cell_and_creak_collapses_into_debris_and_piles() {
        let (defs, mut inv, actors) = stocked_env();
        let mut b = BuildingWorld::new();

        let fnd = b.place(&PlaceRequest::snapped_foundation("foundation_t1", [0, 0, 0]), &mut inv, &actors, &defs).unwrap();
        let w_n = b.place(&PlaceRequest::snapped_edge("full_wall_t1", [0, 1, 0], EdgeSide::North, 0), &mut inv, &actors, &defs).unwrap();
        let _w_e = b.place(&PlaceRequest::snapped_edge("full_wall_t1", [0, 1, 0], EdgeSide::East, 0), &mut inv, &actors, &defs).unwrap();
        let _w_s = b.place(&PlaceRequest::snapped_edge("doorway_t1", [0, 1, 0], EdgeSide::South, 0), &mut inv, &actors, &defs).unwrap();
        let _door = b.place(&PlaceRequest::snapped_edge("door_t1", [0, 1, 0], EdgeSide::South, 0), &mut inv, &actors, &defs).unwrap();
        let _w_w = b.place(&PlaceRequest::snapped_edge("window_frame_t1", [0, 1, 0], EdgeSide::West, 0), &mut inv, &actors, &defs).unwrap();
        let _glass = b.place(&PlaceRequest::snapped_edge("glass_pane", [0, 1, 0], EdgeSide::West, 0), &mut inv, &actors, &defs).unwrap();
        let _roof = b.place(&PlaceRequest::snapped_face("sloped_roof_t1", [0, 1, 0], 0), &mut inv, &actors, &defs).unwrap();

        // 8 pieces in ONE cell, 100% sheltered!
        assert_eq!(b.pieces.len(), 8);
        let shelter = b.shelter_closure_at([1.2, 1.0, 1.2], &defs);
        assert!(shelter.is_sheltered, "closed room must count as shelter: {shelter:?}");

        // Adjacent cell trying to place on shared West edge of [1,1,0] (== East of [0,1,0]) collides!
        let dup = b.preview(
            &PlaceRequest::snapped_edge("full_wall_t1", [1, 1, 0], EdgeSide::West, 0),
            Some((&inv, &actors)),
            &defs,
        );
        assert!(!dup.valid && dup.reasons.iter().any(|r| r.code == "socket_occupied"));

        // Destroy the foundation (120 HP) -> drops 60% (floor(5 * 0.6) = 3 planks), remaining 7 pieces enter 3.5s Creaking!
        let dmg = b.damage(fnd.id, 150.0, &mut inv, &defs).unwrap();
        assert!(dmg.destroyed);
        assert_eq!(dmg.newly_creaking_ids.len(), 7);
        let fnd_pile = dmg.dropped_pile_id.expect("destroyed foundation drops 60% pile");
        assert_eq!(inv.get(&fnd_pile).unwrap().count_item("plank"), 3);

        // Step 3.4s -> still creaking!
        let t1 = b.tick(3.4, &mut inv, &defs).unwrap();
        assert!(t1.collapsed_ids.is_empty());
        assert!(matches!(b.pieces[&w_n.id].state, PieceState::Creaking { .. }));

        // Step 0.2s -> all 7 collapse into debris and drop 100% of materials!
        let t2 = b.tick(0.2, &mut inv, &defs).unwrap();
        assert_eq!(t2.collapsed_ids.len(), 7);
        assert_eq!(t2.debris.len(), 7);
        assert!(b.pieces.is_empty());
    }

    #[test]
    fn upgrade_repair_demolish_and_determinism() {
        let (defs, mut inv, actors) = stocked_env();
        let mut b1 = BuildingWorld::new();
        let mut b2 = BuildingWorld::new();
        let mut inv2 = inv.clone();

        for (b, iv) in [(&mut b1, &mut inv), (&mut b2, &mut inv2)] {
            let f = b.place(&PlaceRequest::snapped_foundation("foundation_t1", [0, 0, 0]), iv, &actors, &defs).unwrap();
            let w = b.place(&PlaceRequest::snapped_edge("full_wall_t1", [0, 1, 0], EdgeSide::North, 0), iv, &actors, &defs).unwrap();
            // Damage wall by 40 HP (120 -> 80) then repair
            b.damage(w.id, 40.0, iv, &defs).unwrap();
            let (new_hp, rep_cost) = b.repair(w.id, None, iv, &actors, &defs).unwrap();
            assert!((new_hp - 120.0).abs() < 1e-4);
            assert!(!rep_cost.is_empty());
            // Upgrade wall T1 -> T2
            let up = b.upgrade(w.id, "full_wall_t2", None, iv, &actors, &defs).unwrap();
            assert_eq!(up.piece_def_id, "full_wall_t2");
            assert!((up.max_hp - 360.0).abs() < 1e-4);
            // Demolish wall -> 100% refund
            let (refunded, _, _) = b.remove(w.id, Some("p1"), iv, &defs).unwrap();
            assert!(!refunded.is_empty());
            let _ = f;
        }

        assert_eq!(b1.deterministic_hash(), b2.deterministic_hash());
        assert_ne!(b1.deterministic_hash(), BuildingWorld::new().deterministic_hash());
        let rt = BuildingWorld::from_save_json(&b1.to_save_json(), &defs).unwrap();
        assert_eq!(rt, b1);
        assert_eq!(inv.deterministic_hash(), inv2.deterministic_hash());
    }

    #[test]
    fn duplicate_container_ids_rejected_in_preview_and_place() {
        let defs = DefRegistry::sample_neutral_pack();
        let mut inv = InventoryStore::new();
        inv.create_container("p1", ContainerKind::Player, [0.0; 3], 8, None, false).unwrap();
        // foundation_t1 costs 5 planks; give only 3
        inv.insert_items("p1", "plank", 3, &defs).unwrap();
        let mut b = BuildingWorld::new();
        let dup_actors = vec!["p1".to_string(), "p1".to_string()];

        let prev = b.preview(
            &PlaceRequest::snapped_foundation("foundation_t1", [0, 0, 0]),
            Some((&inv, &dup_actors)),
            &defs,
        );
        assert!(!prev.valid && prev.reasons.iter().any(|r| r.code == "insufficient_materials"));
        assert!(b
            .place(&PlaceRequest::snapped_foundation("foundation_t1", [0, 0, 0]), &mut inv, &dup_actors, &defs)
            .is_err());
        assert_eq!(inv.get("p1").unwrap().count_item("plank"), 3);
    }

    #[test]
    fn closed_roofed_box_has_symmetric_sky_exposure_zero_wall_damage() {
        let (defs, mut inv, actors) = stocked_env();
        let mut b = BuildingWorld::new();
        b.place(&PlaceRequest::snapped_foundation("foundation_t1", [0, 0, 0]), &mut inv, &actors, &defs).unwrap();
        let w_n = b.place(&PlaceRequest::snapped_edge("full_wall_t1", [0, 1, 0], EdgeSide::North, 0), &mut inv, &actors, &defs).unwrap();
        let w_s = b.place(&PlaceRequest::snapped_edge("full_wall_t1", [0, 1, 0], EdgeSide::South, 0), &mut inv, &actors, &defs).unwrap();
        let w_e = b.place(&PlaceRequest::snapped_edge("full_wall_t1", [0, 1, 0], EdgeSide::East, 0), &mut inv, &actors, &defs).unwrap();
        let w_w = b.place(&PlaceRequest::snapped_edge("full_wall_t1", [0, 1, 0], EdgeSide::West, 0), &mut inv, &actors, &defs).unwrap();
        let roof = b.place(&PlaceRequest::snapped_face("sloped_roof_t1", [0, 1, 0], 0), &mut inv, &actors, &defs).unwrap();

        let rep = b
            .apply_hazard_damage(10.0, &["corrosive".to_string()], &BTreeMap::new(), &mut inv, &defs)
            .unwrap();
        // ONLY the roof is sky-exposed; ALL 4 walls (N, S, E, W) MUST take 0 damage!
        assert_eq!(rep.damaged_pieces.len(), 1);
        assert_eq!(rep.damaged_pieces[0].0, roof.id);
        for wid in [w_n.id, w_s.id, w_e.id, w_w.id] {
            assert!((b.pieces[&wid].hp - b.pieces[&wid].max_hp).abs() < 1e-4);
        }
    }

    #[test]
    fn refund_uses_stored_paid_cost_after_def_rename_and_remove_damage_are_transactional() {
        let (mut defs, mut inv, actors) = stocked_env();
        let mut b = BuildingWorld::new();
        let f = b.place(&PlaceRequest::snapped_foundation("foundation_t1", [0, 0, 0]), &mut inv, &actors, &defs).unwrap();
        let paid_planks = f.paid_cost.iter().find(|s| s.item_id == "plank").unwrap().count;
        assert!(paid_planks > 0);

        // Simulate hot reload renaming/removing `foundation_t1` from defs while `plank` still exists
        defs.building_pieces.remove("foundation_t1");
        let before_planks = inv.get("p1").unwrap().count_item("plank");
        let (refunded, _, _) = b.remove(f.id, Some("p1"), &mut inv, &defs).unwrap();
        assert_eq!(refunded.iter().find(|s| s.item_id == "plank").unwrap().count, paid_planks);
        assert_eq!(inv.get("p1").unwrap().count_item("plank"), before_planks + u64::from(paid_planks));

        // Transactional check: if item def is missing so pile creation fails, remove & damage must NOT delete piece!
        let (mut defs2, mut inv2, actors2) = stocked_env();
        let mut b2 = BuildingWorld::new();
        let f2 = b2.place(&PlaceRequest::snapped_foundation("foundation_t1", [0, 0, 0]), &mut inv2, &actors2, &defs2).unwrap();
        defs2.items.remove("plank");
        assert!(b2.remove(f2.id, None, &mut inv2, &defs2).is_err());
        assert!(b2.pieces.contains_key(&f2.id), "failed remove must leave piece intact");
        assert!(b2.damage(f2.id, 999.0, &mut inv2, &defs2).is_err());
        assert!(b2.pieces.contains_key(&f2.id), "failed lethal damage must leave piece intact");
        assert!((b2.pieces[&f2.id].hp - f2.max_hp).abs() < 1e-4, "failed lethal damage must not mutate hp");
    }

    #[test]
    fn shelter_works_on_rotated_nonzero_cluster_and_upper_storey() {
        let (defs, mut inv, actors) = stocked_env();
        let mut b = BuildingWorld::new();

        // Free-placed foundation at (30, 0, 20) rotated 45 deg -> cluster 1
        let f = b
            .place(
                &PlaceRequest::free_foundation("foundation_t1", [30.0, 0.0, 20.0], 45.0, TerrainSample::default()),
                &mut inv,
                &actors,
                &defs,
            )
            .unwrap();
        let cid = match f.socket {
            SocketKey::Foundation { cluster, .. } => cluster,
            _ => panic!("expected foundation socket"),
        };
        assert_ne!(cid, 0);

        let mut place_c = |mut req: PlaceRequest| {
            req.cluster = cid;
            b.place(&req, &mut inv, &actors, &defs).unwrap()
        };
        for side in [EdgeSide::North, EdgeSide::South, EdgeSide::East, EdgeSide::West] {
            place_c(PlaceRequest::snapped_edge("full_wall_t1", [0, 1, 0], side, 0));
        }
        place_c(PlaceRequest::snapped_face("floor_t1", [0, 1, 0], 0));
        // Second storey room on top of floor_t1
        for side in [EdgeSide::North, EdgeSide::South, EdgeSide::East, EdgeSide::West] {
            place_c(PlaceRequest::snapped_edge("full_wall_t1", [0, 2, 0], side, 0));
        }
        place_c(PlaceRequest::snapped_face("sloped_roof_t1", [0, 2, 0], 0));

        // Center of cell (0,0) in cluster 1 local space is (1.25, y, 1.25); transform by yaw=45deg
        let (sin_y, cos_y) = 45.0_f32.to_radians().sin_cos();
        let wx = 30.0 + 1.25 * cos_y + 1.25 * sin_y;
        let wz = 20.0 - 1.25 * sin_y + 1.25 * cos_y;
        let s1 = b.shelter_closure_at([wx, 1.0, wz], &defs);
        assert!(s1.is_sheltered, "ground storey on rotated cluster 1 must be sheltered: {s1:?}");
        let s2 = b.shelter_closure_at([wx, 3.8, wz], &defs);
        assert!(s2.is_sheltered, "second storey on rotated cluster 1 must be sheltered: {s2:?}");
    }

    #[test]
    fn enforces_required_station_min_floor_tier_requires_vent_and_unlock_level() {
        let (mut defs, mut inv, actors) = stocked_env();
        // Require workbench_t1 for tier_2
        defs.building_tiers.get_mut("tier_2").unwrap().required_station_id = Some("workbench_t1".into());
        let mut b = BuildingWorld::new();

        // Tier 2 foundation without workbench_t1 must fail
        let p_no_st = b.preview(
            &PlaceRequest::snapped_foundation("foundation_t2", [0, 0, 0]),
            Some((&inv, &actors)),
            &defs,
        );
        assert!(!p_no_st.valid && p_no_st.reasons.iter().any(|r| r.code == "missing_required_station"));

        // Unlock level check: tier_2 unlock_level = 3; actor_level = 1 must fail
        let mut req_lv = PlaceRequest::snapped_foundation("foundation_t2", [0, 0, 0]);
        req_lv.actor_level = Some(1);
        let p_lv = b.preview(&req_lv, Some((&inv, &actors)), &defs);
        assert!(!p_lv.valid && p_lv.reasons.iter().any(|r| r.code == "unlock_level_required"));

        // Build closed T1 box with NO doorway/window -> hearth (requires_vent: true) must fail!
        b.place(&PlaceRequest::snapped_foundation("foundation_t1", [0, 0, 0]), &mut inv, &actors, &defs).unwrap();
        let w_s = b.place(&PlaceRequest::snapped_edge("full_wall_t1", [0, 1, 0], EdgeSide::South, 0), &mut inv, &actors, &defs).unwrap();
        for side in [EdgeSide::North, EdgeSide::East, EdgeSide::West] {
            b.place(&PlaceRequest::snapped_edge("full_wall_t1", [0, 1, 0], side, 0), &mut inv, &actors, &defs).unwrap();
        }
        b.place(&PlaceRequest::snapped_face("sloped_roof_t1", [0, 1, 0], 0), &mut inv, &actors, &defs).unwrap();

        let err_vent = b
            .place_station("hearth", [1.25, 0.35, 1.25], 0.0, true, &mut inv, &actors, &defs)
            .expect_err("hearth without vent/opening must fail");
        assert!(err_vent.0.contains("ventilation"));

        // Replace south wall with doorway_t1 + door_t1 -> hearth succeeds, and workbench_t1 unlocks tier_2!
        b.remove(w_s.id, Some("p1"), &mut inv, &defs).unwrap();
        b.place(&PlaceRequest::snapped_edge("doorway_t1", [0, 1, 0], EdgeSide::South, 0), &mut inv, &actors, &defs).unwrap();
        b.place(&PlaceRequest::snapped_edge("door_t1", [0, 1, 0], EdgeSide::South, 0), &mut inv, &actors, &defs).unwrap();
        b.place_station("hearth", [1.25, 0.35, 1.25], 0.0, true, &mut inv, &actors, &defs).unwrap();
        b.place_station("workbench_t1", [1.25, 0.35, 1.25], 0.0, false, &mut inv, &actors, &defs).unwrap();

        let p_ok = b.preview(
            &PlaceRequest::snapped_foundation("foundation_t2", [1, 0, 0]),
            Some((&inv, &actors)),
            &defs,
        );
        assert!(p_ok.valid, "tier_2 with nearby workbench_t1 should succeed: {:?}", p_ok.reasons);

        // min_floor_tier check: station needing tier 2 on tier 1 floor must fail
        defs.stations.get_mut("workbench_t1").unwrap().min_floor_tier = 2;
        let err_tier = b
            .place_station("workbench_t1", [1.25, 0.35, 1.25], 0.0, false, &mut inv, &actors, &defs)
            .expect_err("min_floor_tier 2 on T1 foundation must fail");
        assert!(err_tier.0.contains("floor tier"));
    }

    #[test]
    fn roof_on_wall_standing_on_cantilevered_floor_is_supported() {
        let (defs, mut inv, actors) = stocked_env();
        let mut b = BuildingWorld::new();
        b.place(&PlaceRequest::snapped_foundation("foundation_t2", [0, 0, 0]), &mut inv, &actors, &defs).unwrap();
        b.place(&PlaceRequest::snapped_edge("full_wall_t2", [0, 1, 0], EdgeSide::North, 0), &mut inv, &actors, &defs).unwrap();
        b.place(&PlaceRequest::snapped_face("floor_t2", [0, 1, 0], 0), &mut inv, &actors, &defs).unwrap();
        // Cantilever floor out 1 cell (within T2 limit 2)
        b.place(&PlaceRequest::snapped_face("floor_t2", [1, 1, 0], 0), &mut inv, &actors, &defs).unwrap();
        // Wall standing on cantilevered floor at storey 2
        b.place(&PlaceRequest::snapped_edge("full_wall_t2", [1, 2, 0], EdgeSide::North, 0), &mut inv, &actors, &defs).unwrap();
        // Roof resting on that cantilevered wall at storey 2 MUST be supported!
        let roof = b
            .place(&PlaceRequest::snapped_face("sloped_roof_t2", [1, 2, 0], 0), &mut inv, &actors, &defs)
            .expect("roof on wall on cantilevered floor must be supported");
        assert!(roof.stability.supported);
        assert_eq!(roof.stability.cantilever_cells, 1);
    }

    #[test]
    fn non_finite_building_inputs_are_rejected() {
        let (defs, mut inv, actors) = stocked_env();
        let mut b = BuildingWorld::new();
        let bad = PlaceRequest::free_foundation(
            "foundation_t1",
            [f32::NAN, 0.0, 0.0],
            0.0,
            TerrainSample::default(),
        );
        assert!(b.place(&bad, &mut inv, &actors, &defs).is_err());
        let bad_yaw = PlaceRequest::free_foundation(
            "foundation_t1",
            [0.0, 0.0, 0.0],
            f32::INFINITY,
            TerrainSample::default(),
        );
        assert!(b.place(&bad_yaw, &mut inv, &actors, &defs).is_err());
        assert!(b
            .place_station("hearth", [f32::NAN, 0.0, 0.0], 0.0, false, &mut inv, &actors, &defs)
            .is_err());
    }

    #[derive(Clone, Debug)]
    enum BuildOp {
        PlaceFnd { x: i32, dup_cids: bool },
        PlaceWall { x: i32, side: u8, dup_cids: bool },
        Remove { idx: usize },
        Damage { idx: usize, dmg: f32 },
        Repair { idx: usize },
    }

    fn build_op_strategy() -> impl Strategy<Value = BuildOp> {
        prop_oneof![
            (0i32..3, any::<bool>()).prop_map(|(x, dup_cids)| BuildOp::PlaceFnd { x, dup_cids }),
            (0i32..3, 0u8..4, any::<bool>()).prop_map(|(x, side, dup_cids)| BuildOp::PlaceWall { x, side, dup_cids }),
            (0usize..8).prop_map(|idx| BuildOp::Remove { idx }),
            (0usize..8, 10.0f32..160.0f32).prop_map(|(idx, dmg)| BuildOp::Damage { idx, dmg }),
            (0usize..8).prop_map(|idx| BuildOp::Repair { idx }),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1000))]
        #[test]
        fn random_build_remove_damage_repair_never_creates_items(
            ops in prop::collection::vec(build_op_strategy(), 10..30)
        ) {
            let defs = DefRegistry::sample_neutral_pack();
            let mut inv = InventoryStore::new();
            inv.create_container("p1", ContainerKind::Player, [0.0; 3], 64, None, false).unwrap();
            inv.insert_items("p1", "plank", 100, &defs).unwrap();
            let initial_planks = 100u64;

            let mut b = BuildingWorld::new();
            for op in ops {
                let ids: Vec<u64> = b.pieces.keys().copied().collect();
                match op {
                    BuildOp::PlaceFnd { x, dup_cids } => {
                        let actors = if dup_cids {
                            vec!["p1".to_string(), "p1".to_string()]
                        } else {
                            vec!["p1".to_string()]
                        };
                        let _ = b.place(&PlaceRequest::snapped_foundation("foundation_t1", [x, 0, 0]), &mut inv, &actors, &defs);
                    }
                    BuildOp::PlaceWall { x, side, dup_cids } => {
                        let es = match side {
                            0 => EdgeSide::North,
                            1 => EdgeSide::East,
                            2 => EdgeSide::South,
                            _ => EdgeSide::West,
                        };
                        let actors = if dup_cids {
                            vec!["p1".to_string(), "p1".to_string()]
                        } else {
                            vec!["p1".to_string()]
                        };
                        let _ = b.place(&PlaceRequest::snapped_edge("full_wall_t1", [x, 1, 0], es, 0), &mut inv, &actors, &defs);
                    }
                    BuildOp::Remove { idx } => {
                        if !ids.is_empty() {
                            let pid = ids[idx % ids.len()];
                            let _ = b.remove(pid, Some("p1"), &mut inv, &defs);
                        }
                    }
                    BuildOp::Damage { idx, dmg } => {
                        if !ids.is_empty() {
                            let pid = ids[idx % ids.len()];
                            let _ = b.damage(pid, dmg, &mut inv, &defs);
                        }
                    }
                    BuildOp::Repair { idx } => {
                        if !ids.is_empty() {
                            let pid = ids[idx % ids.len()];
                            let _ = b.repair(pid, None, &mut inv, &["p1".to_string()], &defs);
                        }
                    }
                }
                let _ = b.tick(4.0, &mut inv, &defs);

                // Total planks in inventories + piles + placed pieces' paid_cost must NEVER exceed initial_planks!
                let inv_planks = inv.total_item_counts().get("plank").copied().unwrap_or(0);
                let placed_planks: u64 = b
                    .pieces
                    .values()
                    .flat_map(|p| p.paid_cost.iter())
                    .filter(|s| s.item_id == "plank")
                    .map(|s| u64::from(s.count))
                    .sum();
                prop_assert!(
                    inv_planks + placed_planks <= initial_planks,
                    "item creation detected: inv={inv_planks} + placed={placed_planks} > initial={initial_planks}"
                );
            }
        }
    }
}
