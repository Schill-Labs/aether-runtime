//! Deterministic mock grid world implementing [`WorldQuery`] and [`BotWorld`] for QA validation.
//!
//! Supports walls, unguarded holes/voids, directional one-way doors, planted static stuck pockets,
//! planted oscillation traps, defective clipping seams, panic triggers, and NaN/inf transform
//! triggers so every detector and bot policy can be validated against exact ground truth.

use crate::world::{
    vec3_dist_xz, vec3_is_finite, BotInput, BotObservation, BotWorld, CellCoord, ObjectiveInfo,
    TransformSnapshot, Vec3, WorldQuery,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Cardinal passage direction for [`GridCellKind::OneWayDoor`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DoorDirection {
    /// Allows moving toward `-Z`.
    North,
    /// Allows moving toward `+Z`.
    South,
    /// Allows moving toward `+X`.
    East,
    /// Allows moving toward `-X`.
    West,
}

impl DoorDirection {
    /// Unit grid step `(dx, dz)` allowed through this one-way door.
    #[must_use]
    pub const fn step(self) -> (i32, i32) {
        match self {
            Self::North => (0, -1),
            Self::South => (0, 1),
            Self::East => (1, 0),
            Self::West => (-1, 0),
        }
    }
}

/// Cell terrain / QA trap type inside [`MockGridWorld`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GridCellKind {
    /// Normal walkable floor at `y = 0.0`.
    Open,
    /// Solid impenetrable wall blocking movement and raycasts.
    Wall,
    /// Unguarded pit/void causing the bot to fall below `fall_kill_y`.
    Hole,
    /// Directional one-way door allowing passage only in `DoorDirection`.
    OneWayDoor(DoorDirection),
    /// Intentionally planted snag/wedge pocket where movement stalls (`AE-BOT-0101`).
    StuckPocket,
    /// Intentionally planted bounce pocket causing bounded oscillation (`AE-BOT-0102`).
    OscillationTrap,
    /// Intentionally planted broken collider seam reporting wall penetration (`AE-BOT-0104`).
    ClippingSeam,
    /// Deterministic Rust panic trigger for testing `aether-crash` capture (`AE-BOT-0301`).
    PanicTrigger,
    /// Deterministic non-finite transform corruption trigger (`AE-BOT-0302`).
    NanTransformTrigger,
}

impl GridCellKind {
    /// True if this cell is traversable floor in the base navigation grid.
    #[must_use]
    pub const fn is_nav_walkable(self, holes_in_navmesh: bool) -> bool {
        match self {
            Self::Wall => false,
            Self::Hole => holes_in_navmesh,
            Self::Open
            | Self::OneWayDoor(_)
            | Self::StuckPocket
            | Self::OscillationTrap
            | Self::ClippingSeam
            | Self::PanicTrigger
            | Self::NanTransformTrigger => true,
        }
    }

    /// True if this cell counts as a walkable coverage cell in ground-truth area metrics.
    #[must_use]
    pub const fn counts_for_coverage(self) -> bool {
        !matches!(self, Self::Wall | Self::Hole)
    }
}

/// Configuration knobs for [`MockGridWorld`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MockWorldConfig {
    /// Grid cell width/depth in meters.
    pub cell_size: f32,
    /// Normal walking speed in meters/second.
    pub move_speed: f32,
    /// Sprint speed multiplier.
    pub sprint_multiplier: f32,
    /// If `true`, `Hole` cells appear walkable in `WorldQuery` (modeling a missing navmesh cut
    /// so nav-following bots can discover unguarded holes).
    pub holes_in_navmesh: bool,
    /// Gravity acceleration when falling into a `Hole` (m/s^2, negative).
    pub hole_gravity: f32,
}

impl Default for MockWorldConfig {
    fn default() -> Self {
        Self {
            cell_size: 2.0,
            move_speed: 6.0,
            sprint_multiplier: 1.35,
            holes_in_navmesh: true,
            hole_gravity: -30.0,
        }
    }
}

/// Ground-truth 2.5D grid world implementing [`WorldQuery`] and [`BotWorld`].
#[derive(Clone, Debug)]
pub struct MockGridWorld {
    name: String,
    config: MockWorldConfig,
    width: i32,
    height: i32,
    cells: BTreeMap<CellCoord, GridCellKind>,
    spawn_pos: Vec3,
    initial_objectives: Vec<ObjectiveInfo>,
    // Mutable runtime state
    tick: u64,
    sim_time_s: f64,
    bot_pos: Vec3,
    bot_vel: Vec3,
    bot_yaw: f32,
    grounded: bool,
    alive: bool,
    penetration_depth: f32,
    clipped_wall: bool,
    fell_out_of_world: bool,
    osc_phase: u64,
    nan_corrupted: bool,
    objectives: Vec<ObjectiveInfo>,
    extra_transforms: Vec<TransformSnapshot>,
}

impl MockGridWorld {
    /// Parse a visual ASCII map into a deterministic [`MockGridWorld`].
    ///
    /// Legend:
    /// - `#`: `Wall`
    /// - `.`: `Open`
    /// - `S`: `Open` + Spawn position (defaults to first open cell if omitted)
    /// - `O`: `Open` + Required objective (`obj_<x>_<z>`)
    /// - `K`: `StuckPocket` (planted static no-progress stuck pocket)
    /// - `~`: `OscillationTrap` (planted oscillation trap)
    /// - `H`: `Hole` (unguarded pit / fall out of world)
    /// - `C`: `ClippingSeam` (planted collider penetration seam)
    /// - `>`: `OneWayDoor(East)` (`+X`)
    /// - `<`: `OneWayDoor(West)` (`-X`)
    /// - `^`: `OneWayDoor(North)` (`-Z`)
    /// - `v`: `OneWayDoor(South)` (`+Z`)
    /// - `!`: `PanicTrigger` (deterministic panic for `aether-crash` integration test)
    /// - `N`: `NanTransformTrigger` (deterministic NaN/inf transform injection)
    #[must_use]
    pub fn from_ascii(name: impl Into<String>, ascii: &str, config: MockWorldConfig) -> Self {
        let lines: Vec<&str> = ascii
            .lines()
            .map(str::trim_end)
            .filter(|l| !l.trim().is_empty())
            .collect();
        let height = lines.len() as i32;
        let width = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as i32;
        let cs = config.cell_size.max(0.25);

        let mut cells = BTreeMap::new();
        let mut spawn_cell: Option<CellCoord> = None;
        let mut first_open: Option<CellCoord> = None;
        let mut objectives = Vec::new();
        let mut obj_priority = 0i32;

        for (z_idx, line) in lines.iter().enumerate() {
            let z = z_idx as i32;
            for (x_idx, ch) in line.chars().enumerate() {
                let x = x_idx as i32;
                let coord = CellCoord::new(x, z);
                let kind = match ch {
                    '#' => GridCellKind::Wall,
                    'S' => {
                        spawn_cell = Some(coord);
                        GridCellKind::Open
                    }
                    'O' => {
                        let pos = [(x as f32 + 0.5) * cs, 0.0, (z as f32 + 0.5) * cs];
                        objectives.push(ObjectiveInfo {
                            id: format!("obj_{x}_{z}"),
                            position: pos,
                            radius: cs * 0.45,
                            completed: false,
                            required: true,
                            priority: obj_priority,
                        });
                        obj_priority += 1;
                        GridCellKind::Open
                    }
                    'K' => GridCellKind::StuckPocket,
                    '~' => GridCellKind::OscillationTrap,
                    'H' => GridCellKind::Hole,
                    'C' => GridCellKind::ClippingSeam,
                    '>' => GridCellKind::OneWayDoor(DoorDirection::East),
                    '<' => GridCellKind::OneWayDoor(DoorDirection::West),
                    '^' => GridCellKind::OneWayDoor(DoorDirection::North),
                    'v' => GridCellKind::OneWayDoor(DoorDirection::South),
                    '!' => GridCellKind::PanicTrigger,
                    'N' => GridCellKind::NanTransformTrigger,
                    _ => GridCellKind::Open,
                };
                if kind == GridCellKind::Open && first_open.is_none() {
                    first_open = Some(coord);
                }
                cells.insert(coord, kind);
            }
        }

        let spawn = spawn_cell.or(first_open).unwrap_or(CellCoord::new(0, 0));
        let spawn_pos = [
            (spawn.x as f32 + 0.5) * cs,
            0.0,
            (spawn.z as f32 + 0.5) * cs,
        ];

        let mut world = Self {
            name: name.into(),
            config,
            width,
            height,
            cells,
            spawn_pos,
            initial_objectives: objectives.clone(),
            tick: 0,
            sim_time_s: 0.0,
            bot_pos: spawn_pos,
            bot_vel: [0.0, 0.0, 0.0],
            bot_yaw: 0.0,
            grounded: true,
            alive: true,
            penetration_depth: 0.0,
            clipped_wall: false,
            fell_out_of_world: false,
            osc_phase: 0,
            nan_corrupted: false,
            objectives,
            extra_transforms: vec![TransformSnapshot::at(100, "prop_crate", [1.0, 0.0, 1.0])],
        };
        world.reset(0);
        world
    }

    /// Built-in QA gauntlet map containing planted stuck pockets, oscillation trap, hole, and clipping seam.
    #[must_use]
    pub fn preset_qa_gauntlet() -> Self {
        let map = "\
#########
#S..#..K#
#...#...#
#.~...C.#
#...#...#
#H..#..O#
#########";
        Self::from_ascii("mock_qa_gauntlet", map, MockWorldConfig::default())
    }

    /// Built-in clean open arena with pillars for high-coverage exploration tests.
    #[must_use]
    pub fn preset_open_arena() -> Self {
        let map = "\
#########
#S......#
#.##.##.#
#.......#
#.##.##.#
#......O#
#########";
        Self::from_ascii("mock_open_arena", map, MockWorldConfig::default())
    }

    /// Built-in one-way door soft-lock test map: entering `>` traps the bot away from objective `O`.
    #[must_use]
    pub fn preset_one_way_softlock() -> Self {
        let map = "\
#########
#O.#....#
#..#....#
#..S>...#
#..#....#
#########";
        Self::from_ascii("mock_oneway_softlock", map, MockWorldConfig::default())
    }

    /// Ground-truth list of planted [`GridCellKind::StuckPocket`] coordinates.
    #[must_use]
    pub fn planted_stuck_pockets(&self) -> Vec<CellCoord> {
        self.cells_of_kind(|k| matches!(k, GridCellKind::StuckPocket))
    }

    /// Ground-truth list of planted [`GridCellKind::OscillationTrap`] coordinates.
    #[must_use]
    pub fn planted_oscillation_traps(&self) -> Vec<CellCoord> {
        self.cells_of_kind(|k| matches!(k, GridCellKind::OscillationTrap))
    }

    /// Ground-truth list of planted [`GridCellKind::Hole`] coordinates.
    #[must_use]
    pub fn planted_holes(&self) -> Vec<CellCoord> {
        self.cells_of_kind(|k| matches!(k, GridCellKind::Hole))
    }

    /// Ground-truth list of planted [`GridCellKind::ClippingSeam`] coordinates.
    #[must_use]
    pub fn planted_clipping_seams(&self) -> Vec<CellCoord> {
        self.cells_of_kind(|k| matches!(k, GridCellKind::ClippingSeam))
    }

    /// Ground-truth list of all planted traversal/stuck defect coordinates (`StuckPocket`,
    /// `OscillationTrap`, `Hole`, `ClippingSeam`).
    #[must_use]
    pub fn all_planted_defect_cells(&self) -> Vec<CellCoord> {
        self.cells_of_kind(|k| {
            matches!(
                k,
                GridCellKind::StuckPocket
                    | GridCellKind::OscillationTrap
                    | GridCellKind::Hole
                    | GridCellKind::ClippingSeam
            )
        })
    }

    /// Query the cell kind at `cell` (cells outside grid bounds act as `Wall`).
    #[must_use]
    pub fn cell_kind(&self, cell: CellCoord) -> GridCellKind {
        self.cells.get(&cell).copied().unwrap_or(GridCellKind::Wall)
    }

    /// Initial spawn position in world space.
    #[must_use]
    pub fn spawn_position(&self) -> Vec3 {
        self.spawn_pos
    }

    /// Add or replace an objective in the world (applied immediately and preserved across `reset`).
    pub fn add_objective(&mut self, obj: ObjectiveInfo) {
        self.initial_objectives.push(obj.clone());
        self.objectives.push(obj);
    }

    fn cells_of_kind<P: Fn(GridCellKind) -> bool>(&self, pred: P) -> Vec<CellCoord> {
        self.cells
            .iter()
            .filter_map(|(&c, &k)| pred(k).then_some(c))
            .collect()
    }

    fn can_step_cell_edge(&self, from: CellCoord, to: CellCoord) -> bool {
        if from == to {
            return true;
        }
        let dx = to.x - from.x;
        let dz = to.z - from.z;
        let from_kind = self.cell_kind(from);
        let to_kind = self.cell_kind(to);

        if to_kind == GridCellKind::Wall {
            return false;
        }

        // Entering a one-way door must align with its passage direction.
        if let GridCellKind::OneWayDoor(dir) = to_kind {
            let (adx, adz) = dir.step();
            if (dx, dz) != (adx, adz) {
                return false;
            }
        }
        // Exiting a one-way door must continue in its passage direction (cannot back out).
        if let GridCellKind::OneWayDoor(dir) = from_kind {
            let (adx, adz) = dir.step();
            if (dx, dz) != (adx, adz) {
                return false;
            }
        }
        true
    }
}

impl WorldQuery for MockGridWorld {
    fn cell_size(&self) -> f32 {
        self.config.cell_size
    }

    fn is_walkable(&self, pos: Vec3) -> bool {
        if !vec3_is_finite(pos) {
            return false;
        }
        let cell = self.world_to_cell(pos);
        self.cell_kind(cell)
            .is_nav_walkable(self.config.holes_in_navmesh)
    }

    fn raycast_blocked(&self, from: Vec3, to: Vec3) -> bool {
        if !vec3_is_finite(from) || !vec3_is_finite(to) {
            return true;
        }
        let dist = vec3_dist_xz(from, to);
        let steps = ((dist / (self.config.cell_size * 0.25)).ceil() as usize).clamp(1, 128);
        let mut prev_cell = self.world_to_cell(from);
        for i in 1..=steps {
            let t = (i as f32) / (steps as f32);
            let p = [
                from[0] + (to[0] - from[0]) * t,
                0.0,
                from[2] + (to[2] - from[2]) * t,
            ];
            let cell = self.world_to_cell(p);
            if self.cell_kind(cell) == GridCellKind::Wall {
                return true;
            }
            if cell != prev_cell {
                let d_manh = cell.manhattan(prev_cell);
                if d_manh == 1 && !self.can_step_cell_edge(prev_cell, cell) {
                    return true;
                }
                prev_cell = cell;
            }
        }
        false
    }

    fn neighbors(&self, pos: Vec3) -> Vec<Vec3> {
        if !vec3_is_finite(pos) {
            return Vec::new();
        }
        let cur = self.world_to_cell(pos);
        let dirs = [(1, 0), (-1, 0), (0, 1), (0, -1)];
        let mut out = Vec::with_capacity(4);
        for (dx, dz) in dirs {
            let next = CellCoord::new(cur.x + dx, cur.z + dz);
            if self
                .cell_kind(next)
                .is_nav_walkable(self.config.holes_in_navmesh)
                && self.can_step_cell_edge(cur, next)
            {
                out.push(self.cell_to_world(next));
            }
        }
        out
    }

    fn known_walkable_cell_count(&self) -> Option<usize> {
        Some(
            self.cells
                .values()
                .filter(|k| k.counts_for_coverage())
                .count(),
        )
    }

    fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let cs = self.config.cell_size;
        Some((
            [0.0, -20.0, 0.0],
            [self.width as f32 * cs, 10.0, self.height as f32 * cs],
        ))
    }
}

impl BotWorld for MockGridWorld {
    fn scene_name(&self) -> &str {
        &self.name
    }

    fn observe(&self) -> BotObservation {
        let mut transforms = Vec::with_capacity(1 + self.extra_transforms.len());
        transforms.push(TransformSnapshot {
            entity_id: 1,
            name: "bot_player".to_string(),
            position: self.bot_pos,
            rotation_quat: [
                0.0,
                (self.bot_yaw * 0.5).sin(),
                0.0,
                (self.bot_yaw * 0.5).cos(),
            ],
            scale: [1.0, 1.0, 1.0],
            velocity: self.bot_vel,
        });
        transforms.extend(self.extra_transforms.iter().cloned());

        BotObservation {
            tick: self.tick,
            sim_time_s: self.sim_time_s,
            bot_id: 1,
            position: self.bot_pos,
            velocity: self.bot_vel,
            yaw_rad: self.bot_yaw,
            grounded: self.grounded,
            alive: self.alive,
            penetration_depth: self.penetration_depth,
            clipped_wall: self.clipped_wall,
            fell_out_of_world: self.fell_out_of_world,
            world_hash: None,
            transforms,
            objectives: self.objectives.clone(),
        }
    }

    fn step(&mut self, input: &BotInput, dt: f32) -> BotObservation {
        self.tick += 1;
        self.sim_time_s += f64::from(dt);
        self.penetration_depth = 0.0;
        self.clipped_wall = false;

        let cur_cell = self.world_to_cell(self.bot_pos);
        let cur_kind = self.cell_kind(cur_cell);

        // Apply movement intent.
        let mut dx = input.move_dir[0];
        let mut dz = input.move_dir[1];
        let mag = (dx * dx + dz * dz).sqrt();
        if mag.is_finite() && mag > 1.0 {
            dx /= mag;
            dz /= mag;
        } else if !mag.is_finite() {
            dx = 0.0;
            dz = 0.0;
        }
        let speed = self.config.move_speed
            * if input.sprint {
                self.config.sprint_multiplier
            } else {
                1.0
            };

        match cur_kind {
            GridCellKind::Hole => {
                // Falling into an unguarded pit.
                self.grounded = false;
                self.bot_vel[1] += self.config.hole_gravity * dt;
                self.bot_pos[1] += self.bot_vel[1] * dt;
                if self.bot_pos[1] < -5.5 {
                    self.fell_out_of_world = true;
                    self.alive = false;
                }
            }
            GridCellKind::StuckPocket => {
                // Planted snag pocket: pulls toward pocket center and resists escape.
                let center = self.cell_to_world(cur_cell);
                let pull_x = (center[0] - self.bot_pos[0]) * 0.2;
                let pull_z = (center[2] - self.bot_pos[2]) * 0.2;
                let step_x = dx * 0.005 * dt + pull_x;
                let step_z = dz * 0.005 * dt + pull_z;
                self.bot_pos[0] += step_x;
                self.bot_pos[2] += step_z;
                self.bot_vel = [step_x / dt.max(1e-4), 0.0, step_z / dt.max(1e-4)];
            }
            GridCellKind::OscillationTrap => {
                // Planted bounce trap: oscillates back and forth around cell center every 2 ticks.
                let center = self.cell_to_world(cur_cell);
                let sign = if self.osc_phase.is_multiple_of(2) {
                    1.0
                } else {
                    -1.0
                };
                self.osc_phase += 1;
                let amp = (self.config.cell_size * 0.14).min(0.28);
                let next_x = center[0] + sign * amp;
                let next_z = center[2];
                self.bot_vel = [
                    (next_x - self.bot_pos[0]) / dt.max(1e-4),
                    0.0,
                    (next_z - self.bot_pos[2]) / dt.max(1e-4),
                ];
                self.bot_pos[0] = next_x;
                self.bot_pos[2] = next_z;
            }
            GridCellKind::PanicTrigger => {
                panic!(
                    "mock_world: planted crash trigger at cell ({},{})",
                    cur_cell.x, cur_cell.z
                );
            }
            _ => {
                self.osc_phase = 0;
                // Axis-separated wall + one-way-door sliding collision.
                let target_x = self.bot_pos[0] + dx * speed * dt;
                let cand_x = [target_x, self.bot_pos[1], self.bot_pos[2]];
                let cell_x = self.world_to_cell(cand_x);
                if self.can_step_cell_edge(cur_cell, cell_x) {
                    self.bot_pos[0] = target_x;
                }

                let mid_cell = self.world_to_cell(self.bot_pos);
                let target_z = self.bot_pos[2] + dz * speed * dt;
                let cand_z = [self.bot_pos[0], self.bot_pos[1], target_z];
                let cell_z = self.world_to_cell(cand_z);
                if self.can_step_cell_edge(mid_cell, cell_z) {
                    self.bot_pos[2] = target_z;
                }

                self.bot_vel = [dx * speed, 0.0, dz * speed];
                self.bot_yaw = input.yaw_rad;

                let after_cell = self.world_to_cell(self.bot_pos);
                match self.cell_kind(after_cell) {
                    GridCellKind::ClippingSeam => {
                        self.penetration_depth = 0.22;
                        self.clipped_wall = true;
                    }
                    GridCellKind::Hole => {
                        // Immediate descent start upon stepping over pit lip.
                        self.grounded = false;
                        self.bot_vel[1] = -8.0;
                        self.bot_pos[1] = -6.0;
                        self.fell_out_of_world = true;
                    }
                    GridCellKind::PanicTrigger => {
                        panic!(
                            "mock_world: planted crash trigger at cell ({},{})",
                            after_cell.x, after_cell.z
                        );
                    }
                    GridCellKind::NanTransformTrigger if !self.nan_corrupted => {
                        self.nan_corrupted = true;
                        if let Some(prop) = self.extra_transforms.first_mut() {
                            prop.position[1] = f32::NAN;
                            prop.velocity[0] = f32::INFINITY;
                        }
                    }
                    _ => {}
                }
            }
        }

        // Complete any objectives within radius.
        for obj in &mut self.objectives {
            if !obj.completed && vec3_dist_xz(self.bot_pos, obj.position) <= obj.radius {
                obj.completed = true;
            }
        }

        self.observe()
    }

    fn reset(&mut self, _seed: u64) {
        self.tick = 0;
        self.sim_time_s = 0.0;
        self.bot_pos = self.spawn_pos;
        self.bot_vel = [0.0, 0.0, 0.0];
        self.bot_yaw = 0.0;
        self.grounded = true;
        self.alive = true;
        self.penetration_depth = 0.0;
        self.clipped_wall = false;
        self.fell_out_of_world = false;
        self.osc_phase = 0;
        self.nan_corrupted = false;
        self.objectives = self.initial_objectives.clone();
        self.extra_transforms = vec![TransformSnapshot::at(100, "prop_crate", [1.0, 0.0, 1.0])];
    }

    fn recovery_teleport(&mut self, pos: Vec3) -> bool {
        if !vec3_is_finite(pos) {
            return false;
        }
        self.bot_pos = [pos[0], 0.0, pos[2]];
        self.bot_vel = [0.0, 0.0, 0.0];
        self.grounded = true;
        self.alive = true;
        self.penetration_depth = 0.0;
        self.clipped_wall = false;
        self.fell_out_of_world = false;
        self.osc_phase = 0;
        true
    }
}
