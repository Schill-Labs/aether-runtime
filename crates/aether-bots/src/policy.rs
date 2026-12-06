//! Pluggable bot driver policy trait and built-in AAA playtesting policies.
//!
//! Built-in policies:
//! - [`RandomWalkPolicy`]: obstacle-aware random-walk explorer with momentum hold windows.
//! - [`FrontierExplorerPolicy`]: frontier-based navmesh/waypoint coverage explorer.
//! - [`ObjectiveFollowerPolicy`]: priority-sorted objective path follower.
//! - [`InputFuzzerPolicy`]: seeded input fuzzer emitting biased AAA action macros.
//! - [`ReplayPolicy`]: deterministic trace player consuming [`ReproTrace`] or [`RecordedInput`].

use crate::repro::{InputSpan, ReproTrace};
use crate::rng::BotRng;
use crate::world::{
    steer_xz, vec3_dist_xz, vec3_is_finite, BotInput, BotObservation, CellCoord, RecordedInput,
    Vec3, WorldQuery,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Pluggable decision policy that maps observations + spatial queries to per-tick [`BotInput`].
pub trait BotPolicy {
    /// Human-readable policy name included in reports and repro traces.
    fn name(&self) -> &str;

    /// Reset internal policy state for a fresh run with `seed`.
    fn reset(&mut self, seed: u64);

    /// Choose the next tick's control input.
    fn next_input(
        &mut self,
        obs: &BotObservation,
        world: &dyn WorldQuery,
        rng: &mut BotRng,
    ) -> BotInput;

    /// Optional callback invoked when a detector emits a finding (e.g. stuck or fall) so
    /// exploration policies can mark hazard areas and route around them after recovery.
    fn on_finding(&mut self, _finding_code: &str, _obs: &BotObservation, _world: &dyn WorldQuery) {}

    /// Optional signal indicating a finite policy (such as [`ReplayPolicy`]) exhausted its script.
    fn is_exhausted(&self) -> bool {
        false
    }
}

// ============================================================================
// 1. Random-Walk Explorer
// ============================================================================

/// Configuration for [`RandomWalkPolicy`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RandomWalkConfig {
    /// Minimum ticks to hold a chosen heading before resampling.
    pub min_hold_ticks: u64,
    /// Maximum ticks to hold a chosen heading before resampling.
    pub max_hold_ticks: u64,
    /// Raycast lookahead distance in meters for avoiding solid walls.
    pub obstacle_lookahead: f32,
    /// Probability per tick of pressing jump.
    pub jump_chance: f32,
    /// Probability per tick of holding sprint.
    pub sprint_chance: f32,
    /// Probability per tick of pressing interact.
    pub interact_chance: f32,
}

impl Default for RandomWalkConfig {
    fn default() -> Self {
        Self {
            min_hold_ticks: 12,
            max_hold_ticks: 36,
            obstacle_lookahead: 1.2,
            jump_chance: 0.04,
            sprint_chance: 0.25,
            interact_chance: 0.05,
        }
    }
}

/// Obstacle-aware random-walk explorer with deterministic heading hold windows.
#[derive(Clone, Debug)]
pub struct RandomWalkPolicy {
    config: RandomWalkConfig,
    current_dir: [f32; 2],
    hold_remaining: u64,
}

impl RandomWalkPolicy {
    /// Create a random-walk explorer with custom configuration.
    #[must_use]
    pub fn new(config: RandomWalkConfig) -> Self {
        Self {
            config,
            current_dir: [1.0, 0.0],
            hold_remaining: 0,
        }
    }

    fn pick_direction(&mut self, pos: Vec3, world: &dyn WorldQuery, rng: &mut BotRng) {
        let look = self.config.obstacle_lookahead.max(0.25);
        // Sample 8 evenly spaced compass directions rotated by a random base angle.
        let base_angle = rng.gen_range_f32(0.0, std::f32::consts::TAU);
        let mut chosen = None;
        for step in 0..8 {
            let angle = base_angle + (step as f32) * (std::f32::consts::TAU / 8.0);
            let dx = angle.cos();
            let dz = angle.sin();
            let probe = [pos[0] + dx * look, pos[1], pos[2] + dz * look];
            if !world.raycast_blocked(pos, probe) {
                chosen = Some([dx, dz]);
                break;
            }
        }
        self.current_dir = chosen.unwrap_or_else(|| [base_angle.cos(), base_angle.sin()]);
        let min_h = self.config.min_hold_ticks.max(1);
        let max_h = self.config.max_hold_ticks.max(min_h);
        self.hold_remaining = rng.gen_range_u64(min_h, max_h);
    }
}

impl Default for RandomWalkPolicy {
    fn default() -> Self {
        Self::new(RandomWalkConfig::default())
    }
}

impl BotPolicy for RandomWalkPolicy {
    fn name(&self) -> &str {
        "random_walk"
    }

    fn reset(&mut self, _seed: u64) {
        self.current_dir = [1.0, 0.0];
        self.hold_remaining = 0;
    }

    fn next_input(
        &mut self,
        obs: &BotObservation,
        world: &dyn WorldQuery,
        rng: &mut BotRng,
    ) -> BotInput {
        let look = self.config.obstacle_lookahead.max(0.25);
        let ahead = [
            obs.position[0] + self.current_dir[0] * look,
            obs.position[1],
            obs.position[2] + self.current_dir[1] * look,
        ];
        if self.hold_remaining == 0
            || !vec3_is_finite(obs.position)
            || world.raycast_blocked(obs.position, ahead)
        {
            self.pick_direction(obs.position, world, rng);
        }
        self.hold_remaining = self.hold_remaining.saturating_sub(1);

        let mut input = BotInput::move_xz(self.current_dir[0], self.current_dir[1]);
        input.jump = rng.gen_bool(self.config.jump_chance);
        input.sprint = rng.gen_bool(self.config.sprint_chance);
        input.interact = rng.gen_bool(self.config.interact_chance);
        input
    }

    fn on_finding(&mut self, _finding_code: &str, _obs: &BotObservation, _world: &dyn WorldQuery) {
        // Force an immediate heading resample after a stuck/clip finding.
        self.hold_remaining = 0;
    }
}

// ============================================================================
// 2. Waypoint / NavMesh Frontier Coverage Explorer
// ============================================================================

/// Configuration for [`FrontierExplorerPolicy`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrontierExplorerConfig {
    /// Fraction of `world.cell_size()` within which a waypoint is considered reached.
    pub arrival_radius_fraction: f32,
    /// Maximum ticks spent pursuing one waypoint before marking target stalled and replanning.
    pub waypoint_timeout_ticks: u32,
    /// Maximum retries for a frontier cell before deprioritizing it permanently.
    pub max_target_failures: u32,
    /// Maximum frontier candidates probed with `find_path` per replan.
    pub max_frontier_probes: usize,
    /// Optional explicit waypoints to sweep before autonomous frontier discovery.
    #[serde(default)]
    pub initial_waypoints: Vec<Vec3>,
    /// Whether to press `interact` automatically when arriving at waypoints/objectives.
    pub auto_interact: bool,
}

impl Default for FrontierExplorerConfig {
    fn default() -> Self {
        Self {
            arrival_radius_fraction: 0.35,
            waypoint_timeout_ticks: 45,
            max_target_failures: 2,
            max_frontier_probes: 32,
            initial_waypoints: Vec::new(),
            auto_interact: true,
        }
    }
}

/// Frontier-based coverage explorer using [`WorldQuery::neighbors`] and [`WorldQuery::find_path`].
///
/// Implements Yamauchi-style frontier exploration adapted for AAA level-coverage QA:
/// tracks visited cells vs discovered unvisited frontier cells, navigates via deterministic
/// shortest paths, and blacklists cells that fail reachability or trigger stuck events so a
/// single soak pass sweeps maximum walkable area.
#[derive(Clone, Debug)]
pub struct FrontierExplorerPolicy {
    config: FrontierExplorerConfig,
    visited: BTreeSet<CellCoord>,
    known_cells: BTreeMap<CellCoord, Vec3>,
    failed_targets: BTreeMap<CellCoord, u32>,
    hazard_cells: BTreeSet<CellCoord>,
    pending_waypoints: VecDeque<Vec3>,
    current_path: VecDeque<Vec3>,
    current_target: Option<CellCoord>,
    ticks_on_waypoint: u32,
}

impl FrontierExplorerPolicy {
    /// Construct a frontier explorer with custom settings.
    #[must_use]
    pub fn new(config: FrontierExplorerConfig) -> Self {
        let pending_waypoints = config.initial_waypoints.iter().copied().collect();
        Self {
            config,
            visited: BTreeSet::new(),
            known_cells: BTreeMap::new(),
            failed_targets: BTreeMap::new(),
            hazard_cells: BTreeSet::new(),
            pending_waypoints,
            current_path: VecDeque::new(),
            current_target: None,
            ticks_on_waypoint: 0,
        }
    }

    /// Construct a frontier explorer seeded with explicit waypoints to sweep first.
    #[must_use]
    pub fn with_waypoints(waypoints: Vec<Vec3>) -> Self {
        Self::new(FrontierExplorerConfig {
            initial_waypoints: waypoints,
            ..FrontierExplorerConfig::default()
        })
    }

    /// Number of unique cells visited by this policy's internal frontier map.
    #[must_use]
    pub fn visited_cell_count(&self) -> usize {
        self.visited.len()
    }

    fn discover_around(&mut self, pos: Vec3, world: &dyn WorldQuery) {
        if !vec3_is_finite(pos) {
            return;
        }
        let cur = world.world_to_cell(pos);
        self.visited.insert(cur);
        self.known_cells
            .entry(cur)
            .or_insert_with(|| world.cell_to_world(cur));

        for sample in [pos, world.cell_to_world(cur)] {
            for nb in world.neighbors(sample) {
                if !vec3_is_finite(nb) {
                    continue;
                }
                let cell = world.world_to_cell(nb);
                self.known_cells.entry(cell).or_insert(nb);
            }
        }
    }

    fn plan_path(&self, world: &dyn WorldQuery, from: Vec3, to: Vec3) -> Option<Vec<Vec3>> {
        if self.hazard_cells.is_empty() {
            return world.find_path(from, to);
        }
        find_path_avoiding(world, from, to, &self.hazard_cells, 4096)
    }

    fn plan_next_target(&mut self, pos: Vec3, world: &dyn WorldQuery) {
        self.current_path.clear();
        self.current_target = None;
        self.ticks_on_waypoint = 0;

        // 1. Honor explicit user waypoints first.
        while let Some(wp) = self.pending_waypoints.front().copied() {
            let wp_cell = world.world_to_cell(wp);
            if self.visited.contains(&wp_cell) {
                self.pending_waypoints.pop_front();
                continue;
            }
            if let Some(path) = self.plan_path(world, pos, wp) {
                self.current_path = path.into_iter().collect();
                self.current_target = Some(wp_cell);
                return;
            }
            // Waypoint unreachable from current region; discard and move on.
            self.pending_waypoints.pop_front();
        }

        // 2. Choose nearest reachable unvisited frontier cell.
        let cur = world.world_to_cell(pos);
        let max_fail = self.config.max_target_failures.max(1);
        let mut candidates: Vec<(u32, u32, CellCoord, Vec3)> = self
            .known_cells
            .iter()
            .filter(|(cell, _)| !self.visited.contains(cell) && !self.hazard_cells.contains(cell))
            .filter_map(|(&cell, &cell_pos)| {
                let fails = self.failed_targets.get(&cell).copied().unwrap_or(0);
                if fails >= max_fail {
                    return None;
                }
                Some((fails, cur.manhattan(cell), cell, cell_pos))
            })
            .collect();

        candidates.sort_by_key(|&(fails, dist, cell, _)| (fails, dist, cell.x, cell.z));

        for &(_, _, cell, target_pos) in candidates
            .iter()
            .take(self.config.max_frontier_probes.max(1))
        {
            if let Some(path) = self.plan_path(world, pos, target_pos) {
                self.current_path = path.into_iter().collect();
                self.current_target = Some(cell);
                return;
            }
            // Mark unreachable from this region so we do not re-query it endlessly.
            self.failed_targets.insert(cell, max_fail);
        }
    }
}

/// Deterministic bounded BFS pathfinder that routes around known hazard cells while permitting
/// departure from `from` and arrival at `to`.
fn find_path_avoiding(
    world: &dyn WorldQuery,
    from: Vec3,
    to: Vec3,
    hazards: &BTreeSet<CellCoord>,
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

    let mut queue: VecDeque<CellCoord> = VecDeque::new();
    let mut came_from: BTreeMap<CellCoord, CellCoord> = BTreeMap::new();
    let mut cell_pos: BTreeMap<CellCoord, Vec3> = BTreeMap::new();
    let mut visited: BTreeSet<CellCoord> = BTreeSet::new();

    visited.insert(start_cell);
    cell_pos.insert(start_cell, from);
    queue.push_back(start_cell);

    let mut expansions = 0usize;
    while let Some(cur) = queue.pop_front() {
        if cur == goal_cell {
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
        expansions += 1;
        if expansions > max_expansions {
            return None;
        }
        let cur_world = cell_pos
            .get(&cur)
            .copied()
            .unwrap_or_else(|| world.cell_to_world(cur));
        for next_pos in world.neighbors(cur_world) {
            if !vec3_is_finite(next_pos) {
                continue;
            }
            let next_cell = world.world_to_cell(next_pos);
            if visited.contains(&next_cell) {
                continue;
            }
            if next_cell != goal_cell && hazards.contains(&next_cell) {
                continue;
            }
            visited.insert(next_cell);
            came_from.insert(next_cell, cur);
            cell_pos.insert(next_cell, next_pos);
            queue.push_back(next_cell);
        }
    }
    None
}

impl Default for FrontierExplorerPolicy {
    fn default() -> Self {
        Self::new(FrontierExplorerConfig::default())
    }
}

impl BotPolicy for FrontierExplorerPolicy {
    fn name(&self) -> &str {
        "frontier_explorer"
    }

    fn reset(&mut self, _seed: u64) {
        self.visited.clear();
        self.known_cells.clear();
        self.failed_targets.clear();
        self.hazard_cells.clear();
        self.pending_waypoints = self.config.initial_waypoints.iter().copied().collect();
        self.current_path.clear();
        self.current_target = None;
        self.ticks_on_waypoint = 0;
    }

    fn next_input(
        &mut self,
        obs: &BotObservation,
        world: &dyn WorldQuery,
        rng: &mut BotRng,
    ) -> BotInput {
        if !vec3_is_finite(obs.position) {
            return BotInput::default();
        }

        self.discover_around(obs.position, world);

        let arrival = (world.cell_size() * self.config.arrival_radius_fraction).max(0.15);
        while let Some(&wp) = self.current_path.front() {
            if vec3_dist_xz(obs.position, wp) <= arrival {
                self.current_path.pop_front();
                self.ticks_on_waypoint = 0;
            } else {
                break;
            }
        }

        if self.ticks_on_waypoint >= self.config.waypoint_timeout_ticks.max(5) {
            if let Some(target) = self.current_target {
                *self.failed_targets.entry(target).or_insert(0) += 1;
            }
            self.current_path.clear();
            self.current_target = None;
            self.ticks_on_waypoint = 0;
        }

        if self.current_path.is_empty() {
            self.plan_next_target(obs.position, world);
        }

        if self.current_path.is_empty() {
            // All reachable discovered frontiers visited: pick a smooth patrol target from
            // safe (non-hazard, non-failed) adjacent cells instead of single-tick jitter.
            let cur = world.world_to_cell(obs.position);
            let max_fail = self.config.max_target_failures.max(1);
            let safe_nbs: Vec<Vec3> = world
                .neighbors(obs.position)
                .into_iter()
                .filter(|&nb| {
                    let c = world.world_to_cell(nb);
                    c != cur
                        && !self.hazard_cells.contains(&c)
                        && self.failed_targets.get(&c).copied().unwrap_or(0) < max_fail
                })
                .collect();
            if !safe_nbs.is_empty() {
                let pick = safe_nbs[rng.gen_usize(safe_nbs.len())];
                self.current_path.push_back(pick);
                self.current_target = Some(world.world_to_cell(pick));
                self.ticks_on_waypoint = 0;
            }
        }

        if let Some(&next_wp) = self.current_path.front() {
            self.ticks_on_waypoint += 1;
            let dir = steer_xz(obs.position, next_wp);
            let mut input = BotInput::move_xz(dir[0], dir[1]);
            input.interact = self.config.auto_interact && self.current_path.len() == 1;
            return input;
        }

        BotInput::default()
    }

    fn on_finding(&mut self, finding_code: &str, obs: &BotObservation, world: &dyn WorldQuery) {
        let is_trap = matches!(finding_code, "AE-BOT-0101" | "AE-BOT-0102" | "AE-BOT-0103");
        if !is_trap {
            return;
        }
        let max_fail = self.config.max_target_failures.max(1);
        if vec3_is_finite(obs.position) {
            let cell = world.world_to_cell(obs.position);
            self.visited.insert(cell);
            self.hazard_cells.insert(cell);
            self.failed_targets.insert(cell, max_fail);
            if self.current_target == Some(cell) {
                self.current_target = None;
            }
        }
        self.current_path.clear();
        self.ticks_on_waypoint = 0;
    }
}

// ============================================================================
// 3. Objective Follower
// ============================================================================

/// Configuration for [`ObjectiveFollowerPolicy`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjectiveFollowerConfig {
    /// Re-run pathfinding every `replan_interval_ticks` ticks.
    pub replan_interval_ticks: u64,
    /// Arrival tolerance as fraction of cell size.
    pub arrival_radius_fraction: f32,
    /// Hold sprint while approaching distant objectives.
    pub sprint_when_far: bool,
}

impl Default for ObjectiveFollowerConfig {
    fn default() -> Self {
        Self {
            replan_interval_ticks: 15,
            arrival_radius_fraction: 0.35,
            sprint_when_far: true,
        }
    }
}

/// Priority-ordered objective follower that navigates toward active [`crate::world::ObjectiveInfo`] targets.
#[derive(Clone, Debug)]
pub struct ObjectiveFollowerPolicy {
    config: ObjectiveFollowerConfig,
    active_objective_id: Option<String>,
    current_path: VecDeque<Vec3>,
    last_plan_tick: Option<u64>,
}

impl ObjectiveFollowerPolicy {
    /// Construct an objective follower with custom settings.
    #[must_use]
    pub fn new(config: ObjectiveFollowerConfig) -> Self {
        Self {
            config,
            active_objective_id: None,
            current_path: VecDeque::new(),
            last_plan_tick: None,
        }
    }
}

impl Default for ObjectiveFollowerPolicy {
    fn default() -> Self {
        Self::new(ObjectiveFollowerConfig::default())
    }
}

impl BotPolicy for ObjectiveFollowerPolicy {
    fn name(&self) -> &str {
        "objective_follower"
    }

    fn reset(&mut self, _seed: u64) {
        self.active_objective_id = None;
        self.current_path.clear();
        self.last_plan_tick = None;
    }

    fn next_input(
        &mut self,
        obs: &BotObservation,
        world: &dyn WorldQuery,
        _rng: &mut BotRng,
    ) -> BotInput {
        if !vec3_is_finite(obs.position) {
            return BotInput::default();
        }

        let mut incomplete: Vec<_> = obs.objectives.iter().filter(|o| !o.completed).collect();
        if incomplete.is_empty() {
            self.active_objective_id = None;
            self.current_path.clear();
            return BotInput::default();
        }

        // Deterministic priority sort: required first, lower priority number, shorter distance, lexicographical id.
        incomplete.sort_by(|a, b| {
            let da = (vec3_dist_xz(obs.position, a.position) * 1000.0) as u64;
            let db = (vec3_dist_xz(obs.position, b.position) * 1000.0) as u64;
            b.required
                .cmp(&a.required)
                .then_with(|| a.priority.cmp(&b.priority))
                .then_with(|| da.cmp(&db))
                .then_with(|| a.id.cmp(&b.id))
        });
        let target = incomplete[0];

        let target_changed = self.active_objective_id.as_deref() != Some(target.id.as_str());
        let needs_replan = target_changed
            || self.current_path.is_empty()
            || self.last_plan_tick.is_none_or(|t| {
                obs.tick.saturating_sub(t) >= self.config.replan_interval_ticks.max(1)
            });

        if needs_replan {
            self.active_objective_id = Some(target.id.clone());
            self.last_plan_tick = Some(obs.tick);
            self.current_path = world
                .find_path(obs.position, target.position)
                .map(|p| p.into_iter().collect())
                .unwrap_or_default();
        }

        let arrival = (world.cell_size() * self.config.arrival_radius_fraction).max(0.15);
        while let Some(&wp) = self.current_path.front() {
            if vec3_dist_xz(obs.position, wp) <= arrival {
                self.current_path.pop_front();
            } else {
                break;
            }
        }

        let goal_dist = vec3_dist_xz(obs.position, target.position);
        let steer_target = self
            .current_path
            .front()
            .copied()
            .unwrap_or(target.position);
        let dir = steer_xz(obs.position, steer_target);
        let mut input = BotInput::move_xz(dir[0], dir[1]);
        input.interact = goal_dist <= target.radius.max(arrival);
        input.sprint = self.config.sprint_when_far && goal_dist > world.cell_size() * 2.0;
        input
    }

    fn on_finding(&mut self, _finding_code: &str, _obs: &BotObservation, _world: &dyn WorldQuery) {
        self.last_plan_tick = None;
        self.current_path.clear();
    }
}

// ============================================================================
// 4. Seeded Input Fuzzer (Biased Action Sequences)
// ============================================================================

/// Configuration for [`InputFuzzerPolicy`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FuzzerConfig {
    /// Weight for sustained directional burst walking.
    pub burst_move_weight: u32,
    /// Weight for jump+sprint spam traversal sequences.
    pub jump_spam_weight: u32,
    /// Weight for corner/wall-grinding seam stress sequences.
    pub wall_grind_weight: u32,
    /// Weight for rapid 180-degree direction reversal snaps.
    pub direction_snap_weight: u32,
    /// Weight for interact + button-chord mashing sequences.
    pub interact_mash_weight: u32,
    /// Weight for short idle pauses.
    pub idle_pause_weight: u32,
    /// Optional custom action labels sampled during mash sequences.
    #[serde(default)]
    pub custom_actions: Vec<String>,
}

impl Default for FuzzerConfig {
    fn default() -> Self {
        Self {
            burst_move_weight: 35,
            jump_spam_weight: 20,
            wall_grind_weight: 20,
            direction_snap_weight: 10,
            interact_mash_weight: 10,
            idle_pause_weight: 5,
            custom_actions: vec![
                "dash".to_string(),
                "attack".to_string(),
                "use_item".to_string(),
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FuzzSequenceKind {
    BurstMove,
    JumpSpam,
    WallGrind,
    DirectionSnap,
    InteractMash,
    IdlePause,
}

/// Seeded AAA input fuzzer executing biased multi-tick action sequences rather than pure white noise.
#[derive(Clone, Debug)]
pub struct InputFuzzerPolicy {
    config: FuzzerConfig,
    active_kind: FuzzSequenceKind,
    remaining_ticks: u64,
    phase_tick: u64,
    base_dir: [f32; 2],
    sprint: bool,
}

impl InputFuzzerPolicy {
    /// Construct a seeded input fuzzer with custom sequence weights.
    #[must_use]
    pub fn new(config: FuzzerConfig) -> Self {
        Self {
            config,
            active_kind: FuzzSequenceKind::BurstMove,
            remaining_ticks: 0,
            phase_tick: 0,
            base_dir: [1.0, 0.0],
            sprint: false,
        }
    }

    fn choose_next_sequence(
        &mut self,
        obs: &BotObservation,
        world: &dyn WorldQuery,
        rng: &mut BotRng,
    ) {
        let weights = [
            (FuzzSequenceKind::BurstMove, self.config.burst_move_weight),
            (FuzzSequenceKind::JumpSpam, self.config.jump_spam_weight),
            (FuzzSequenceKind::WallGrind, self.config.wall_grind_weight),
            (
                FuzzSequenceKind::DirectionSnap,
                self.config.direction_snap_weight,
            ),
            (
                FuzzSequenceKind::InteractMash,
                self.config.interact_mash_weight,
            ),
            (FuzzSequenceKind::IdlePause, self.config.idle_pause_weight),
        ];
        let total: u32 = weights.iter().map(|(_, w)| *w).sum();
        let kind = if total == 0 {
            FuzzSequenceKind::BurstMove
        } else {
            let mut roll = rng.gen_usize(total as usize) as u32;
            let mut picked = FuzzSequenceKind::BurstMove;
            for (k, w) in weights {
                if roll < w {
                    picked = k;
                    break;
                }
                roll -= w;
            }
            picked
        };

        self.active_kind = kind;
        self.phase_tick = 0;

        // Bias toward 8 cardinal/diagonal directions plus occasional arbitrary angles.
        let angle = if rng.gen_bool(0.7) {
            (rng.gen_usize(8) as f32) * (std::f32::consts::FRAC_PI_4)
        } else {
            rng.gen_range_f32(0.0, std::f32::consts::TAU)
        };
        self.base_dir = [angle.cos(), angle.sin()];
        self.sprint = rng.gen_bool(0.5);

        // WallGrind actively seeks a nearby solid obstacle to stress collision seams.
        if kind == FuzzSequenceKind::WallGrind && vec3_is_finite(obs.position) {
            let look = (world.cell_size() * 1.1).max(0.75);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                let probe = [
                    obs.position[0] + a.cos() * look,
                    obs.position[1],
                    obs.position[2] + a.sin() * look,
                ];
                if world.raycast_blocked(obs.position, probe) {
                    // Press at a slight 20-degree oblique angle along the wall seam.
                    let grind_a = a + 0.35;
                    self.base_dir = [grind_a.cos(), grind_a.sin()];
                    break;
                }
            }
        }

        self.remaining_ticks = match kind {
            FuzzSequenceKind::BurstMove => rng.gen_range_u64(10, 30),
            FuzzSequenceKind::JumpSpam => rng.gen_range_u64(8, 20),
            FuzzSequenceKind::WallGrind => rng.gen_range_u64(8, 16),
            FuzzSequenceKind::DirectionSnap => rng.gen_range_u64(6, 12),
            FuzzSequenceKind::InteractMash => rng.gen_range_u64(6, 14),
            FuzzSequenceKind::IdlePause => rng.gen_range_u64(2, 6),
        };
    }
}

impl Default for InputFuzzerPolicy {
    fn default() -> Self {
        Self::new(FuzzerConfig::default())
    }
}

impl BotPolicy for InputFuzzerPolicy {
    fn name(&self) -> &str {
        "input_fuzzer"
    }

    fn reset(&mut self, _seed: u64) {
        self.active_kind = FuzzSequenceKind::BurstMove;
        self.remaining_ticks = 0;
        self.phase_tick = 0;
        self.base_dir = [1.0, 0.0];
        self.sprint = false;
    }

    fn next_input(
        &mut self,
        obs: &BotObservation,
        world: &dyn WorldQuery,
        rng: &mut BotRng,
    ) -> BotInput {
        if self.remaining_ticks == 0 {
            self.choose_next_sequence(obs, world, rng);
        }
        let phase = self.phase_tick;
        self.phase_tick += 1;
        self.remaining_ticks = self.remaining_ticks.saturating_sub(1);

        match self.active_kind {
            FuzzSequenceKind::BurstMove => {
                let mut input = BotInput::move_xz(self.base_dir[0], self.base_dir[1]);
                input.sprint = self.sprint;
                input
            }
            FuzzSequenceKind::JumpSpam => {
                let mut input = BotInput::move_xz(self.base_dir[0], self.base_dir[1]);
                input.sprint = true;
                input.jump = phase.is_multiple_of(3);
                input.crouch = phase % 6 == 4;
                input
            }
            FuzzSequenceKind::WallGrind => {
                let sign = if phase % 4 < 2 { 1.0 } else { -1.0 };
                let dx = self.base_dir[0] + sign * 0.15 * (-self.base_dir[1]);
                let dz = self.base_dir[1] + sign * 0.15 * self.base_dir[0];
                let mut input = BotInput::move_xz(dx, dz);
                input.crouch = phase.is_multiple_of(2);
                input.jump = phase % 4 == 1;
                input.sprint = true;
                input
            }
            FuzzSequenceKind::DirectionSnap => {
                let sign = if phase.is_multiple_of(2) { 1.0 } else { -1.0 };
                let mut input = BotInput::move_xz(self.base_dir[0] * sign, self.base_dir[1] * sign);
                input.sprint = true;
                input
            }
            FuzzSequenceKind::InteractMash => {
                let mut input = BotInput::move_xz(self.base_dir[0], self.base_dir[1]);
                input.interact = phase.is_multiple_of(2);
                input.buttons = rng.next_u32() & 0x00FF;
                if !self.config.custom_actions.is_empty() && phase.is_multiple_of(3) {
                    let idx = rng.gen_usize(self.config.custom_actions.len());
                    input.custom_action = Some(self.config.custom_actions[idx].clone());
                }
                input
            }
            FuzzSequenceKind::IdlePause => BotInput::default(),
        }
    }
}

// ============================================================================
// 5. Deterministic Replay Policy
// ============================================================================

/// Replays a previously recorded [`ReproTrace`] or explicit [`InputSpan`] / [`RecordedInput`] list.
#[derive(Clone, Debug)]
pub struct ReplayPolicy {
    spans: Vec<InputSpan>,
    cursor_span: usize,
    exhausted: bool,
    total_ticks: u64,
}

impl ReplayPolicy {
    /// Build a replay policy from a [`ReproTrace`].
    #[must_use]
    pub fn from_trace(trace: &ReproTrace) -> Self {
        Self::from_spans(trace.spans.clone())
    }

    /// Build a replay policy from RLE [`InputSpan`]s.
    #[must_use]
    pub fn from_spans(spans: Vec<InputSpan>) -> Self {
        let total_ticks = spans.last().map_or(0, |s| s.end_tick);
        Self {
            spans,
            cursor_span: 0,
            exhausted: false,
            total_ticks,
        }
    }

    /// Build a replay policy from tick-by-tick [`RecordedInput`] entries.
    #[must_use]
    pub fn from_recorded(inputs: &[RecordedInput]) -> Self {
        Self::from_spans(crate::repro::compress_inputs(inputs))
    }

    /// Total ticks covered by the loaded trace.
    #[must_use]
    pub fn total_ticks(&self) -> u64 {
        self.total_ticks
    }
}

impl BotPolicy for ReplayPolicy {
    fn name(&self) -> &str {
        "replay"
    }

    fn reset(&mut self, _seed: u64) {
        self.cursor_span = 0;
        self.exhausted = false;
    }

    fn next_input(
        &mut self,
        obs: &BotObservation,
        _world: &dyn WorldQuery,
        _rng: &mut BotRng,
    ) -> BotInput {
        while self.cursor_span < self.spans.len()
            && self.spans[self.cursor_span].end_tick <= obs.tick
        {
            self.cursor_span += 1;
        }
        if let Some(span) = self.spans.get(self.cursor_span) {
            if obs.tick >= span.start_tick && obs.tick < span.end_tick {
                return span.input.clone();
            }
        }
        self.exhausted = true;
        BotInput::default()
    }

    fn is_exhausted(&self) -> bool {
        self.exhausted
    }
}
