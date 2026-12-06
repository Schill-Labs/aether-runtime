//! Abstract world-query and step-able simulation traits for automated playtest bots.
//!
//! Engine integrations (e.g. `aether-core::sim` + `ParryPhysicsWorld` + `NavMesh3D`, or
//! dedicated server harnesses) implement [`WorldQuery`] and [`BotWorld`] so all bot policies,
//! detectors, coverage heatmaps, and minimal-repro traces run identically headless or live.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};

/// Three-component world-space vector `[x, y, z]` (Y-up meters, matching Aether convention).
pub type Vec3 = [f32; 3];

/// Discrete 2D horizontal grid cell coordinate `(x, z)` used by frontier exploration and coverage maps.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct CellCoord {
    /// Grid column along `+X`.
    pub x: i32,
    /// Grid row along `+Z`.
    pub z: i32,
}

impl CellCoord {
    /// Construct a new cell coordinate.
    #[must_use]
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }

    /// Manhattan distance between two grid cells.
    #[must_use]
    pub fn manhattan(self, other: Self) -> u32 {
        self.x.abs_diff(other.x) + self.z.abs_diff(other.z)
    }
}

/// Euclidean distance between two 3D points.
#[must_use]
pub fn vec3_dist(a: Vec3, b: Vec3) -> f32 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let dz = b[2] - a[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Horizontal (XZ) Euclidean distance between two 3D points.
#[must_use]
pub fn vec3_dist_xz(a: Vec3, b: Vec3) -> f32 {
    let dx = b[0] - a[0];
    let dz = b[2] - a[2];
    (dx * dx + dz * dz).sqrt()
}

/// True iff all three components are finite (neither NaN nor +/- infinity).
#[must_use]
pub fn vec3_is_finite(v: Vec3) -> bool {
    v[0].is_finite() && v[1].is_finite() && v[2].is_finite()
}

/// Compute normalized XZ steering vector `[right, forward]` from `from` toward `to`.
/// Returns `[0.0, 0.0]` when the horizontal distance is below `1e-5`.
#[must_use]
pub fn steer_xz(from: Vec3, to: Vec3) -> [f32; 2] {
    let dx = to[0] - from[0];
    let dz = to[2] - from[2];
    let len = (dx * dx + dz * dz).sqrt();
    if !len.is_finite() || len < 1e-5 {
        [0.0, 0.0]
    } else {
        [dx / len, dz / len]
    }
}

/// Snapshot of an entity transform checked by the NaN/inf sanity detector.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransformSnapshot {
    /// Stable entity identifier.
    pub entity_id: u64,
    /// Human-readable entity name.
    pub name: String,
    /// World-space translation `[x, y, z]`.
    pub position: Vec3,
    /// World-space orientation quaternion `[x, y, z, w]`.
    pub rotation_quat: [f32; 4],
    /// World-space scale `[x, y, z]`.
    pub scale: Vec3,
    /// Linear velocity `[vx, vy, vz]`.
    pub velocity: Vec3,
}

impl TransformSnapshot {
    /// Construct an identity-oriented, unit-scale transform at `position`.
    #[must_use]
    pub fn at(entity_id: u64, name: impl Into<String>, position: Vec3) -> Self {
        Self {
            entity_id,
            name: name.into(),
            position,
            rotation_quat: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0, 1.0, 1.0],
            velocity: [0.0, 0.0, 0.0],
        }
    }
}

/// Gameplay objective visible to objective-follower bots and soft-lock detection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjectiveInfo {
    /// Unique objective identifier.
    pub id: String,
    /// Objective world position.
    pub position: Vec3,
    /// Trigger / completion radius in meters.
    pub radius: f32,
    /// Whether the objective has already been completed.
    pub completed: bool,
    /// Whether completing this objective is required to progress without soft-locking.
    pub required: bool,
    /// Lower numbers are pursued first by [`crate::policy::ObjectiveFollowerPolicy`].
    pub priority: i32,
}

/// One tick of bot control input fed into [`BotWorld::step`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BotInput {
    /// World-space horizontal movement vector `[dx, dz]` (unit or clamped to magnitude <= 1).
    pub move_dir: [f32; 2],
    /// Desired facing yaw in radians.
    pub yaw_rad: f32,
    /// Jump button held on this tick.
    #[serde(default)]
    pub jump: bool,
    /// Interact / use button held on this tick.
    #[serde(default)]
    pub interact: bool,
    /// Crouch button held on this tick.
    #[serde(default)]
    pub crouch: bool,
    /// Sprint modifier held on this tick.
    #[serde(default)]
    pub sprint: bool,
    /// Bitmask of game-specific action buttons (used by input fuzzer and replay).
    #[serde(default)]
    pub buttons: u32,
    /// Optional named action (e.g. `"attack"`, `"dash"`, `"use_item"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_action: Option<String>,
}

impl BotInput {
    /// Construct a pure movement input along `(dx, dz)` normalized to unit length when non-zero.
    #[must_use]
    pub fn move_xz(dx: f32, dz: f32) -> Self {
        let len = (dx * dx + dz * dz).sqrt();
        let (nx, nz) = if len.is_finite() && len > 1e-6 {
            (dx / len, dz / len)
        } else {
            (0.0, 0.0)
        };
        let yaw_rad = if len > 1e-6 { nz.atan2(nx) } else { 0.0 };
        Self {
            move_dir: [nx, nz],
            yaw_rad,
            ..Self::default()
        }
    }

    /// Magnitude of the movement vector.
    #[must_use]
    pub fn move_magnitude(&self) -> f32 {
        (self.move_dir[0] * self.move_dir[0] + self.move_dir[1] * self.move_dir[1]).sqrt()
    }

    /// Bitwise equality comparison safe for deterministic RLE encoding (treats `-0.0` as `0.0`).
    #[must_use]
    pub fn canonical_eq(&self, other: &Self) -> bool {
        fn norm_bits(v: f32) -> u32 {
            let v = if v == 0.0 { 0.0 } else { v };
            v.to_bits()
        }
        norm_bits(self.move_dir[0]) == norm_bits(other.move_dir[0])
            && norm_bits(self.move_dir[1]) == norm_bits(other.move_dir[1])
            && norm_bits(self.yaw_rad) == norm_bits(other.yaw_rad)
            && self.jump == other.jump
            && self.interact == other.interact
            && self.crouch == other.crouch
            && self.sprint == other.sprint
            && self.buttons == other.buttons
            && self.custom_action == other.custom_action
    }
}

/// One tick-indexed input entry captured for diagnostics and repro traces.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordedInput {
    /// Tick index when this input was applied.
    pub tick: u64,
    /// Input frame applied on `tick`.
    pub input: BotInput,
}

/// Observation snapshot returned by [`BotWorld`] before and after each tick.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BotObservation {
    /// Current simulation tick index.
    pub tick: u64,
    /// Accumulated simulation time in seconds.
    pub sim_time_s: f64,
    /// Entity id of the controlled bot/player.
    pub bot_id: u64,
    /// Current bot world position `[x, y, z]`.
    pub position: Vec3,
    /// Current bot linear velocity `[vx, vy, vz]`.
    pub velocity: Vec3,
    /// Current bot yaw in radians.
    pub yaw_rad: f32,
    /// Whether the bot is supported on walkable ground.
    pub grounded: bool,
    /// Whether the bot is currently alive.
    pub alive: bool,
    /// Penetration depth into solid geometry in meters (`> 0.0` indicates clipping).
    #[serde(default)]
    pub penetration_depth: f32,
    /// True if physics reported wall penetration or tunneling on this tick.
    #[serde(default)]
    pub clipped_wall: bool,
    /// Optional explicit world flag indicating the bot fell out of bounds/into void.
    #[serde(default)]
    pub fell_out_of_world: bool,
    /// Optional canonical world state hash for lockstep verification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world_hash: Option<String>,
    /// Scene entity transforms inspected for NaN/inf corruption.
    #[serde(default)]
    pub transforms: Vec<TransformSnapshot>,
    /// Active and completed gameplay objectives.
    #[serde(default)]
    pub objectives: Vec<ObjectiveInfo>,
}

/// Abstract read-only spatial and navigation query trait implemented by game worlds and mocks.
///
/// Decouples frontier exploration, path following, clipping raycasts, and soft-lock reachability
/// analysis from concrete physics or navmesh backends (`NavMesh3D`, `ParryPhysicsWorld`, grids).
pub trait WorldQuery {
    /// Horizontal quantization cell size in meters used for coverage heatmaps and frontier search.
    fn cell_size(&self) -> f32;

    /// Convert a 3D world position to a discrete horizontal grid cell.
    fn world_to_cell(&self, pos: Vec3) -> CellCoord {
        let cs = self.cell_size().max(1e-3);
        let x = if pos[0].is_finite() {
            (pos[0] / cs).floor() as i32
        } else {
            0
        };
        let z = if pos[2].is_finite() {
            (pos[2] / cs).floor() as i32
        } else {
            0
        };
        CellCoord::new(x, z)
    }

    /// Convert a discrete cell coordinate to its world-space center at `y = 0.0`.
    fn cell_to_world(&self, cell: CellCoord) -> Vec3 {
        let cs = self.cell_size().max(1e-3);
        [(cell.x as f32 + 0.5) * cs, 0.0, (cell.z as f32 + 0.5) * cs]
    }

    /// Return true when `pos` lies on navigable/walkable ground.
    fn is_walkable(&self, pos: Vec3) -> bool;

    /// Return true if the straight horizontal segment from `from` to `to` intersects a solid obstacle.
    fn raycast_blocked(&self, from: Vec3, to: Vec3) -> bool;

    /// Return navigable neighbor positions directly reachable from `pos` in one graph hop.
    ///
    /// Implementations should return neighbors in a deterministic order and respect directional
    /// barriers such as one-way doors or ledges.
    fn neighbors(&self, pos: Vec3) -> Vec<Vec3>;

    /// Compute a navigable waypoint path from `from` to `to`, or `None` if unreachable.
    ///
    /// Default implementation runs a deterministic bounded A* search over [`Self::neighbors`]
    /// quantized by [`Self::world_to_cell`]. Worlds with native navmeshes may override this.
    fn find_path(&self, from: Vec3, to: Vec3) -> Option<Vec<Vec3>> {
        default_astar_path(self, from, to, 4096)
    }

    /// Optional total walkable cell count for exact ground-truth coverage percentage calculation.
    fn known_walkable_cell_count(&self) -> Option<usize> {
        None
    }

    /// Optional axis-aligned world bounds `(min, max)`.
    fn bounds(&self) -> Option<(Vec3, Vec3)> {
        None
    }
}

/// Step-able world simulation driven by [`crate::BotRunner`].
pub trait BotWorld: WorldQuery {
    /// Human-readable scene or map label included in reports.
    fn scene_name(&self) -> &str;

    /// Current observation without advancing simulation time.
    fn observe(&self) -> BotObservation;

    /// Advance the world by one fixed timestep `dt` (seconds) applying `input`.
    fn step(&mut self, input: &BotInput, dt: f32) -> BotObservation;

    /// Reset the world back to its initial deterministic state for `seed`.
    fn reset(&mut self, seed: u64);

    /// Optional AAA stuck-recovery hook (e.g. respawn or nudge to a known-safe coordinate).
    ///
    /// Returns `true` if the world applied the recovery teleport. Default returns `false`.
    fn recovery_teleport(&mut self, _pos: Vec3) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AStarNode {
    f_score: u64,
    g_score: u64,
    cell: CellCoord,
}

impl Ord for AStarNode {
    fn cmp(&self, other: &Self) -> Ordering {
        // Reverse order for min-heap; deterministic tie-break on (g_score, cell).
        other
            .f_score
            .cmp(&self.f_score)
            .then_with(|| other.g_score.cmp(&self.g_score))
            .then_with(|| other.cell.cmp(&self.cell))
    }
}

impl PartialOrd for AStarNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Deterministic bounded A* over [`WorldQuery::neighbors`] quantized by [`WorldQuery::world_to_cell`].
pub fn default_astar_path<W: WorldQuery + ?Sized>(
    world: &W,
    from: Vec3,
    to: Vec3,
    max_expansions: usize,
) -> Option<Vec<Vec3>> {
    if !vec3_is_finite(from) || !vec3_is_finite(to) {
        return None;
    }
    let start_cell = world.world_to_cell(from);
    let goal_cell = world.world_to_cell(to);
    if start_cell == goal_cell {
        return Some(vec![to]);
    }
    if !world.is_walkable(to) {
        return None;
    }

    let mut open = BinaryHeap::new();
    let mut g_best: BTreeMap<CellCoord, u64> = BTreeMap::new();
    let mut came_from: BTreeMap<CellCoord, CellCoord> = BTreeMap::new();
    let mut cell_pos: BTreeMap<CellCoord, Vec3> = BTreeMap::new();

    g_best.insert(start_cell, 0);
    cell_pos.insert(start_cell, from);
    open.push(AStarNode {
        f_score: u64::from(start_cell.manhattan(goal_cell)),
        g_score: 0,
        cell: start_cell,
    });

    let mut expansions = 0usize;
    while let Some(cur) = open.pop() {
        if cur.cell == goal_cell {
            let mut rev = vec![to];
            let mut c = goal_cell;
            while let Some(&prev) = came_from.get(&c) {
                if prev == start_cell {
                    break;
                }
                rev.push(
                    cell_pos
                        .get(&prev)
                        .copied()
                        .unwrap_or_else(|| world.cell_to_world(prev)),
                );
                c = prev;
            }
            rev.reverse();
            return Some(rev);
        }

        if let Some(&best) = g_best.get(&cur.cell) {
            if cur.g_score > best {
                continue;
            }
        }
        expansions += 1;
        if expansions > max_expansions {
            return None;
        }

        let cur_world = cell_pos
            .get(&cur.cell)
            .copied()
            .unwrap_or_else(|| world.cell_to_world(cur.cell));
        for next_pos in world.neighbors(cur_world) {
            if !vec3_is_finite(next_pos) {
                continue;
            }
            let next_cell = world.world_to_cell(next_pos);
            if next_cell == cur.cell {
                continue;
            }
            let tentative_g = cur.g_score + 1;
            let is_better = g_best
                .get(&next_cell)
                .is_none_or(|&prev| tentative_g < prev);
            if is_better {
                g_best.insert(next_cell, tentative_g);
                came_from.insert(next_cell, cur.cell);
                cell_pos.insert(next_cell, next_pos);
                let h = u64::from(next_cell.manhattan(goal_cell));
                open.push(AStarNode {
                    f_score: tentative_g + h,
                    g_score: tentative_g,
                    cell: next_cell,
                });
            }
        }
    }

    None
}
