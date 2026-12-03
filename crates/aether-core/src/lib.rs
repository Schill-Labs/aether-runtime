//! Dense SoA body store — agent-arena layout wins (not Bevy ECS).
//!
//! Invented hot path:
//! - Direct 2D grid buckets (no spatial-hash collisions / pointer chasing)
//! - Counting-sort body order for cache-local neighbor scans
//! - AVX2 8-wide integrate when available
//! - Sleep settled ground bodies; wake on impulse only
//! Plus lean `InstanceSoa` fill for agent `burst_spawn` / scorecard.

pub mod acoustics;
pub mod anim_editor;
pub mod animation;
pub mod audio;
pub mod character_ai;
pub mod human_ai;
pub mod motion;
pub mod nav;
pub mod netcode;
pub mod physics;
pub mod physics_ext;
pub mod scene;
pub mod shooter;
pub mod survival;
pub mod vr;
pub mod weather;
pub mod world_partition;

use glam::Vec3;

pub use acoustics::{
    decode_ima_adpcm, encode_ima_adpcm, AcousticWorld, AudioMixer, HrtfSpatializer, MixerBus,
    ReverbZone,
};
pub use anim_editor::*;
pub use animation::{
    skin_vertices, AnimChannel, AnimationClip, AnimationPlayer, ChannelValues, Interpolation,
    Joint, JointPose, Skeleton, SkinnedVertex,
};
pub use audio::{
    decode_wav, encode_wav, synth_sfx, AudioEngine, AudioListener, AudioSource, SfxPreset,
};
pub use character_ai::{
    extract_root_motion, lock_feet_to_ground, AiPerception, AnimStateMachine, AnimTransition,
    BehaviorTree, Blackboard, BtNode, BtStatus, LayerMask, MorphTarget, MorphTargetRig,
    PerceivedTarget, SensorConfig, FACS_CHANNELS,
};
pub use human_ai::{
    apply_human_pose_overrides, HumanAgent, HumanAttention, HumanAutonomySystem,
    HumanBehaviorState, HumanPhysiology, HumanPoseDriver, SocialCallout, SocialCalloutKind,
    SoundStimulus, SoundStimulusKind,
};
pub use motion::{
    solve_fabrik, solve_two_bone_ik, ClothGrid, Inertializer, MotionDatabase, MotionFeature,
    MotionMatch, TwoBoneIkResult, VerletChain,
};
pub use nav::{
    lane_bake, path_stretch, simulate_follow, BakeObstacle, DirtyAabb, FlowField, GridNav,
    LaneBakeOpts, LaneBakeResult, NavMesh, NavPoint, PathFollower,
};
pub use netcode::{
    AudioCue, CameraKeyframe, ClientInput, EventCue, NetSession, QuantizedDelta, ReplicatedEntity,
    Sequencer, SequencerFrame, TransformKeyframe, TransformTrack, WeatherCue,
};
pub use physics::{BodyType, Collider, PhysicsWorld, RaycastHit, RigidBody, TriggerEvent, TriggerKind};
pub use physics_ext::{
    ccd_sweep_sphere, ccd_sweep_sphere_aabb, fracture_box_mesh, gjk_intersects,
    CharacterController, ConvexHullCollider, FractureShard, JointBody, JointConstraint, JointKind,
    JointSolver, ObstacleAabb, TriMeshCollider, TriRayHit, VehicleRig, WheelState,
};
pub use scene::{
    apply_colorblind_filter, Anchor, ColorblindMode, CompareOp, DualSenseHaptics, EditorCommand,
    EntityNode, FocusDir, GamepadKind, InputBinding, InputContext, InputSource, InputSystem,
    LocaleTable, LogicAction, LogicContext, LogicEdge, LogicGraph, LogicNode, LogicNodeKind,
    LogicTrigger, MathOpKind, ObjectPool, PrefabDef, PrefabNodeSpec, PrefabOverride, SceneGraph,
    UiLayoutEngine, UiNode, UiNodeKind, UiQuad, UndoStack,
};
pub use shooter::{
    ActiveProjectile, ArmorPlate, BallisticCollider, BallisticHit, BallisticSim, CoverNode,
    FireMode, HitRegTimeline, HitZone, HitboxCapsule, HitboxRig, LagCompHit, PlayerSnapshot,
    ProjectileSpec, RecoilSpring, SquadOrder, SuppressionState, SurfaceMaterial, TacticalAgent,
    TacticalSandbox, TacticalSquadAi, WeaponAttachments, WeaponInstance, WeaponSpec,
};
pub use survival::{
    ActiveCraft, BuildPiece, BuildPieceKind, BuildTier, BuildingGrid, ChunkDelta, ClothingLoadout,
    CraftingQueue, CraftingRecipe, HeatSource, InventoryGrid, ItemDef, ItemInstance, ResourceKind,
    ResourceNode, SurvivalWorld, ThermalCondition, VitalStats, WeatherSnapshot, WildlifeAgent,
    WildlifeSpecies, WildlifeState,
};
pub use vr::{
    compute_atw_reprojection, compute_stereo_eyes, compute_teleport_arc,
    solve_two_handed_vr_weapon, VrControllerState, VrEyeGaze, VrEyePose, VrFov, VrHandSide,
    VrHandSkeleton, VrHapticPulse, VrHeadsetPreset, VrHeadsetSpec, VrPose6D, VrSession,
    VrTeleportArc, VrTwoHandWeaponPose, VR_HAND_JOINT_COUNT,
};
pub use weather::{
    kelvin_to_rgb, LightningEvent, SolarState, TimeOfDay, WeatherPreset, WeatherProfile,
    WeatherSystem, WindField3D,
};
pub use world_partition::{decimate_mesh_lod, CellCoord, DecimatedMesh, PartitionDelta, WorldPartition};

pub const MAX_BODIES: usize = 4096;
pub const MAX_INSTANCES: usize = 20_000;

/// Covers world ≈ [-40, 40] at default cell=2.5 (agent yards / arenas).
const GRID: i32 = 32;
const GRID_U: usize = 32;
const GRID_CELLS: usize = GRID_U * GRID_U;
const GRID_ORIGIN: i32 = 16;
const SLEEP_SPEED_SQ: f32 = 0.16; // |v| < 0.4 (matches TS ground snap)
const WAKE_SEP: f32 = 1e-4;

#[derive(Clone, Debug)]
pub struct SoaStore {
    alive: Vec<u8>,
    sleep: Vec<u8>,
    entity_id: Vec<i32>,
    px: Vec<f32>,
    py: Vec<f32>,
    pz: Vec<f32>,
    vx: Vec<f32>,
    vy: Vec<f32>,
    vz: Vec<f32>,
    radius: Vec<f32>,
    inv_mass: Vec<f32>,
    cell: Vec<u16>,
    count: usize,
    free: Vec<usize>,
    /// Counting-sort scratch
    cell_start: Vec<u32>,
    cell_counts: Vec<u32>,
    sorted: Vec<u32>,
    /// Awake dynamic indices for the current step
    awake_list: Vec<u32>,
}

impl Default for SoaStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SoaStore {
    pub fn new() -> Self {
        Self {
            alive: vec![0; MAX_BODIES],
            sleep: vec![0; MAX_BODIES],
            entity_id: vec![0; MAX_BODIES],
            px: vec![0.0; MAX_BODIES],
            py: vec![0.0; MAX_BODIES],
            pz: vec![0.0; MAX_BODIES],
            vx: vec![0.0; MAX_BODIES],
            vy: vec![0.0; MAX_BODIES],
            vz: vec![0.0; MAX_BODIES],
            radius: vec![0.0; MAX_BODIES],
            inv_mass: vec![0.0; MAX_BODIES],
            cell: vec![0; MAX_BODIES],
            count: 0,
            free: Vec::new(),
            cell_start: vec![0; GRID_CELLS + 1],
            cell_counts: vec![0; GRID_CELLS],
            sorted: vec![0; MAX_BODIES],
            awake_list: Vec::with_capacity(MAX_BODIES),
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn clear(&mut self) {
        self.alive.fill(0);
        self.sleep.fill(0);
        self.count = 0;
        self.free.clear();
    }

    pub fn index_of(&self, entity_id: i32) -> Option<usize> {
        (0..self.count).find(|&i| self.alive[i] != 0 && self.entity_id[i] == entity_id)
    }

    pub fn free_entity(&mut self, entity_id: i32) {
        if let Some(i) = self.index_of(entity_id) {
            self.alive[i] = 0;
            self.sleep[i] = 0;
            self.free.push(i);
        }
    }

    pub fn alloc(
        &mut self,
        entity_id: i32,
        pos: Vec3,
        radius: f32,
        mass: f32,
    ) -> Result<usize, &'static str> {
        let i = self.free.pop().unwrap_or_else(|| {
            let i = self.count;
            self.count += 1;
            i
        });
        if i >= MAX_BODIES {
            return Err("SoaStore full");
        }
        self.alive[i] = 1;
        self.sleep[i] = 0;
        self.entity_id[i] = entity_id;
        self.px[i] = pos.x;
        self.py[i] = pos.y;
        self.pz[i] = pos.z;
        self.vx[i] = 0.0;
        self.vy[i] = 0.0;
        self.vz[i] = 0.0;
        self.radius[i] = radius;
        self.inv_mass[i] = if mass > 0.0 { 1.0 / mass } else { 0.0 };
        Ok(i)
    }

    pub fn impulse(&mut self, entity_id: i32, ix: f32, iy: f32, iz: f32) -> bool {
        let Some(i) = self.index_of(entity_id) else {
            return false;
        };
        let im = self.inv_mass[i];
        if im == 0.0 {
            return false;
        }
        self.sleep[i] = 0;
        self.vx[i] += ix * im;
        self.vy[i] += iy * im;
        self.vz[i] += iz * im;
        true
    }

    pub fn pos(&self, i: usize) -> Vec3 {
        Vec3::new(self.px[i], self.py[i], self.pz[i])
    }

    pub fn pos_of(&self, entity_id: i32) -> Option<Vec3> {
        self.index_of(entity_id).map(|i| self.pos(i))
    }

    pub fn inv_mass_of(&self, entity_id: i32) -> Option<f32> {
        self.index_of(entity_id).map(|i| self.inv_mass[i])
    }

    /// Wake + write position (joint constraint corrections).
    pub fn correct(&mut self, entity_id: i32, x: f32, y: f32, z: f32) -> bool {
        let Some(i) = self.index_of(entity_id) else {
            return false;
        };
        self.sleep[i] = 0;
        self.px[i] = x;
        self.py[i] = y;
        self.pz[i] = z;
        true
    }

    /// Visit alive bodies as (entity_id, x, y, z).
    pub fn for_each_alive(&self, mut f: impl FnMut(i32, f32, f32, f32)) {
        for i in 0..self.count {
            if self.alive[i] != 0 {
                f(self.entity_id[i], self.px[i], self.py[i], self.pz[i]);
            }
        }
    }

    pub fn alive_count(&self) -> usize {
        (0..self.count).filter(|&i| self.alive[i] != 0).count()
    }

    /// Gravity + integrate + ground + direct-grid broadphase. Returns narrowphase checks.
    pub fn step(
        &mut self,
        dt: f32,
        gravity: f32,
        bounce: f32,
        damping: f32,
        cell: f32,
    ) -> u32 {
        let n = self.count;
        if n == 0 {
            return 0;
        }
        let inv_cell = 1.0 / cell;

        let awake = self.integrate(n, dt, gravity, bounce, damping, inv_cell);
        if awake == 0 {
            return 0;
        }
        self.build_grid(n);
        self.solve_contacts(n)
    }

    /// Returns count of awake dynamic bodies after integrate.
    #[inline(always)]
    fn integrate(
        &mut self,
        n: usize,
        dt: f32,
        gravity: f32,
        bounce: f32,
        damping: f32,
        inv_cell: f32,
    ) -> u32 {
        #[cfg(target_arch = "x86_64")]
        {
            if is_x86_feature_detected!("avx2") {
                // Safety: AVX2 detected; buffers are MAX_BODIES-backed contiguous f32.
                unsafe {
                    return self.integrate_avx2(n, dt, gravity, bounce, damping, inv_cell);
                }
            }
        }
        self.integrate_scalar(n, dt, gravity, bounce, damping, inv_cell)
    }

    fn integrate_scalar(
        &mut self,
        n: usize,
        dt: f32,
        gravity: f32,
        bounce: f32,
        damping: f32,
        inv_cell: f32,
    ) -> u32 {
        let damp = 1.0 - damping;
        self.awake_list.clear();
        for i in 0..n {
            if self.alive[i] == 0 {
                continue;
            }
            if self.inv_mass[i] == 0.0 {
                self.cell[i] = pack_cell(self.px[i], self.pz[i], inv_cell);
                continue;
            }
            if self.sleep[i] != 0 {
                self.cell[i] = pack_cell(self.px[i], self.pz[i], inv_cell);
                continue;
            }
            self.vy[i] += gravity * dt;
            self.px[i] += self.vx[i] * dt;
            self.py[i] += self.vy[i] * dt;
            self.pz[i] += self.vz[i] * dt;
            let r = self.radius[i];
            if self.py[i] < r {
                self.py[i] = r;
                if self.vy[i] < 0.0 {
                    self.vy[i] *= -bounce;
                }
                self.vx[i] *= damp;
                self.vz[i] *= damp;
                if self.vy[i].abs() < 0.4 {
                    self.vy[i] = 0.0;
                }
                let spd = self.vx[i] * self.vx[i]
                    + self.vy[i] * self.vy[i]
                    + self.vz[i] * self.vz[i];
                if spd < SLEEP_SPEED_SQ {
                    self.vx[i] = 0.0;
                    self.vy[i] = 0.0;
                    self.vz[i] = 0.0;
                    self.sleep[i] = 1;
                    self.cell[i] = pack_cell(self.px[i], self.pz[i], inv_cell);
                    continue;
                }
            }
            self.awake_list.push(i as u32);
            self.cell[i] = pack_cell(self.px[i], self.pz[i], inv_cell);
        }
        self.awake_list.len() as u32
    }

    /// AVX2 path: 8-wide gravity+Euler for dynamic awake bodies; scalar for ground/sleep.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn integrate_avx2(
        &mut self,
        n: usize,
        dt: f32,
        gravity: f32,
        bounce: f32,
        damping: f32,
        inv_cell: f32,
    ) -> u32 {
        use std::arch::x86_64::*;
        let damp = 1.0 - damping;
        let gdt = gravity * dt;
        let v_dt = _mm256_set1_ps(dt);
        let v_gdt = _mm256_set1_ps(gdt);
        self.awake_list.clear();
        let mut i = 0usize;
        // Wide pass only when a full 8-block is dense+alive+dynamic+awake; else scalar.
        while i + 8 <= n {
            let mut mask = 0u8;
            for lane in 0..8 {
                let j = i + lane;
                if self.alive[j] != 0 && self.inv_mass[j] != 0.0 && self.sleep[j] == 0 {
                    mask |= 1 << lane;
                }
            }
            if mask == 0xFF {
                let px = _mm256_loadu_ps(self.px.as_ptr().add(i));
                let py = _mm256_loadu_ps(self.py.as_ptr().add(i));
                let pz = _mm256_loadu_ps(self.pz.as_ptr().add(i));
                let vx = _mm256_loadu_ps(self.vx.as_ptr().add(i));
                let mut vy = _mm256_loadu_ps(self.vy.as_ptr().add(i));
                let vz = _mm256_loadu_ps(self.vz.as_ptr().add(i));
                vy = _mm256_add_ps(vy, v_gdt);
                let npx = _mm256_add_ps(_mm256_mul_ps(vx, v_dt), px);
                let npy = _mm256_add_ps(_mm256_mul_ps(vy, v_dt), py);
                let npz = _mm256_add_ps(_mm256_mul_ps(vz, v_dt), pz);
                _mm256_storeu_ps(self.px.as_mut_ptr().add(i), npx);
                _mm256_storeu_ps(self.py.as_mut_ptr().add(i), npy);
                _mm256_storeu_ps(self.pz.as_mut_ptr().add(i), npz);
                _mm256_storeu_ps(self.vy.as_mut_ptr().add(i), vy);
                for lane in 0..8 {
                    let j = i + lane;
                    let r = self.radius[j];
                    if self.py[j] < r {
                        self.py[j] = r;
                        if self.vy[j] < 0.0 {
                            self.vy[j] *= -bounce;
                        }
                        self.vx[j] *= damp;
                        self.vz[j] *= damp;
                        if self.vy[j].abs() < 0.4 {
                            self.vy[j] = 0.0;
                        }
                        let spd = self.vx[j] * self.vx[j]
                            + self.vy[j] * self.vy[j]
                            + self.vz[j] * self.vz[j];
                        if spd < SLEEP_SPEED_SQ {
                            self.vx[j] = 0.0;
                            self.vy[j] = 0.0;
                            self.vz[j] = 0.0;
                            self.sleep[j] = 1;
                            self.cell[j] = pack_cell(self.px[j], self.pz[j], inv_cell);
                            continue;
                        }
                    }
                    self.awake_list.push(j as u32);
                    self.cell[j] = pack_cell(self.px[j], self.pz[j], inv_cell);
                }
                i += 8;
            } else {
                self.integrate_one(i, dt, gravity, bounce, damp, inv_cell);
                i += 1;
            }
        }
        while i < n {
            self.integrate_one(i, dt, gravity, bounce, damp, inv_cell);
            i += 1;
        }
        self.awake_list.len() as u32
    }

    #[inline(always)]
    fn integrate_one(
        &mut self,
        i: usize,
        dt: f32,
        gravity: f32,
        bounce: f32,
        damp: f32,
        inv_cell: f32,
    ) {
        if self.alive[i] == 0 {
            return;
        }
        if self.inv_mass[i] == 0.0 || self.sleep[i] != 0 {
            self.cell[i] = pack_cell(self.px[i], self.pz[i], inv_cell);
            return;
        }
        self.vy[i] += gravity * dt;
        self.px[i] += self.vx[i] * dt;
        self.py[i] += self.vy[i] * dt;
        self.pz[i] += self.vz[i] * dt;
        let r = self.radius[i];
        if self.py[i] < r {
            self.py[i] = r;
            if self.vy[i] < 0.0 {
                self.vy[i] *= -bounce;
            }
            self.vx[i] *= damp;
            self.vz[i] *= damp;
            if self.vy[i].abs() < 0.4 {
                self.vy[i] = 0.0;
            }
            let spd =
                self.vx[i] * self.vx[i] + self.vy[i] * self.vy[i] + self.vz[i] * self.vz[i];
            if spd < SLEEP_SPEED_SQ {
                self.vx[i] = 0.0;
                self.vy[i] = 0.0;
                self.vz[i] = 0.0;
                self.sleep[i] = 1;
                self.cell[i] = pack_cell(self.px[i], self.pz[i], inv_cell);
                return;
            }
        }
        self.awake_list.push(i as u32);
        self.cell[i] = pack_cell(self.px[i], self.pz[i], inv_cell);
    }

    fn build_grid(&mut self, n: usize) {
        self.cell_counts.fill(0);
        for i in 0..n {
            if self.alive[i] == 0 {
                continue;
            }
            let c = self.cell[i] as usize;
            self.cell_counts[c] += 1;
        }
        let mut sum = 0u32;
        for c in 0..GRID_CELLS {
            self.cell_start[c] = sum;
            sum += self.cell_counts[c];
        }
        self.cell_start[GRID_CELLS] = sum;
        // reuse cell_counts as write cursors
        self.cell_counts.fill(0);
        for i in 0..n {
            if self.alive[i] == 0 {
                continue;
            }
            let c = self.cell[i] as usize;
            let slot = self.cell_start[c] + self.cell_counts[c];
            self.cell_counts[c] += 1;
            self.sorted[slot as usize] = i as u32;
        }
    }

    fn solve_contacts(&mut self, _n: usize) -> u32 {
        let mut checks = 0u32;
        let awake_n = self.awake_list.len();
        for ai in 0..awake_n {
            let i = self.awake_list[ai] as usize;
            let base = self.cell[i] as i32;
            let gx = base % GRID;
            let gz = base / GRID;
            let ri = self.radius[i];
            let pix = self.px[i];
            let piy = self.py[i];
            let piz = self.pz[i];
            for oz in -1..=1 {
                let nz = gz + oz;
                if (nz as u32) >= GRID as u32 {
                    continue;
                }
                for ox in -1..=1 {
                    let nx = gx + ox;
                    if (nx as u32) >= GRID as u32 {
                        continue;
                    }
                    let ci = (nz as usize) * GRID_U + nx as usize;
                    let a = self.cell_start[ci] as usize;
                    let b = self.cell_start[ci + 1] as usize;
                    for s in a..b {
                        let j = unsafe { *self.sorted.get_unchecked(s) as usize };
                        if j <= i {
                            continue;
                        }
                        checks += 1;
                        let dx = pix - self.px[j];
                        let dz = piz - self.pz[j];
                        let rr = ri + self.radius[j];
                        let dist_xz_sq = dx * dx + dz * dz;
                        if dist_xz_sq >= rr * rr {
                            continue;
                        }
                        let dy = piy - self.py[j];
                        if dy.abs() >= rr {
                            continue;
                        }
                        let dist = dist_xz_sq.sqrt().max(1e-4);
                        let sep = (rr - dist) * 0.5;
                        if sep <= WAKE_SEP {
                            continue;
                        }
                        let scale = sep / dist;
                        let sx = dx * scale;
                        let sz = dz * scale;
                        // Positional soft-sep must not wake sleepers (avoids gravity micro-jitter).
                        self.px[i] += sx;
                        self.pz[i] += sz;
                        if self.inv_mass[j] > 0.0 {
                            self.px[j] -= sx;
                            self.pz[j] -= sz;
                        }
                    }
                }
            }
        }
        checks
    }
}

#[inline(always)]
fn pack_cell(x: f32, z: f32, inv_cell: f32) -> u16 {
    let cx = (x * inv_cell).floor() as i32;
    let cz = (z * inv_cell).floor() as i32;
    cell_index(cx, cz).unwrap_or(0) as u16
}

#[inline(always)]
fn cell_index(cx: i32, cz: i32) -> Option<usize> {
    let gx = cx + GRID_ORIGIN;
    let gz = cz + GRID_ORIGIN;
    if (gx as u32) >= GRID as u32 || (gz as u32) >= GRID as u32 {
        return None;
    }
    Some((gz as usize) * GRID_U + gx as usize)
}

/// Agent burst crowd — dense SoA bases + packed TRS matrices (column-major 4×4).
/// No entity registry, no GPU; mirrors browser `InstancedField` layout for parity benches.
#[derive(Clone, Debug)]
pub struct InstanceSoa {
    capacity: usize,
    count: usize,
    px: Vec<f32>,
    py: Vec<f32>,
    pz: Vec<f32>,
    scale: Vec<f32>,
    yaw: Vec<f32>,
    phase: Vec<f32>,
    speed: Vec<f32>,
    /// count × 16 column-major matrices
    mat: Vec<f32>,
    /// count × 3 RGB
    color: Vec<f32>,
}

impl Default for InstanceSoa {
    fn default() -> Self {
        Self::with_capacity(MAX_INSTANCES)
    }
}

impl InstanceSoa {
    pub fn with_capacity(capacity: usize) -> Self {
        let capacity = capacity.min(MAX_INSTANCES).max(1);
        Self {
            capacity,
            count: 0,
            px: vec![0.0; capacity],
            py: vec![0.0; capacity],
            pz: vec![0.0; capacity],
            scale: vec![0.0; capacity],
            yaw: vec![0.0; capacity],
            phase: vec![0.0; capacity],
            speed: vec![0.0; capacity],
            mat: vec![0.0; capacity * 16],
            color: vec![0.0; capacity * 3],
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn clear(&mut self) {
        self.count = 0;
    }

    /// Pack N instances in a ring. Writes SoA bases + matrices + warm-band colors.
    pub fn fill(&mut self, n: u32, radius: f32) -> usize {
        let count = (n as usize).min(self.capacity);
        self.count = count;
        if count == 0 {
            return 0;
        }
        let radius = radius.clamp(2.0, 80.0);
        let inv = 1.0 / count as f32;
        let two_pi = std::f32::consts::TAU;
        for i in 0..count {
            let a = i as f32 * inv * two_pi;
            let r = radius * (0.35 + ((i.wrapping_mul(417)) % 100) as f32 * 0.01);
            let x = a.cos() * r;
            let z = a.sin() * r;
            let y = 0.6 + ((i.wrapping_mul(91)) % 40) as f32 * 0.05;
            let s = 0.55 + ((i.wrapping_mul(53)) % 50) as f32 * 0.0125;
            self.px[i] = x;
            self.py[i] = y;
            self.pz[i] = z;
            self.scale[i] = s;
            self.yaw[i] = a;
            self.phase[i] = ((i.wrapping_mul(19)) % 100) as f32 * 0.0625;
            self.speed[i] = 0.6 + ((i.wrapping_mul(7)) % 40) as f32 * 0.025;

            let cy = a.cos();
            let sy = a.sin();
            let o = i << 4;
            // Y-rotation × uniform scale (column-major)
            self.mat[o] = s * cy;
            self.mat[o + 1] = 0.0;
            self.mat[o + 2] = -s * sy;
            self.mat[o + 3] = 0.0;
            self.mat[o + 4] = 0.0;
            self.mat[o + 5] = s;
            self.mat[o + 6] = 0.0;
            self.mat[o + 7] = 0.0;
            self.mat[o + 8] = s * sy;
            self.mat[o + 9] = 0.0;
            self.mat[o + 10] = s * cy;
            self.mat[o + 11] = 0.0;
            self.mat[o + 12] = x;
            self.mat[o + 13] = y;
            self.mat[o + 14] = z;
            self.mat[o + 15] = 1.0;

            // Cheap warm-band RGB (matches TS HSL band ~0.08–0.16 hue)
            let t = i as f32 * inv;
            let c = i * 3;
            self.color[c] = 0.55 + t * 0.25;
            self.color[c + 1] = 0.42 + t * 0.08;
            self.color[c + 2] = 0.28;
        }
        count
    }

    pub fn matrix_slice(&self) -> &[f32] {
        &self.mat[..self.count * 16]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alloc_and_step() {
        let mut s = SoaStore::new();
        s.alloc(1, Vec3::new(0.0, 2.0, 0.0), 0.5, 1.0).unwrap();
        s.alloc(2, Vec3::new(1.0, 2.0, 0.0), 0.5, 1.0).unwrap();
        let _ = s.step(1.0 / 60.0, -18.0, 0.35, 0.12, 2.5);
        assert!(s.pos(0).y <= 2.0);
        assert_eq!(s.count(), 2);
    }

    #[test]
    fn impulse_wakes() {
        let mut s = SoaStore::new();
        s.alloc(7, Vec3::new(0.0, 0.5, 0.0), 0.5, 1.0).unwrap();
        for _ in 0..30 {
            let _ = s.step(1.0 / 60.0, -18.0, 0.35, 0.12, 2.5);
        }
        assert!(s.impulse(7, 0.0, 5.0, 0.0));
        assert_eq!(s.sleep[0], 0);
    }

    #[test]
    fn instance_fill_5k() {
        let mut field = InstanceSoa::default();
        assert_eq!(field.fill(5000, 20.0), 5000);
        assert_eq!(field.count(), 5000);
        assert_eq!(field.matrix_slice().len(), 5000 * 16);
        assert!(field.mat[15].abs() > 0.0);
        field.clear();
        assert_eq!(field.count(), 0);
    }
}
