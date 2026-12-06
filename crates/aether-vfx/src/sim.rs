//! Deterministic seeded CPU reference particle simulator for validation, testing, and thumbnails.
//!
//! Uses a Structure-of-Arrays (SoA) per-emitter layout mirroring GPU compute storage buffers,
//! a fixed SplitMix64 PRNG seeded from [`VfxAsset::seed`], and an FNV-1a 64-bit state hash
//! for bit-identical determinism regression tests.

use crate::bridge::{CpuBillboardBridge, CpuStreakBridge, GpuParticleStateLayout};
use crate::model::{
    BlendMode, DeterminismMode, EmitterShape, EventTrigger, InitModule, LodLevel,
    OffscreenBehavior, PlatformTier, RenderModule, SpawnModule, SpriteAlignment, UpdateModule,
    VelocityMode, VfxAsset, MAX_CPU_BILLBOARDS, MAX_CPU_STREAKS,
};
use std::collections::BTreeMap;
use std::f32::consts::TAU;

/// Configuration for running [`VfxSimulator`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SimConfig {
    /// Simulation step duration in seconds (ignored when `FixedTimestep` overrides or used as frame step).
    pub dt_sec: f32,
    /// Camera distance from system origin in meters (drives LOD & distance culling).
    pub camera_distance_m: f32,
    /// Hardware platform tier (scales spawn budgets when `apply_platform_scale` is true).
    pub platform_tier: PlatformTier,
    /// Apply `platform_tier.limits().default_spawn_scale` to spawn rates.
    pub apply_platform_scale: bool,
    /// Whether the system AABB is inside the camera frustum.
    pub in_frustum: bool,
    /// Global gore setting; when `false`, toggleable gore presets emit zero particles.
    pub gore_enabled: bool,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            dt_sec: 1.0 / 60.0,
            camera_distance_m: 8.0,
            platform_tier: PlatformTier::Pc,
            apply_platform_scale: false,
            in_frustum: true,
            gore_enabled: true,
        }
    }
}

/// Per-frame telemetry emitted by [`VfxSimulator::step`].
#[derive(Clone, Debug, PartialEq)]
pub struct FrameStats {
    /// Zero-based frame index.
    pub frame: u32,
    /// Elapsed simulation time in seconds (excluding warmup).
    pub time_sec: f32,
    /// Total simultaneous live particles across all emitters.
    pub total_alive: u32,
    /// Live particle count per emitter (in asset declaration order).
    pub per_emitter_alive: Vec<u32>,
    /// Particles spawned during this step.
    pub spawned_this_frame: u32,
    /// Particles killed during this step.
    pub killed_this_frame: u32,
    /// Sub-emitter events emitted during this step.
    pub events_emitted: u32,
    /// Collisions resolved during this step.
    pub collisions: u32,
    /// Tight world/local AABB min corner of all live particles, if any are alive.
    pub bounds_min: Option<[f32; 3]>,
    /// Tight world/local AABB max corner of all live particles, if any are alive.
    pub bounds_max: Option<[f32; 3]>,
    /// Conservative local overdraw layer estimate from projected sprite areas over AABB face area.
    pub estimated_overdraw_layers: f32,
}

/// Aggregated report returned by [`VfxSimulator::run_frames`].
#[derive(Clone, Debug, PartialEq)]
pub struct SimSummary {
    /// Per-frame statistics for every executed frame.
    pub frames: Vec<FrameStats>,
    /// Peak simultaneous particle count observed across the run.
    pub peak_particles: u32,
    /// Cumulative particles spawned across all frames (excluding warmup).
    pub total_spawned: u64,
    /// Overall AABB min corner across the entire run.
    pub overall_bounds_min: Option<[f32; 3]>,
    /// Overall AABB max corner across the entire run.
    pub overall_bounds_max: Option<[f32; 3]>,
    /// Active LOD index at the end of the run (`None` if asset has no LOD levels or was culled).
    pub active_lod_index: Option<usize>,
    /// True if distance or frustum culling suppressed the system.
    pub culled: bool,
    /// True if `gore_enabled == false` suppressed a toggleable gore asset.
    pub gore_suppressed: bool,
    /// Deterministic FNV-1a 64-bit hash of the full simulation trajectory.
    pub determinism_hash: u64,
}

/// Deterministic software-rendered RGBA8 thumbnail produced from a live simulator state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThumbnailImage {
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Row-major RGBA8 pixels (`width * height * 4` bytes).
    pub rgba8: Vec<u8>,
    /// Number of pixels with non-zero alpha or radiance.
    pub non_empty_pixels: u32,
    /// Deterministic FNV-1a 64-bit hash of `rgba8`.
    pub pixel_hash: u64,
}

#[derive(Clone, Debug)]
struct QueuedEvent {
    position: [f32; 3],
    velocity: [f32; 3],
}

#[derive(Clone, Debug)]
struct BurstTracker {
    fired_cycles: u32,
}

/// SoA particle storage for one emitter.
#[derive(Clone, Debug)]
struct EmitterState {
    rng: SplitMix64,
    spawn_acc: f32,
    burst_trackers: Vec<BurstTracker>,
    positions: Vec<[f32; 3]>,
    velocities: Vec<[f32; 3]>,
    base_colors: Vec<[f32; 4]>,
    eval_colors: Vec<[f32; 4]>,
    base_sizes: Vec<f32>,
    eval_sizes: Vec<f32>,
    rotations_deg: Vec<f32>,
    angular_vels_deg: Vec<f32>,
    ages: Vec<f32>,
    lifetimes: Vec<f32>,
    masses: Vec<f32>,
    age_event_fired: Vec<u32>,
    trails: Vec<Vec<[f32; 3]>>,
}

impl EmitterState {
    fn new(seed: u64, burst_count: usize, cap: usize) -> Self {
        let reserve = cap.min(4_096);
        Self {
            rng: SplitMix64::new(seed),
            spawn_acc: 0.0,
            burst_trackers: vec![BurstTracker { fired_cycles: 0 }; burst_count],
            positions: Vec::with_capacity(reserve),
            velocities: Vec::with_capacity(reserve),
            base_colors: Vec::with_capacity(reserve),
            eval_colors: Vec::with_capacity(reserve),
            base_sizes: Vec::with_capacity(reserve),
            eval_sizes: Vec::with_capacity(reserve),
            rotations_deg: Vec::with_capacity(reserve),
            angular_vels_deg: Vec::with_capacity(reserve),
            ages: Vec::with_capacity(reserve),
            lifetimes: Vec::with_capacity(reserve),
            masses: Vec::with_capacity(reserve),
            age_event_fired: Vec::with_capacity(reserve),
            trails: Vec::with_capacity(reserve),
        }
    }

    fn len(&self) -> usize {
        self.positions.len()
    }

    fn clear_particles(&mut self) {
        self.positions.clear();
        self.velocities.clear();
        self.base_colors.clear();
        self.eval_colors.clear();
        self.base_sizes.clear();
        self.eval_sizes.clear();
        self.rotations_deg.clear();
        self.angular_vels_deg.clear();
        self.ages.clear();
        self.lifetimes.clear();
        self.masses.clear();
        self.age_event_fired.clear();
        self.trails.clear();
    }

    fn swap_remove(&mut self, i: usize) {
        self.positions.swap_remove(i);
        self.velocities.swap_remove(i);
        self.base_colors.swap_remove(i);
        self.eval_colors.swap_remove(i);
        self.base_sizes.swap_remove(i);
        self.eval_sizes.swap_remove(i);
        self.rotations_deg.swap_remove(i);
        self.angular_vels_deg.swap_remove(i);
        self.ages.swap_remove(i);
        self.lifetimes.swap_remove(i);
        self.masses.swap_remove(i);
        self.age_event_fired.swap_remove(i);
        if !self.trails.is_empty() {
            self.trails.swap_remove(i);
        }
    }
}

/// Deterministic CPU reference particle simulator for a [`VfxAsset`].
#[derive(Clone, Debug)]
pub struct VfxSimulator {
    asset: VfxAsset,
    config: SimConfig,
    emitters: Vec<EmitterState>,
    frame: u32,
    time_sec: f32,
    active_lod: Option<usize>,
    pending_events: BTreeMap<String, Vec<QueuedEvent>>,
}

impl VfxSimulator {
    /// Construct a new simulator from `asset` and `config`, executing `asset.warmup_sec` if > 0.
    pub fn new(asset: VfxAsset, config: SimConfig) -> Self {
        let emitters = asset
            .emitters
            .iter()
            .enumerate()
            .map(|(idx, em)| {
                let burst_count = em
                    .stages
                    .spawn
                    .iter()
                    .filter(|s| matches!(s, SpawnModule::Burst { .. }))
                    .count();
                let seed = asset
                    .seed
                    .wrapping_add((idx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
                    ^ (em.seed_offset as u64);
                EmitterState::new(seed, burst_count, em.max_particles as usize)
            })
            .collect();

        let mut sim = Self {
            asset,
            config,
            emitters,
            frame: 0,
            time_sec: 0.0,
            active_lod: None,
            pending_events: BTreeMap::new(),
        };

        // Pre-roll warmup for continuous loops (fire, rain, snow, portal, dust motes).
        if sim.asset.warmup_sec > 0.0 && sim.asset.warmup_sec.is_finite() {
            let step_dt = sim.effective_dt();
            let warmup_steps = ((sim.asset.warmup_sec / step_dt).ceil() as u32).min(600);
            for _ in 0..warmup_steps {
                sim.step_internal(step_dt);
            }
            // Reset reported clock/frame counter after warmup while keeping live particles.
            sim.frame = 0;
            sim.time_sec = 0.0;
        }

        sim
    }

    /// Borrow the underlying [`VfxAsset`].
    pub fn asset(&self) -> &VfxAsset {
        &self.asset
    }

    /// Current live particle count across all emitters.
    pub fn total_alive(&self) -> u32 {
        self.emitters.iter().map(|e| e.len() as u32).sum()
    }

    /// Update camera distance dynamically (e.g. for LOD hysteresis testing).
    pub fn set_camera_distance(&mut self, distance_m: f32) {
        self.config.camera_distance_m = distance_m;
    }

    /// Update frustum visibility dynamically.
    pub fn set_in_frustum(&mut self, in_frustum: bool) {
        self.config.in_frustum = in_frustum;
    }

    /// Select active LOD index using hysteresis against previous LOD.
    pub fn active_lod_index(&self) -> Option<usize> {
        self.active_lod
    }

    fn effective_dt(&self) -> f32 {
        match self.asset.determinism {
            DeterminismMode::FixedTimestep { dt_sec } if dt_sec.is_finite() && dt_sec > 0.0 => {
                dt_sec
            }
            _ => self.config.dt_sec.clamp(1.0 / 240.0, 0.1),
        }
    }

    fn is_gore_suppressed(&self) -> bool {
        !self.config.gore_enabled
            && self.asset.content_flags.gore
            && self.asset.content_flags.toggleable
    }

    fn resolve_lod(&mut self) -> (bool, Option<LodLevel>) {
        let d = self.config.camera_distance_m;
        if d > self.asset.lod.culling.max_distance_m {
            self.active_lod = None;
            return (true, None);
        }
        if !self.config.in_frustum && self.asset.lod.culling.frustum_cull {
            match self.asset.lod.culling.offscreen_behavior {
                OffscreenBehavior::Cull => {
                    for e in &mut self.emitters {
                        e.clear_particles();
                    }
                    self.active_lod = None;
                    return (true, None);
                }
                OffscreenBehavior::Pause => {
                    return (true, None);
                }
                OffscreenBehavior::ContinueLowRate => {}
            }
        }
        if self.asset.lod.levels.is_empty() {
            self.active_lod = None;
            return (false, None);
        }

        // Hysteresis check: remain in previous LOD if inside [prev_min - h, prev_max + h].
        if let Some(prev_idx) = self.active_lod {
            if let Some(prev) = self.asset.lod.levels.get(prev_idx) {
                let lower = if prev_idx == 0 {
                    0.0
                } else {
                    (self.asset.lod.levels[prev_idx - 1].max_distance_m - prev.hysteresis_m)
                        .max(0.0)
                };
                let upper = (prev.max_distance_m + prev.hysteresis_m)
                    .min(self.asset.lod.culling.max_distance_m);
                if d >= lower && d <= upper {
                    return (false, Some(*prev));
                }
            }
        }

        for (i, lvl) in self.asset.lod.levels.iter().enumerate() {
            if d <= lvl.max_distance_m {
                self.active_lod = Some(i);
                return (false, Some(*lvl));
            }
        }
        let last_idx = self.asset.lod.levels.len() - 1;
        self.active_lod = Some(last_idx);
        (false, Some(self.asset.lod.levels[last_idx]))
    }

    /// Advance the simulation by one frame and return [`FrameStats`].
    pub fn step(&mut self) -> FrameStats {
        let dt = self.effective_dt();
        self.step_internal(dt)
    }

    fn step_internal(&mut self, dt: f32) -> FrameStats {
        let frame_idx = self.frame;
        if self.is_gore_suppressed() {
            for e in &mut self.emitters {
                e.clear_particles();
            }
            self.frame += 1;
            self.time_sec += dt;
            return FrameStats {
                frame: frame_idx,
                time_sec: self.time_sec,
                total_alive: 0,
                per_emitter_alive: vec![0; self.emitters.len()],
                spawned_this_frame: 0,
                killed_this_frame: 0,
                events_emitted: 0,
                collisions: 0,
                bounds_min: None,
                bounds_max: None,
                estimated_overdraw_layers: 0.0,
            };
        }

        let (culled, lod_level) = self.resolve_lod();
        if culled {
            self.frame += 1;
            self.time_sec += dt;
            let per_em: Vec<u32> = self.emitters.iter().map(|e| e.len() as u32).collect();
            let total_alive: u32 = per_em.iter().sum();
            let (bmin, bmax, overdraw) = self.compute_bounds_and_overdraw();
            return FrameStats {
                frame: frame_idx,
                time_sec: self.time_sec,
                total_alive,
                per_emitter_alive: per_em,
                spawned_this_frame: 0,
                killed_this_frame: 0,
                events_emitted: 0,
                collisions: 0,
                bounds_min: bmin,
                bounds_max: bmax,
                estimated_overdraw_layers: overdraw,
            };
        }

        let mut spawn_scale = lod_level.map_or(1.0, |l| l.spawn_rate_scale);
        let cap_scale = lod_level.map_or(1.0, |l| l.max_particles_scale);
        let disable_sub = lod_level.is_some_and(|l| l.disable_sub_emitters);
        let disable_col = lod_level.is_some_and(|l| l.disable_collision);
        if self.config.apply_platform_scale {
            spawn_scale *= self.config.platform_tier.limits().default_spawn_scale;
        }
        if !self.config.in_frustum
            && self.asset.lod.culling.frustum_cull
            && self.asset.lod.culling.offscreen_behavior == OffscreenBehavior::ContinueLowRate
        {
            spawn_scale *= 0.25;
        }

        let prev_time = self.time_sec;
        self.time_sec += dt;
        let cur_time = self.time_sec;
        let duration = self.asset.duration_sec.max(1.0e-4);
        let emitter_time = if self.asset.looping {
            cur_time % duration
        } else {
            cur_time
        };
        let norm_em_time = (emitter_time / duration).clamp(0.0, 1.0);
        let active_emitting = self.asset.looping || prev_time <= duration;

        let system_cap = ((self.asset.lod.max_particles_total as f32 * cap_scale).ceil() as u32)
            .max(1)
            .min(self.asset.lod.max_particles_total);

        let mut spawned_this_frame = 0u32;
        let mut killed_this_frame = 0u32;
        let mut events_emitted = 0u32;
        let mut collisions = 0u32;

        // Consume events from previous frame (and allow intra-frame cascade in emitter declaration order).
        let mut events_this_frame = std::mem::take(&mut self.pending_events);
        let mut next_frame_events: BTreeMap<String, Vec<QueuedEvent>> = BTreeMap::new();

        for idx in 0..self.asset.emitters.len() {
            let em_def = self.asset.emitters[idx].clone();
            if !em_def.enabled {
                continue;
            }
            let has_ribbon = em_def
                .stages
                .render
                .iter()
                .any(|r| matches!(r, RenderModule::Ribbon { .. }));
            let ribbon_params = em_def.stages.render.iter().find_map(|r| match r {
                RenderModule::Ribbon {
                    max_segments,
                    min_segment_distance,
                    ..
                } => Some((*max_segments as usize, *min_segment_distance)),
                _ => None,
            });

            let em_cap = ((em_def.max_particles as f32 * cap_scale).ceil() as usize)
                .max(1)
                .min(em_def.max_particles as usize);

            // Stage 1: Spawn
            let mut spawn_requests: Vec<Option<QueuedEvent>> = Vec::new();
            let mut burst_slot = 0usize;
            for sm in &em_def.stages.spawn {
                match sm {
                    SpawnModule::Rate { rate_per_sec } => {
                        if active_emitting {
                            let st = &mut self.emitters[idx];
                            st.spawn_acc += *rate_per_sec * spawn_scale * dt;
                            let n = st.spawn_acc.floor() as usize;
                            st.spawn_acc -= n as f32;
                            for _ in 0..n {
                                spawn_requests.push(None);
                            }
                        }
                    }
                    SpawnModule::RateCurve { curve, scale } => {
                        if active_emitting {
                            let rate = curve.sample(norm_em_time).max(0.0) * *scale;
                            let st = &mut self.emitters[idx];
                            st.spawn_acc += rate * spawn_scale * dt;
                            let n = st.spawn_acc.floor() as usize;
                            st.spawn_acc -= n as f32;
                            for _ in 0..n {
                                spawn_requests.push(None);
                            }
                        }
                    }
                    SpawnModule::Burst {
                        time_sec,
                        count,
                        count_max,
                        cycles,
                        interval_sec,
                        probability,
                    } => {
                        let tracker_idx = burst_slot;
                        burst_slot += 1;
                        let st = &mut self.emitters[idx];
                        // Reset burst trackers on loop wrap
                        if self.asset.looping && (cur_time % duration) < (prev_time % duration) {
                            st.burst_trackers[tracker_idx].fired_cycles = 0;
                        }
                        while st.burst_trackers[tracker_idx].fired_cycles < *cycles {
                            let k = st.burst_trackers[tracker_idx].fired_cycles;
                            let fire_t = *time_sec + (k as f32) * *interval_sec;
                            if emitter_time + 1.0e-6 >= fire_t {
                                st.burst_trackers[tracker_idx].fired_cycles += 1;
                                if st.rng.next_f32() <= *probability {
                                    let hi = count_max.unwrap_or(*count).max(*count);
                                    let raw_n = if hi > *count {
                                        *count + (st.rng.next_u32() % (hi - *count + 1))
                                    } else {
                                        *count
                                    };
                                    let scaled_n = ((raw_n as f32 * spawn_scale).round() as usize)
                                        .max(if spawn_scale > 0.0 { 1 } else { 0 });
                                    for _ in 0..scaled_n {
                                        spawn_requests.push(None);
                                    }
                                }
                            } else {
                                break;
                            }
                        }
                    }
                    SpawnModule::OnEvent {
                        event_name,
                        count,
                        inherit_position,
                        inherit_velocity_scale,
                    } => {
                        if !disable_sub {
                            if let Some(ev_list) = events_this_frame.get(event_name) {
                                for ev in ev_list {
                                    let n = ((*count as f32 * spawn_scale).round() as usize)
                                        .max(if spawn_scale > 0.0 { 1 } else { 0 });
                                    for _ in 0..n {
                                        let payload = QueuedEvent {
                                            position: if *inherit_position {
                                                ev.position
                                            } else {
                                                em_def.origin
                                            },
                                            velocity: [
                                                ev.velocity[0] * *inherit_velocity_scale,
                                                ev.velocity[1] * *inherit_velocity_scale,
                                                ev.velocity[2] * *inherit_velocity_scale,
                                            ],
                                        };
                                        spawn_requests.push(Some(payload));
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Stage 2: Init newly spawned particles up to emitter + system cap
            let current_total = self.total_alive();
            let mut global_room = system_cap.saturating_sub(current_total) as usize;
            let st = &mut self.emitters[idx];
            let mut per_event_frame_counts: BTreeMap<String, u32> = BTreeMap::new();

            for req in spawn_requests {
                if st.len() >= em_cap || global_room == 0 {
                    break;
                }
                let (mut pos, normal) = sample_shape(&em_def.shape, em_def.origin, &mut st.rng);
                let mut vel = [0.0f32; 3];
                if let Some(ev) = req {
                    pos = ev.position;
                    vel = ev.velocity;
                }

                let life = em_def.lifetime.sample(st.rng.next_f32()).max(0.01);
                let mut age = 0.0f32;
                let mut color = [1.0f32; 4];
                let mut size = 0.05f32;
                let mut rot = 0.0f32;
                let mut ang_vel = 0.0f32;
                let mut mass = 1.0f32;

                for im in &em_def.stages.init {
                    match im {
                        InitModule::PositionOffset { min, max } => {
                            pos[0] += lerp(min[0], max[0], st.rng.next_f32());
                            pos[1] += lerp(min[1], max[1], st.rng.next_f32());
                            pos[2] += lerp(min[2], max[2], st.rng.next_f32());
                        }
                        InitModule::InitialVelocity { mode } => {
                            let dv = sample_velocity(mode, normal, &mut st.rng);
                            vel[0] += dv[0];
                            vel[1] += dv[1];
                            vel[2] += dv[2];
                        }
                        InitModule::InitialColor { rgba, rgba_max } => {
                            if let Some(hi) = rgba_max {
                                let t = st.rng.next_f32();
                                color = [
                                    lerp(rgba[0], hi[0], t),
                                    lerp(rgba[1], hi[1], t),
                                    lerp(rgba[2], hi[2], t),
                                    lerp(rgba[3], hi[3], t),
                                ];
                            } else {
                                color = *rgba;
                            }
                        }
                        InitModule::InitialSize { min, max, .. } => {
                            size = lerp(*min, *max, st.rng.next_f32()).max(1.0e-4);
                        }
                        InitModule::InitialRotation {
                            angle_min_deg,
                            angle_max_deg,
                            angular_velocity_min_deg,
                            angular_velocity_max_deg,
                        } => {
                            rot = lerp(*angle_min_deg, *angle_max_deg, st.rng.next_f32());
                            ang_vel = lerp(
                                *angular_velocity_min_deg,
                                *angular_velocity_max_deg,
                                st.rng.next_f32(),
                            );
                        }
                        InitModule::InitialAge {
                            min_normalized,
                            max_normalized,
                        } => {
                            let frac = lerp(*min_normalized, *max_normalized, st.rng.next_f32())
                                .clamp(0.0, 0.99);
                            age = frac * life;
                        }
                        InitModule::Mass { min, max } => {
                            mass = lerp(*min, *max, st.rng.next_f32()).max(1.0e-4);
                        }
                    }
                }

                st.positions.push(pos);
                st.velocities.push(vel);
                st.base_colors.push(color);
                st.eval_colors.push(color);
                st.base_sizes.push(size);
                st.eval_sizes.push(size);
                st.rotations_deg.push(rot);
                st.angular_vels_deg.push(ang_vel);
                st.ages.push(age);
                st.lifetimes.push(life);
                st.masses.push(mass);
                st.age_event_fired.push(0);
                if has_ribbon {
                    st.trails.push(vec![pos]);
                }

                spawned_this_frame += 1;
                global_room -= 1;

                // OnSpawn events
                if !disable_sub {
                    for um in &em_def.stages.update {
                        if let UpdateModule::EmitEvent {
                            trigger: EventTrigger::OnSpawn,
                            event_name,
                            max_events_per_frame,
                        } = um
                        {
                            if emit_capped(
                                event_name,
                                *max_events_per_frame,
                                &mut per_event_frame_counts,
                                &mut events_this_frame,
                                &mut next_frame_events,
                                pos,
                                vel,
                            ) {
                                events_emitted += 1;
                            }
                        }
                    }
                }
            }

            // Stage 3: Update live particles
            let mut i = 0usize;
            while i < st.len() {
                let prev_u = (st.ages[i] / st.lifetimes[i]).clamp(0.0, 1.0);
                st.ages[i] += dt;
                if st.ages[i] >= st.lifetimes[i] {
                    let death_pos = st.positions[i];
                    let death_vel = st.velocities[i];
                    if !disable_sub {
                        for um in &em_def.stages.update {
                            if let UpdateModule::EmitEvent {
                                trigger: EventTrigger::OnDeath,
                                event_name,
                                max_events_per_frame,
                            } = um
                            {
                                if emit_capped(
                                    event_name,
                                    *max_events_per_frame,
                                    &mut per_event_frame_counts,
                                    &mut events_this_frame,
                                    &mut next_frame_events,
                                    death_pos,
                                    death_vel,
                                ) {
                                    events_emitted += 1;
                                }
                            }
                        }
                    }
                    st.swap_remove(i);
                    killed_this_frame += 1;
                    continue;
                }

                let u = (st.ages[i] / st.lifetimes[i]).clamp(0.0, 1.0);
                let mut pos = st.positions[i];
                let mut vel = st.velocities[i];
                let mass = st.masses[i];
                let inv_mass = 1.0 / mass;
                let mut accel = [0.0f32; 3];
                let mut drag = 0.0f32;
                let mut eval_color = st.base_colors[i];
                let mut eval_size = st.base_sizes[i];
                let mut vel_scale = 1.0f32;
                let mut rot_rate_scale = 1.0f32;
                let mut killed_by_update = false;
                let mut collided_this_step = false;
                let mut age_trigger_bit = 0u32;

                for um in &em_def.stages.update {
                    match um {
                        UpdateModule::Gravity { acceleration } => {
                            accel[0] += acceleration[0];
                            accel[1] += acceleration[1];
                            accel[2] += acceleration[2];
                        }
                        UpdateModule::Drag { coefficient } => {
                            drag += *coefficient;
                        }
                        UpdateModule::CurlNoise {
                            strength,
                            frequency,
                            scroll_speed,
                            octaves,
                        } => {
                            let c =
                                curl_noise_3d(pos, cur_time * *scroll_speed, *frequency, *octaves);
                            accel[0] += c[0] * *strength * inv_mass;
                            accel[1] += c[1] * *strength * inv_mass;
                            accel[2] += c[2] * *strength * inv_mass;
                        }
                        UpdateModule::Vortex {
                            origin,
                            axis,
                            tangential_strength,
                            pull_strength,
                            radius,
                        } => {
                            let n_axis = normalize3(*axis);
                            let rel = [pos[0] - origin[0], pos[1] - origin[1], pos[2] - origin[2]];
                            let along = dot3(rel, n_axis);
                            let radial = [
                                rel[0] - n_axis[0] * along,
                                rel[1] - n_axis[1] * along,
                                rel[2] - n_axis[2] * along,
                            ];
                            let dist = len3(radial);
                            if dist > 1.0e-4 && dist <= *radius {
                                let falloff = 1.0 - (dist / *radius);
                                let rad_dir =
                                    [radial[0] / dist, radial[1] / dist, radial[2] / dist];
                                let tang = cross3(n_axis, rad_dir);
                                accel[0] += (tang[0] * *tangential_strength
                                    - rad_dir[0] * *pull_strength)
                                    * falloff
                                    * inv_mass;
                                accel[1] += (tang[1] * *tangential_strength
                                    - rad_dir[1] * *pull_strength)
                                    * falloff
                                    * inv_mass;
                                accel[2] += (tang[2] * *tangential_strength
                                    - rad_dir[2] * *pull_strength)
                                    * falloff
                                    * inv_mass;
                            }
                        }
                        UpdateModule::Attractor {
                            target,
                            strength,
                            radius,
                            falloff_exponent,
                            kill_radius,
                        } => {
                            let to_target =
                                [target[0] - pos[0], target[1] - pos[1], target[2] - pos[2]];
                            let dist = len3(to_target);
                            if *kill_radius > 0.0 && dist <= *kill_radius {
                                killed_by_update = true;
                            } else if dist > 1.0e-4 && dist <= *radius {
                                let dir = [
                                    to_target[0] / dist,
                                    to_target[1] / dist,
                                    to_target[2] / dist,
                                ];
                                let norm_d = (1.0 - dist / *radius).clamp(0.0, 1.0);
                                let weight = norm_d.powf(*falloff_exponent);
                                accel[0] += dir[0] * *strength * weight * inv_mass;
                                accel[1] += dir[1] * *strength * weight * inv_mass;
                                accel[2] += dir[2] * *strength * weight * inv_mass;
                            }
                        }
                        UpdateModule::Wind {
                            velocity,
                            gust_strength,
                            gust_frequency,
                        } => {
                            let gust = if *gust_strength > 0.0 {
                                1.0 + *gust_strength * (cur_time * *gust_frequency * TAU).sin()
                            } else {
                                1.0
                            };
                            accel[0] += velocity[0] * gust * inv_mass;
                            accel[1] += velocity[1] * gust * inv_mass;
                            accel[2] += velocity[2] * gust * inv_mass;
                        }
                        UpdateModule::ColorOverLife { gradient } => {
                            let g = gradient.sample(u);
                            eval_color = [
                                st.base_colors[i][0] * g[0],
                                st.base_colors[i][1] * g[1],
                                st.base_colors[i][2] * g[2],
                                (st.base_colors[i][3] * g[3]).clamp(0.0, 1.0),
                            ];
                        }
                        UpdateModule::AlphaOverLife { curve } => {
                            eval_color[3] = (eval_color[3] * curve.sample(u)).clamp(0.0, 1.0);
                        }
                        UpdateModule::SizeOverLife { curve } => {
                            eval_size = (st.base_sizes[i] * curve.sample(u)).max(1.0e-4);
                        }
                        UpdateModule::VelocityScaleOverLife { curve } => {
                            vel_scale = curve.sample(u).max(0.0);
                        }
                        UpdateModule::RotationRateOverLife { curve } => {
                            rot_rate_scale = curve.sample(u);
                        }
                        UpdateModule::PlaneCollision { .. }
                        | UpdateModule::DepthBufferCollision { .. }
                        | UpdateModule::EmitEvent { .. } => {}
                    }
                }

                if killed_by_update {
                    st.swap_remove(i);
                    killed_this_frame += 1;
                    continue;
                }

                // Integrate velocity and position
                let damp = (1.0 - drag * dt).max(0.0);
                vel[0] = (vel[0] + accel[0] * dt) * damp;
                vel[1] = (vel[1] + accel[1] * dt) * damp;
                vel[2] = (vel[2] + accel[2] * dt) * damp;

                pos[0] += vel[0] * vel_scale * dt;
                pos[1] += vel[1] * vel_scale * dt;
                pos[2] += vel[2] * vel_scale * dt;

                // Collisions
                if !disable_col {
                    for um in &em_def.stages.update {
                        match um {
                            UpdateModule::PlaneCollision {
                                point,
                                normal,
                                restitution,
                                friction,
                                kill_on_hit,
                                emit_event,
                            } => {
                                let n = normalize3(*normal);
                                let d = dot3(
                                    [pos[0] - point[0], pos[1] - point[1], pos[2] - point[2]],
                                    n,
                                );
                                if d < 0.0 {
                                    pos[0] -= n[0] * d;
                                    pos[1] -= n[1] * d;
                                    pos[2] -= n[2] * d;
                                    let vn = dot3(vel, n);
                                    if vn < 0.0 {
                                        let tang_scale = (1.0 - *friction).clamp(0.0, 1.0);
                                        let vt = [
                                            (vel[0] - n[0] * vn) * tang_scale,
                                            (vel[1] - n[1] * vn) * tang_scale,
                                            (vel[2] - n[2] * vn) * tang_scale,
                                        ];
                                        vel = [
                                            vt[0] - n[0] * vn * *restitution,
                                            vt[1] - n[1] * vn * *restitution,
                                            vt[2] - n[2] * vn * *restitution,
                                        ];
                                    }
                                    collisions += 1;
                                    collided_this_step = true;
                                    if !disable_sub {
                                        if let Some(ev) = emit_event {
                                            if emit_capped(
                                                ev,
                                                64,
                                                &mut per_event_frame_counts,
                                                &mut events_this_frame,
                                                &mut next_frame_events,
                                                pos,
                                                vel,
                                            ) {
                                                events_emitted += 1;
                                            }
                                        }
                                    }
                                    if *kill_on_hit {
                                        killed_by_update = true;
                                    }
                                }
                            }
                            UpdateModule::DepthBufferCollision {
                                restitution,
                                friction,
                                kill_on_hit,
                                fallback_floor_y: Some(floor_y),
                                emit_event,
                                ..
                            } if pos[1] < *floor_y => {
                                pos[1] = *floor_y;
                                if vel[1] < 0.0 {
                                    let tang_scale = (1.0 - *friction).clamp(0.0, 1.0);
                                    vel[0] *= tang_scale;
                                    vel[2] *= tang_scale;
                                    vel[1] = -vel[1] * *restitution;
                                }
                                collisions += 1;
                                collided_this_step = true;
                                if !disable_sub {
                                    if let Some(ev) = emit_event {
                                        if emit_capped(
                                            ev,
                                            64,
                                            &mut per_event_frame_counts,
                                            &mut events_this_frame,
                                            &mut next_frame_events,
                                            pos,
                                            vel,
                                        ) {
                                            events_emitted += 1;
                                        }
                                    }
                                }
                                if *kill_on_hit {
                                    killed_by_update = true;
                                }
                            }
                            _ => {}
                        }
                    }
                }

                // OnCollision / OnAge EmitEvent modules
                if !disable_sub {
                    for um in &em_def.stages.update {
                        if let UpdateModule::EmitEvent {
                            trigger,
                            event_name,
                            max_events_per_frame,
                        } = um
                        {
                            match trigger {
                                EventTrigger::OnCollision if collided_this_step => {
                                    if emit_capped(
                                        event_name,
                                        *max_events_per_frame,
                                        &mut per_event_frame_counts,
                                        &mut events_this_frame,
                                        &mut next_frame_events,
                                        pos,
                                        vel,
                                    ) {
                                        events_emitted += 1;
                                    }
                                }
                                EventTrigger::OnAge { normalized_age } => {
                                    let mask = 1u32 << (age_trigger_bit.min(31));
                                    age_trigger_bit += 1;
                                    if (st.age_event_fired[i] & mask) == 0
                                        && prev_u < *normalized_age
                                        && u >= *normalized_age
                                    {
                                        st.age_event_fired[i] |= mask;
                                        if emit_capped(
                                            event_name,
                                            *max_events_per_frame,
                                            &mut per_event_frame_counts,
                                            &mut events_this_frame,
                                            &mut next_frame_events,
                                            pos,
                                            vel,
                                        ) {
                                            events_emitted += 1;
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }

                if killed_by_update {
                    st.swap_remove(i);
                    killed_this_frame += 1;
                    continue;
                }

                st.positions[i] = pos;
                st.velocities[i] = vel;
                st.eval_colors[i] = eval_color;
                st.eval_sizes[i] = eval_size;
                st.rotations_deg[i] += st.angular_vels_deg[i] * rot_rate_scale * dt;

                if let Some((max_segs, min_dist)) = ribbon_params {
                    let trail = &mut st.trails[i];
                    let append = trail.last().is_none_or(|last| {
                        len3([pos[0] - last[0], pos[1] - last[1], pos[2] - last[2]]) >= min_dist
                    });
                    if append {
                        trail.push(pos);
                        if trail.len() > max_segs {
                            trail.remove(0);
                        }
                    }
                }

                i += 1;
            }
        }

        self.pending_events = next_frame_events;
        self.frame += 1;

        let per_emitter_alive: Vec<u32> = self.emitters.iter().map(|e| e.len() as u32).collect();
        let total_alive: u32 = per_emitter_alive.iter().sum();
        let (bounds_min, bounds_max, estimated_overdraw_layers) =
            self.compute_bounds_and_overdraw();

        FrameStats {
            frame: frame_idx,
            time_sec: self.time_sec,
            total_alive,
            per_emitter_alive,
            spawned_this_frame,
            killed_this_frame,
            events_emitted,
            collisions,
            bounds_min,
            bounds_max,
            estimated_overdraw_layers,
        }
    }

    /// Execute `num_frames` consecutive simulation steps and compute summary stats & determinism hash.
    pub fn run_frames(&mut self, num_frames: u32) -> SimSummary {
        let mut frames = Vec::with_capacity(num_frames as usize);
        let mut peak_particles = 0u32;
        let mut total_spawned = 0u64;
        let mut overall_min: Option<[f32; 3]> = None;
        let mut overall_max: Option<[f32; 3]> = None;
        let mut hasher = Fnv1a64::new();

        for _ in 0..num_frames {
            let st = self.step();
            peak_particles = peak_particles.max(st.total_alive);
            total_spawned += st.spawned_this_frame as u64;
            if let (Some(bmin), Some(bmax)) = (st.bounds_min, st.bounds_max) {
                overall_min = Some(match overall_min {
                    None => bmin,
                    Some(cur) => [
                        cur[0].min(bmin[0]),
                        cur[1].min(bmin[1]),
                        cur[2].min(bmin[2]),
                    ],
                });
                overall_max = Some(match overall_max {
                    None => bmax,
                    Some(cur) => [
                        cur[0].max(bmax[0]),
                        cur[1].max(bmax[1]),
                        cur[2].max(bmax[2]),
                    ],
                });
            }
            self.hash_current_state(&mut hasher);
            frames.push(st);
        }

        let culled = self.config.camera_distance_m > self.asset.lod.culling.max_distance_m
            || (!self.config.in_frustum
                && self.asset.lod.culling.frustum_cull
                && matches!(
                    self.asset.lod.culling.offscreen_behavior,
                    OffscreenBehavior::Pause | OffscreenBehavior::Cull
                ));

        SimSummary {
            frames,
            peak_particles,
            total_spawned,
            overall_bounds_min: overall_min,
            overall_bounds_max: overall_max,
            active_lod_index: self.active_lod,
            culled,
            gore_suppressed: self.is_gore_suppressed(),
            determinism_hash: hasher.finish(),
        }
    }

    /// Compute a deterministic FNV-1a 64-bit hash of the current live particle state.
    pub fn state_hash(&self) -> u64 {
        let mut hasher = Fnv1a64::new();
        self.hash_current_state(&mut hasher);
        hasher.finish()
    }

    fn hash_current_state(&self, h: &mut Fnv1a64) {
        h.write_u32(self.frame);
        h.write_u32(self.emitters.len() as u32);
        for em in &self.emitters {
            h.write_u32(em.len() as u32);
            for i in 0..em.len() {
                h.write_f32_vec3(em.positions[i]);
                h.write_f32_vec3(em.velocities[i]);
                h.write_f32_vec4(em.eval_colors[i]);
                h.write_f32(em.eval_sizes[i]);
                h.write_f32(em.rotations_deg[i]);
                h.write_f32(em.ages[i]);
            }
        }
    }

    fn compute_bounds_and_overdraw(&self) -> (Option<[f32; 3]>, Option<[f32; 3]>, f32) {
        let mut bmin = [f32::INFINITY; 3];
        let mut bmax = [f32::NEG_INFINITY; 3];
        let mut any = false;
        let mut total_sprite_area = 0.0f32;

        for (ei, em) in self.emitters.iter().enumerate() {
            let is_visual = self.asset.emitters[ei]
                .stages
                .render
                .iter()
                .any(|r| !matches!(r, RenderModule::PointLight { .. }));
            for i in 0..em.len() {
                let p = em.positions[i];
                let r = em.eval_sizes[i];
                for axis in 0..3 {
                    bmin[axis] = bmin[axis].min(p[axis] - r);
                    bmax[axis] = bmax[axis].max(p[axis] + r);
                }
                if is_visual {
                    total_sprite_area += std::f32::consts::PI * r * r;
                }
                any = true;
            }
        }

        if !any {
            return (None, None, 0.0);
        }
        let dx = (bmax[0] - bmin[0]).max(0.25);
        let dy = (bmax[1] - bmin[1]).max(0.25);
        let footprint = (dx * dy).max(0.25);
        let overdraw = (total_sprite_area / footprint).min(64.0);
        (Some(bmin), Some(bmax), overdraw)
    }

    /// Extract billboard instances matching `aether_render::particles::ParticleGpu`.
    pub fn snapshot_billboards(&self) -> Vec<CpuBillboardBridge> {
        let mut out = Vec::new();
        for (ei, em) in self.emitters.iter().enumerate() {
            let is_sprite = self.asset.emitters[ei].stages.render.iter().any(|r| {
                matches!(
                    r,
                    RenderModule::Sprite {
                        alignment: SpriteAlignment::CameraFacing
                            | SpriteAlignment::AxisLocked { .. },
                        ..
                    }
                )
            });
            if !is_sprite {
                continue;
            }
            for i in 0..em.len() {
                if out.len() >= MAX_CPU_BILLBOARDS {
                    return out;
                }
                let p = em.positions[i];
                out.push(CpuBillboardBridge {
                    pos_size: [p[0], p[1], p[2], em.eval_sizes[i]],
                    color_alpha: em.eval_colors[i],
                });
            }
        }
        out
    }

    /// Extract velocity-aligned / ribbon streak instances matching `aether_render::particles::ParticleStreakGpu`.
    pub fn snapshot_streaks(&self) -> Vec<CpuStreakBridge> {
        let mut out = Vec::new();
        for (ei, em) in self.emitters.iter().enumerate() {
            for rm in &self.asset.emitters[ei].stages.render {
                match rm {
                    RenderModule::Sprite {
                        alignment: SpriteAlignment::VelocityAligned,
                        stretch_scale,
                        ..
                    } => {
                        let scale = stretch_scale.max(0.05);
                        for i in 0..em.len() {
                            if out.len() >= MAX_CPU_STREAKS {
                                return out;
                            }
                            let p = em.positions[i];
                            let v = em.velocities[i];
                            let tail = [
                                p[0] - v[0] * scale * 0.04,
                                p[1] - v[1] * scale * 0.04,
                                p[2] - v[2] * scale * 0.04,
                            ];
                            out.push(CpuStreakBridge {
                                start_width: [p[0], p[1], p[2], em.eval_sizes[i]],
                                end_sharpness: [tail[0], tail[1], tail[2], 2.0],
                                color_alpha: em.eval_colors[i],
                            });
                        }
                    }
                    RenderModule::Ribbon { width, .. } => {
                        for i in 0..em.len() {
                            if let Some(trail) = em.trails.get(i) {
                                for seg in trail.windows(2) {
                                    if out.len() >= MAX_CPU_STREAKS {
                                        return out;
                                    }
                                    out.push(CpuStreakBridge {
                                        start_width: [
                                            seg[1][0],
                                            seg[1][1],
                                            seg[1][2],
                                            *width * 0.5,
                                        ],
                                        end_sharpness: [seg[0][0], seg[0][1], seg[0][2], 1.8],
                                        color_alpha: em.eval_colors[i],
                                    });
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        out
    }

    /// Extract raw GPU-layout particle states matching `gpu_particles.wgsl::ParticleState`.
    pub fn snapshot_gpu_states(&self) -> Vec<GpuParticleStateLayout> {
        let mut out = Vec::with_capacity(self.total_alive() as usize);
        for em in &self.emitters {
            for i in 0..em.len() {
                let p = em.positions[i];
                let v = em.velocities[i];
                out.push(GpuParticleStateLayout {
                    pos_age: [p[0], p[1], p[2], em.ages[i]],
                    vel_life: [v[0], v[1], v[2], em.lifetimes[i]],
                });
            }
        }
        out
    }

    /// Render a deterministic headless orthographic-XY software thumbnail of live particles.
    ///
    /// Useful for asset-browser thumbnail generation and visual regression testing without a GPU.
    pub fn render_thumbnail(&self, width: u32, height: u32) -> ThumbnailImage {
        let w = width.clamp(8, 512) as usize;
        let h = height.clamp(8, 512) as usize;
        let mut hdr = vec![[0.0f32; 4]; w * h];

        let (bmin, bmax, _) = self.compute_bounds_and_overdraw();
        let (cx, cy, half_extent) = if let (Some(mn), Some(mx)) = (bmin, bmax) {
            let cx = 0.5 * (mn[0] + mx[0]);
            let cy = 0.5 * (mn[1] + mx[1]);
            let ext = ((mx[0] - mn[0]).max(mx[1] - mn[1]) * 0.6).max(0.5);
            (cx, cy, ext)
        } else {
            (0.0, 0.5, 2.0)
        };

        for (ei, em) in self.emitters.iter().enumerate() {
            let blend = self.asset.emitters[ei]
                .stages
                .render
                .iter()
                .find_map(|r| match r {
                    RenderModule::Sprite { blend_mode, .. }
                    | RenderModule::Mesh { blend_mode, .. }
                    | RenderModule::Ribbon { blend_mode, .. } => Some(*blend_mode),
                    RenderModule::PointLight { .. } => None,
                });
            let Some(blend_mode) = blend else {
                continue;
            };

            for i in 0..em.len() {
                let p = em.positions[i];
                let col = em.eval_colors[i];
                let r_world = em.eval_sizes[i];
                let u = ((p[0] - cx) / (2.0 * half_extent)) + 0.5;
                let v = 0.5 - ((p[1] - cy) / (2.0 * half_extent));
                let px_c = u * (w as f32);
                let py_c = v * (h as f32);
                let rad_px = ((r_world / (2.0 * half_extent)) * (w.min(h) as f32)).clamp(1.0, 24.0);
                let r_ceil = rad_px.ceil() as isize;
                let x0 = ((px_c.floor() as isize) - r_ceil).max(0) as usize;
                let x1 = ((px_c.ceil() as isize) + r_ceil).min((w - 1) as isize) as usize;
                let y0 = ((py_c.floor() as isize) - r_ceil).max(0) as usize;
                let y1 = ((py_c.ceil() as isize) + r_ceil).min((h - 1) as isize) as usize;

                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let dx = (x as f32 + 0.5 - px_c) / rad_px;
                        let dy = (y as f32 + 0.5 - py_c) / rad_px;
                        let r2 = dx * dx + dy * dy;
                        if r2 >= 1.0 {
                            continue;
                        }
                        let falloff = (1.0 - r2) * (1.0 - r2);
                        let src_a = (col[3] * falloff).clamp(0.0, 1.0);
                        let dst = &mut hdr[y * w + x];
                        match blend_mode {
                            BlendMode::Additive => {
                                dst[0] += col[0] * src_a;
                                dst[1] += col[1] * src_a;
                                dst[2] += col[2] * src_a;
                                dst[3] = (dst[3] + src_a).min(1.0);
                            }
                            BlendMode::Alpha => {
                                let inv = 1.0 - src_a;
                                dst[0] = col[0] * src_a + dst[0] * inv;
                                dst[1] = col[1] * src_a + dst[1] * inv;
                                dst[2] = col[2] * src_a + dst[2] * inv;
                                dst[3] = (src_a + dst[3] * inv).min(1.0);
                            }
                            BlendMode::PremultipliedAlpha => {
                                let inv = 1.0 - src_a;
                                dst[0] = col[0] * falloff + dst[0] * inv;
                                dst[1] = col[1] * falloff + dst[1] * inv;
                                dst[2] = col[2] * falloff + dst[2] * inv;
                                dst[3] = (src_a + dst[3] * inv).min(1.0);
                            }
                        }
                    }
                }
            }
        }

        let mut rgba8 = Vec::with_capacity(w * h * 4);
        let mut non_empty_pixels = 0u32;
        let mut hasher = Fnv1a64::new();

        for px in hdr {
            // Reinhard HDR tone map + sRGB-approx gamma 2.2 encoding
            let r = tonemap_u8(px[0]);
            let g = tonemap_u8(px[1]);
            let b = tonemap_u8(px[2]);
            let a = (px[3].clamp(0.0, 1.0) * 255.0).round() as u8;
            if a > 0 || r > 0 || g > 0 || b > 0 {
                non_empty_pixels += 1;
            }
            rgba8.extend_from_slice(&[r, g, b, a]);
            hasher.write_bytes(&[r, g, b, a]);
        }

        ThumbnailImage {
            width: w as u32,
            height: h as u32,
            rgba8,
            non_empty_pixels,
            pixel_hash: hasher.finish(),
        }
    }
}

/// Convenience helper: simulate `asset` for `frames` with default [`SimConfig`].
pub fn simulate_asset(asset: &VfxAsset, frames: u32) -> SimSummary {
    let mut sim = VfxSimulator::new(asset.clone(), SimConfig::default());
    sim.run_frames(frames)
}

#[allow(clippy::too_many_arguments)]
fn emit_capped(
    event_name: &str,
    cap: u32,
    counts: &mut BTreeMap<String, u32>,
    same_frame: &mut BTreeMap<String, Vec<QueuedEvent>>,
    next_frame: &mut BTreeMap<String, Vec<QueuedEvent>>,
    position: [f32; 3],
    velocity: [f32; 3],
) -> bool {
    let entry = counts.entry(event_name.to_string()).or_insert(0);
    if *entry >= cap {
        return false;
    }
    *entry += 1;
    let payload = QueuedEvent { position, velocity };
    same_frame
        .entry(event_name.to_string())
        .or_default()
        .push(payload.clone());
    next_frame
        .entry(event_name.to_string())
        .or_default()
        .push(payload);
    true
}

fn sample_shape(
    shape: &EmitterShape,
    origin: [f32; 3],
    rng: &mut SplitMix64,
) -> ([f32; 3], [f32; 3]) {
    match shape {
        EmitterShape::Point => (origin, [0.0, 1.0, 0.0]),
        EmitterShape::Sphere {
            radius,
            surface_only,
        } => {
            let z = rng.next_f32() * 2.0 - 1.0;
            let phi = rng.next_f32() * TAU;
            let xy = (1.0 - z * z).max(0.0).sqrt();
            let dir = [xy * phi.cos(), z, xy * phi.sin()];
            let r = if *surface_only {
                *radius
            } else {
                *radius * rng.next_f32().cbrt()
            };
            (
                [
                    origin[0] + dir[0] * r,
                    origin[1] + dir[1] * r,
                    origin[2] + dir[2] * r,
                ],
                dir,
            )
        }
        EmitterShape::Cone {
            angle_deg,
            radius,
            length,
            surface_only,
        } => {
            let phi = rng.next_f32() * TAU;
            let h = rng.next_f32() * *length;
            let slope = angle_deg.to_radians().tan();
            let max_r = *radius + h * slope;
            let r = if *surface_only {
                max_r
            } else {
                max_r * rng.next_f32().sqrt()
            };
            let local = [r * phi.cos(), h, r * phi.sin()];
            let dir = normalize3([phi.cos() * slope, 1.0, phi.sin() * slope]);
            (
                [
                    origin[0] + local[0],
                    origin[1] + local[1],
                    origin[2] + local[2],
                ],
                dir,
            )
        }
        EmitterShape::Box {
            half_extents,
            surface_only,
        } => {
            let mut lx = (rng.next_f32() * 2.0 - 1.0) * half_extents[0];
            let mut ly = (rng.next_f32() * 2.0 - 1.0) * half_extents[1];
            let mut lz = (rng.next_f32() * 2.0 - 1.0) * half_extents[2];
            let mut n = [0.0, 1.0, 0.0];
            if *surface_only {
                match rng.next_u32() % 6 {
                    0 => {
                        lx = half_extents[0];
                        n = [1.0, 0.0, 0.0];
                    }
                    1 => {
                        lx = -half_extents[0];
                        n = [-1.0, 0.0, 0.0];
                    }
                    2 => {
                        ly = half_extents[1];
                        n = [0.0, 1.0, 0.0];
                    }
                    3 => {
                        ly = -half_extents[1];
                        n = [0.0, -1.0, 0.0];
                    }
                    4 => {
                        lz = half_extents[2];
                        n = [0.0, 0.0, 1.0];
                    }
                    _ => {
                        lz = -half_extents[2];
                        n = [0.0, 0.0, -1.0];
                    }
                }
            }
            ([origin[0] + lx, origin[1] + ly, origin[2] + lz], n)
        }
        EmitterShape::MeshSurface { normal_offset, .. } => {
            // Deterministic unit-octahedron proxy surface for headless CPU reference simulation.
            // shortcut: synthetic octahedron proxy when no runtime triangle mesh buffer is attached.
            const FACES: [[[f32; 3]; 3]; 8] = [
                [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
                [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]],
                [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
                [[0.0, 0.0, 1.0], [0.0, -1.0, 0.0], [1.0, 0.0, 0.0]],
                [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]],
                [[0.0, 0.0, -1.0], [0.0, -1.0, 0.0], [-1.0, 0.0, 0.0]],
                [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]],
            ];
            let tri = FACES[(rng.next_u32() % 8) as usize];
            let mut u = rng.next_f32();
            let mut v = rng.next_f32();
            if u + v > 1.0 {
                u = 1.0 - u;
                v = 1.0 - v;
            }
            let w = 1.0 - u - v;
            let p = [
                tri[0][0] * w + tri[1][0] * u + tri[2][0] * v,
                tri[0][1] * w + tri[1][1] * u + tri[2][1] * v,
                tri[0][2] * w + tri[1][2] * u + tri[2][2] * v,
            ];
            let e1 = [
                tri[1][0] - tri[0][0],
                tri[1][1] - tri[0][1],
                tri[1][2] - tri[0][2],
            ];
            let e2 = [
                tri[2][0] - tri[0][0],
                tri[2][1] - tri[0][1],
                tri[2][2] - tri[0][2],
            ];
            let n = normalize3(cross3(e1, e2));
            (
                [
                    origin[0] + p[0] + n[0] * *normal_offset,
                    origin[1] + p[1] + n[1] * *normal_offset,
                    origin[2] + p[2] + n[2] * *normal_offset,
                ],
                n,
            )
        }
    }
}

fn sample_velocity(mode: &VelocityMode, shape_normal: [f32; 3], rng: &mut SplitMix64) -> [f32; 3] {
    match mode {
        VelocityMode::Range { min, max } => [
            lerp(min[0], max[0], rng.next_f32()),
            lerp(min[1], max[1], rng.next_f32()),
            lerp(min[2], max[2], rng.next_f32()),
        ],
        VelocityMode::Radial {
            speed_min,
            speed_max,
        } => {
            let n = if len3(shape_normal) > 1.0e-4 {
                normalize3(shape_normal)
            } else {
                let z = rng.next_f32() * 2.0 - 1.0;
                let phi = rng.next_f32() * TAU;
                let xy = (1.0 - z * z).max(0.0).sqrt();
                [xy * phi.cos(), z, xy * phi.sin()]
            };
            let s = lerp(*speed_min, *speed_max, rng.next_f32());
            [n[0] * s, n[1] * s, n[2] * s]
        }
        VelocityMode::Cone {
            direction,
            angle_deg,
            speed_min,
            speed_max,
        } => {
            let axis = normalize3(*direction);
            let up = if axis[1].abs() > 0.95 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            };
            let right = normalize3(cross3(up, axis));
            let bitan = cross3(axis, right);

            let cos_max = angle_deg.to_radians().cos();
            let cos_theta = lerp(cos_max, 1.0, rng.next_f32());
            let sin_theta = (1.0 - cos_theta * cos_theta).max(0.0).sqrt();
            let phi = rng.next_f32() * TAU;
            let dir = [
                axis[0] * cos_theta + (right[0] * phi.cos() + bitan[0] * phi.sin()) * sin_theta,
                axis[1] * cos_theta + (right[1] * phi.cos() + bitan[1] * phi.sin()) * sin_theta,
                axis[2] * cos_theta + (right[2] * phi.cos() + bitan[2] * phi.sin()) * sin_theta,
            ];
            let s = lerp(*speed_min, *speed_max, rng.next_f32());
            [dir[0] * s, dir[1] * s, dir[2] * s]
        }
    }
}

/// Analytic divergence-free 3D curl field aligned with `crates/aether-render/src/gpu_particles.wgsl`.
fn curl_noise_3d(pos: [f32; 3], t: f32, frequency: f32, octaves: u8) -> [f32; 3] {
    let mut out = [0.0f32; 3];
    let mut amp = 1.0f32;
    let mut freq = frequency;
    let mut norm = 0.0f32;
    for _ in 0..octaves.clamp(1, 4) {
        let qx = pos[0] * freq + t * 0.45;
        let qy = pos[1] * freq - t * 0.30;
        let qz = pos[2] * freq + t * 0.35;
        let cx = (qy * 1.7 + (qz * 1.3).sin()).cos() - (qz * 1.9 + (qx * 1.1).sin()).cos();
        let cy = (qz * 1.5 + (qx * 1.6).sin()).cos() - (qx * 1.4 + (qy * 1.2).sin()).cos();
        let cz = (qx * 1.8 + (qy * 1.4).sin()).cos() - (qy * 1.3 + (qz * 1.5).sin()).cos();
        out[0] += cx * amp;
        out[1] += cy * amp;
        out[2] += cz * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.03;
    }
    if norm > 0.0 {
        out[0] /= norm;
        out[1] /= norm;
        out[2] /= norm;
    }
    out
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn len3(v: [f32; 3]) -> f32 {
    dot3(v, v).sqrt()
}

#[inline]
fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let l = len3(v);
    if l > 1.0e-6 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 1.0, 0.0]
    }
}

fn tonemap_u8(v: f32) -> u8 {
    let c = v.max(0.0);
    let mapped = c / (c + 1.0);
    let gamma = mapped.powf(1.0 / 2.2);
    (gamma.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Deterministic SplitMix64 PRNG (zero external dependencies, reproducible across platforms).
#[derive(Clone, Copy, Debug)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    #[inline]
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    #[inline]
    fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    #[inline]
    fn next_f32(&mut self) -> f32 {
        // 24-bit mantissa uniform float in [0, 1)
        ((self.next_u64() >> 40) as f32) * (1.0 / ((1u32 << 24) as f32))
    }
}

/// Deterministic FNV-1a 64-bit hash.
struct Fnv1a64 {
    hash: u64,
}

impl Fnv1a64 {
    fn new() -> Self {
        Self {
            hash: 0xcbf2_9ce4_8422_2325,
        }
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.hash ^= b as u64;
            self.hash = self.hash.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }

    fn write_u32(&mut self, v: u32) {
        self.write_bytes(&v.to_le_bytes());
    }

    fn write_f32(&mut self, v: f32) {
        // Quantize to 1e-4 precision and canonicalize -0.0 -> +0.0 for cross-target stability.
        let q = if v.is_finite() {
            (v * 10_000.0).round() as i64
        } else {
            i64::MIN
        };
        self.write_bytes(&q.to_le_bytes());
    }

    fn write_f32_vec3(&mut self, v: [f32; 3]) {
        self.write_f32(v[0]);
        self.write_f32(v[1]);
        self.write_f32(v[2]);
    }

    fn write_f32_vec4(&mut self, v: [f32; 4]) {
        self.write_f32(v[0]);
        self.write_f32(v[1]);
        self.write_f32(v[2]);
        self.write_f32(v[3]);
    }

    fn finish(self) -> u64 {
        self.hash
    }
}
