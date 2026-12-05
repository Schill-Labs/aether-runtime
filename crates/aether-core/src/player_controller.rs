//! Data-driven first/third-person player character controller.
//!
//! Designed to plug cleanly into `aether-player` and unified simulation ticks via the
//! [`PlayerWorldQuery`] abstraction. Supports 8 stances (standing, crouching, prone,
//! sprinting, airborne, mantling, ladder, swimming), smooth capsule height transitions
//! with ceiling clearance guards, Q/E lean with camera offset and hitbox lift, stamina
//! exhaustion/recovery, ledge mantling, ladder climbing, swimming/diving/drowning,
//! fall damage, and direct conversion to [`crate::smart_anim::SmartAnimInput`].

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

// ============================================================================
// Sanitization Helpers
// ============================================================================

#[inline]
fn sanitize_f32(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

#[inline]
fn sanitize_vec3(v: Vec3) -> Vec3 {
    Vec3::new(
        sanitize_f32(v.x, 0.0),
        sanitize_f32(v.y, 0.0),
        sanitize_f32(v.z, 0.0),
    )
}

#[inline]
fn wrap_angle(rad: f32) -> f32 {
    let mut a = sanitize_f32(rad, 0.0) % TAU;
    if a > PI {
        a -= TAU;
    } else if a < -PI {
        a += TAU;
    }
    a
}

#[inline]
fn move_towards(current: f32, target: f32, max_delta: f32) -> f32 {
    let diff = target - current;
    if diff.abs() <= max_delta {
        target
    } else {
        current + diff.signum() * max_delta
    }
}

#[inline]
fn smoothstep(t: f32) -> f32 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

#[inline]
fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

// ============================================================================
// 1. Data-Driven Configuration
// ============================================================================

/// Data-driven tuning parameters for [`PlayerController`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerControllerConfig {
    // Movement speeds
    pub walk_speed_mps: f32,
    pub sprint_speed_mps: f32,
    pub crouch_speed_mps: f32,
    pub prone_speed_mps: f32,
    pub ads_speed_multiplier: f32,
    pub swim_speed_mps: f32,
    pub ladder_speed_mps: f32,

    // Capsule dimensions & traversal limits
    pub radius_m: f32,
    pub standing_height_m: f32,
    pub crouch_height_m: f32,
    pub prone_height_m: f32,
    pub max_slope_deg: f32,
    pub step_height_m: f32,

    // Lean
    pub max_lean_angle_deg: f32,
    pub max_lean_offset_m: f32,
    pub lean_speed: f32,
    pub lean_hitbox_lift_m: f32,

    // Jump / gravity / fall damage
    pub jump_speed_mps: f32,
    pub gravity_mps2: f32,
    pub safe_fall_height_m: f32,
    pub fall_damage_per_m: f32,

    // Mantle
    pub mantle_min_height_m: f32,
    pub mantle_max_height_m: f32,
    pub mantle_duration_s: f32,
    pub mantle_stamina_cost: f32,

    // Stamina
    pub max_stamina: f32,
    pub sprint_drain_per_s: f32,
    pub hold_breath_drain_per_s: f32,
    pub swim_drain_per_s: f32,
    pub regen_per_s: f32,
    pub regen_delay_s: f32,
    pub exhausted_recovery_threshold: f32,

    // Swimming & breath
    pub swim_enter_depth_m: f32,
    pub max_breath_s: f32,
    pub drown_damage_per_s: f32,
}

impl Default for PlayerControllerConfig {
    fn default() -> Self {
        Self {
            walk_speed_mps: 3.2,
            sprint_speed_mps: 6.0,
            crouch_speed_mps: 1.8,
            prone_speed_mps: 0.9,
            ads_speed_multiplier: 0.6,
            swim_speed_mps: 2.6,
            ladder_speed_mps: 2.2,

            radius_m: 0.35,
            standing_height_m: 1.80,
            crouch_height_m: 1.15,
            prone_height_m: 0.55,
            max_slope_deg: 48.0,
            step_height_m: 0.42,

            max_lean_angle_deg: 14.0,
            max_lean_offset_m: 0.26,
            lean_speed: 10.0,
            lean_hitbox_lift_m: 0.08,

            jump_speed_mps: 5.2,
            gravity_mps2: 14.5,
            safe_fall_height_m: 4.2,
            fall_damage_per_m: 15.0,

            mantle_min_height_m: 0.60,
            mantle_max_height_m: 1.85,
            mantle_duration_s: 0.55,
            mantle_stamina_cost: 12.5,

            max_stamina: 120.0,
            sprint_drain_per_s: 14.0,
            hold_breath_drain_per_s: 11.0,
            swim_drain_per_s: 5.5,
            regen_per_s: 16.0,
            regen_delay_s: 1.1,
            exhausted_recovery_threshold: 20.0,

            swim_enter_depth_m: 1.35,
            max_breath_s: 32.0,
            drown_damage_per_s: 10.0,
        }
    }
}

impl PlayerControllerConfig {
    /// Returns a copy with all non-finite or out-of-range fields clamped to safe defaults.
    pub fn sanitized(&self) -> Self {
        let d = Self::default();
        let standing_height_m = sanitize_f32(self.standing_height_m, d.standing_height_m).clamp(0.8, 3.5);
        let crouch_height_m = sanitize_f32(self.crouch_height_m, d.crouch_height_m)
            .clamp(0.4, standing_height_m);
        let prone_height_m = sanitize_f32(self.prone_height_m, d.prone_height_m)
            .clamp(0.25, crouch_height_m);

        let mantle_min_height_m =
            sanitize_f32(self.mantle_min_height_m, d.mantle_min_height_m).clamp(0.1, 3.0);
        let mantle_max_height_m = sanitize_f32(self.mantle_max_height_m, d.mantle_max_height_m)
            .clamp(mantle_min_height_m, 4.0);

        let max_stamina = sanitize_f32(self.max_stamina, d.max_stamina).clamp(1.0, 10_000.0);
        let exhausted_recovery_threshold = sanitize_f32(
            self.exhausted_recovery_threshold,
            d.exhausted_recovery_threshold,
        )
        .clamp(0.0, max_stamina);

        Self {
            walk_speed_mps: sanitize_f32(self.walk_speed_mps, d.walk_speed_mps).clamp(0.0, 30.0),
            sprint_speed_mps: sanitize_f32(self.sprint_speed_mps, d.sprint_speed_mps).clamp(0.0, 40.0),
            crouch_speed_mps: sanitize_f32(self.crouch_speed_mps, d.crouch_speed_mps).clamp(0.0, 20.0),
            prone_speed_mps: sanitize_f32(self.prone_speed_mps, d.prone_speed_mps).clamp(0.0, 15.0),
            ads_speed_multiplier: sanitize_f32(self.ads_speed_multiplier, d.ads_speed_multiplier)
                .clamp(0.05, 1.5),
            swim_speed_mps: sanitize_f32(self.swim_speed_mps, d.swim_speed_mps).clamp(0.0, 20.0),
            ladder_speed_mps: sanitize_f32(self.ladder_speed_mps, d.ladder_speed_mps).clamp(0.0, 15.0),

            radius_m: sanitize_f32(self.radius_m, d.radius_m).clamp(0.1, 1.5),
            standing_height_m,
            crouch_height_m,
            prone_height_m,
            max_slope_deg: sanitize_f32(self.max_slope_deg, d.max_slope_deg).clamp(5.0, 85.0),
            step_height_m: sanitize_f32(self.step_height_m, d.step_height_m).clamp(0.0, 1.2),

            max_lean_angle_deg: sanitize_f32(self.max_lean_angle_deg, d.max_lean_angle_deg)
                .clamp(0.0, 45.0),
            max_lean_offset_m: sanitize_f32(self.max_lean_offset_m, d.max_lean_offset_m)
                .clamp(0.0, 1.0),
            lean_speed: sanitize_f32(self.lean_speed, d.lean_speed).clamp(0.5, 60.0),
            lean_hitbox_lift_m: sanitize_f32(self.lean_hitbox_lift_m, d.lean_hitbox_lift_m)
                .clamp(0.0, 0.5),

            jump_speed_mps: sanitize_f32(self.jump_speed_mps, d.jump_speed_mps).clamp(0.0, 30.0),
            gravity_mps2: sanitize_f32(self.gravity_mps2, d.gravity_mps2).clamp(0.1, 80.0),
            safe_fall_height_m: sanitize_f32(self.safe_fall_height_m, d.safe_fall_height_m)
                .clamp(0.0, 100.0),
            fall_damage_per_m: sanitize_f32(self.fall_damage_per_m, d.fall_damage_per_m)
                .clamp(0.0, 1000.0),

            mantle_min_height_m,
            mantle_max_height_m,
            mantle_duration_s: sanitize_f32(self.mantle_duration_s, d.mantle_duration_s)
                .clamp(0.05, 5.0),
            mantle_stamina_cost: sanitize_f32(self.mantle_stamina_cost, d.mantle_stamina_cost)
                .clamp(0.0, max_stamina),

            max_stamina,
            sprint_drain_per_s: sanitize_f32(self.sprint_drain_per_s, d.sprint_drain_per_s)
                .clamp(0.0, 500.0),
            hold_breath_drain_per_s: sanitize_f32(
                self.hold_breath_drain_per_s,
                d.hold_breath_drain_per_s,
            )
            .clamp(0.0, 500.0),
            swim_drain_per_s: sanitize_f32(self.swim_drain_per_s, d.swim_drain_per_s)
                .clamp(0.0, 500.0),
            regen_per_s: sanitize_f32(self.regen_per_s, d.regen_per_s).clamp(0.0, 500.0),
            regen_delay_s: sanitize_f32(self.regen_delay_s, d.regen_delay_s).clamp(0.0, 30.0),
            exhausted_recovery_threshold,

            swim_enter_depth_m: sanitize_f32(self.swim_enter_depth_m, d.swim_enter_depth_m)
                .clamp(0.2, 5.0),
            max_breath_s: sanitize_f32(self.max_breath_s, d.max_breath_s).clamp(1.0, 600.0),
            drown_damage_per_s: sanitize_f32(self.drown_damage_per_s, d.drown_damage_per_s)
                .clamp(0.0, 1000.0),
        }
    }

    /// Deserialize a [`PlayerControllerConfig`] from JSON and sanitize all fields.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let parsed: Self = serde_json::from_str(json)?;
        Ok(parsed.sanitized())
    }

    /// Serialize a sanitized [`PlayerControllerConfig`] to pretty JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(&self.sanitized())
    }
}

// ============================================================================
// 2. World Collision & Volume Query Abstraction
// ============================================================================

/// Climbable ladder volume anchored between `bottom` and `top` with outward facing `normal`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LadderVolume {
    pub bottom: Vec3,
    pub top: Vec3,
    pub normal: Vec3,
    pub half_width: f32,
}

/// Axis-aligned bounding box collider for simple analytical worlds and unit tests.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldBoxCollider {
    pub min: Vec3,
    pub max: Vec3,
}

impl WorldBoxCollider {
    #[inline]
    fn normalized(&self) -> (Vec3, Vec3) {
        let a = sanitize_vec3(self.min);
        let b = sanitize_vec3(self.max);
        (a.min(b), a.max(b))
    }
}

/// Environment query interface decoupling [`PlayerController`] from specific physics/world storage.
pub trait PlayerWorldQuery {
    /// Returns the highest walkable surface `(y, normal)` at `xz` at or below `max_y`.
    fn ground_height(&self, xz: [f32; 2], max_y: f32) -> Option<(f32, Vec3)>;

    /// Returns `true` if a vertical capsule of `(radius, height)` standing at `foot_pos` has clearance.
    fn has_ceiling_clearance(&self, foot_pos: Vec3, radius: f32, height: f32) -> bool;

    /// Resolves horizontal capsule penetration against solid geometry, returning the valid position.
    fn resolve_horizontal_capsule(
        &self,
        foot_pos: Vec3,
        radius: f32,
        height: f32,
        desired_pos: Vec3,
    ) -> Vec3;

    /// Probes in front of the player for a climbable mantle ledge between `min_h` and `max_h`.
    /// Returns the landing foot position on top of the ledge if valid.
    fn probe_mantle_ledge(
        &self,
        foot_pos: Vec3,
        forward: Vec3,
        min_h: f32,
        max_h: f32,
    ) -> Option<Vec3>;

    /// Finds an attachable [`LadderVolume`] in front of the player if within reach.
    fn find_ladder(&self, foot_pos: Vec3, forward: Vec3) -> Option<LadderVolume>;

    /// Returns the water surface Y elevation at `xz`, if water is present.
    fn water_surface_y(&self, xz: [f32; 2]) -> Option<f32>;
}

/// Self-contained analytical world implementing [`PlayerWorldQuery`] with AABB colliders,
/// ladders, flat ground, and optional water plane.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SimplePlayerWorld {
    pub ground_y: f32,
    pub boxes: Vec<WorldBoxCollider>,
    pub ladders: Vec<LadderVolume>,
    pub water_y: Option<f32>,
}

impl PlayerWorldQuery for SimplePlayerWorld {
    fn ground_height(&self, xz: [f32; 2], max_y: f32) -> Option<(f32, Vec3)> {
        let x = sanitize_f32(xz[0], 0.0);
        let z = sanitize_f32(xz[1], 0.0);
        let max_y = sanitize_f32(max_y, f32::MAX);

        let mut best_y: Option<f32> = if self.ground_y.is_finite() && self.ground_y <= max_y {
            Some(self.ground_y)
        } else {
            None
        };

        for b in &self.boxes {
            let (bmin, bmax) = b.normalized();
            if x >= bmin.x && x <= bmax.x && z >= bmin.z && z <= bmax.z && bmax.y <= max_y
                && best_y.is_none_or(|by| bmax.y > by)
            {
                best_y = Some(bmax.y);
            }
        }

        best_y.map(|y| (y, Vec3::Y))
    }

    fn has_ceiling_clearance(&self, foot_pos: Vec3, radius: f32, height: f32) -> bool {
        let foot = sanitize_vec3(foot_pos);
        let r = sanitize_f32(radius, 0.35).max(0.05);
        let h = sanitize_f32(height, 1.80).max(0.1);
        let r_inner = (r - 1e-4).max(0.0);
        let r_sq = r_inner * r_inner;
        let cap_bot = foot.y + 0.05;
        let cap_top = foot.y + h;

        for b in &self.boxes {
            let (bmin, bmax) = b.normalized();
            if bmax.y <= cap_bot || bmin.y >= cap_top {
                continue;
            }
            let cx = foot.x.clamp(bmin.x, bmax.x);
            let cz = foot.z.clamp(bmin.z, bmax.z);
            let dx = foot.x - cx;
            let dz = foot.z - cz;
            if dx * dx + dz * dz < r_sq {
                return false;
            }
        }
        true
    }

    fn resolve_horizontal_capsule(
        &self,
        _foot_pos: Vec3,
        radius: f32,
        height: f32,
        desired_pos: Vec3,
    ) -> Vec3 {
        let mut pos = sanitize_vec3(desired_pos);
        let r = sanitize_f32(radius, 0.35).max(0.05);
        let h = sanitize_f32(height, 1.80).max(0.1);
        let r_sq = r * r;

        for _ in 0..4 {
            let cap_bot = pos.y + 0.02;
            let cap_top = pos.y + h - 0.02;

            for b in &self.boxes {
                let (bmin, bmax) = b.normalized();
                if bmax.y <= cap_bot || bmin.y >= cap_top {
                    continue;
                }

                let cx = pos.x.clamp(bmin.x, bmax.x);
                let cz = pos.z.clamp(bmin.z, bmax.z);
                let dx = pos.x - cx;
                let dz = pos.z - cz;
                let dist_sq = dx * dx + dz * dz;

                if dist_sq < r_sq {
                    if dist_sq > 1e-10 {
                        let dist = dist_sq.sqrt();
                        let push = r - dist;
                        pos.x += (dx / dist) * push;
                        pos.z += (dz / dist) * push;
                    } else {
                        // Capsule center is inside the box XZ footprint; push out along shortest axis.
                        let d_neg_x = (pos.x - bmin.x).abs() + r;
                        let d_pos_x = (bmax.x - pos.x).abs() + r;
                        let d_neg_z = (pos.z - bmin.z).abs() + r;
                        let d_pos_z = (bmax.z - pos.z).abs() + r;
                        let min_d = d_neg_x.min(d_pos_x).min(d_neg_z).min(d_pos_z);
                        if (min_d - d_neg_x).abs() < 1e-6 {
                            pos.x = bmin.x - r;
                        } else if (min_d - d_pos_x).abs() < 1e-6 {
                            pos.x = bmax.x + r;
                        } else if (min_d - d_neg_z).abs() < 1e-6 {
                            pos.z = bmin.z - r;
                        } else {
                            pos.z = bmax.z + r;
                        }
                    }
                }
            }
        }

        pos.y = desired_pos.y;
        sanitize_vec3(pos)
    }

    fn probe_mantle_ledge(
        &self,
        foot_pos: Vec3,
        forward: Vec3,
        min_h: f32,
        max_h: f32,
    ) -> Option<Vec3> {
        let foot = sanitize_vec3(foot_pos);
        let fwd_raw = sanitize_vec3(forward);
        let fwd = Vec3::new(fwd_raw.x, 0.0, fwd_raw.z).try_normalize()?;
        let min_h = sanitize_f32(min_h, 0.6).max(0.05);
        let max_h = sanitize_f32(max_h, 1.85).max(min_h);

        let mut best: Option<(f32, Vec3)> = None;

        for b in &self.boxes {
            let (bmin, bmax) = b.normalized();
            let ledge_h = bmax.y - foot.y;
            if ledge_h < min_h || ledge_h > max_h {
                continue;
            }

            let cx = foot.x.clamp(bmin.x, bmax.x);
            let cz = foot.z.clamp(bmin.z, bmax.z);
            let to_box = Vec3::new(cx - foot.x, 0.0, cz - foot.z);
            let dist = to_box.length();
            if dist > 0.95 {
                continue;
            }
            if dist > 0.05 && to_box.normalize().dot(fwd) < 0.35 {
                continue;
            }

            let half_x = (bmax.x - bmin.x) * 0.5;
            let half_z = (bmax.z - bmin.z) * 0.5;
            let land_x = if half_x > 0.16 {
                (cx + fwd.x * 0.40).clamp(bmin.x + 0.15, bmax.x - 0.15)
            } else {
                (bmin.x + bmax.x) * 0.5
            };
            let land_z = if half_z > 0.16 {
                (cz + fwd.z * 0.40).clamp(bmin.z + 0.15, bmax.z - 0.15)
            } else {
                (bmin.z + bmax.z) * 0.5
            };
            let landing = Vec3::new(land_x, bmax.y, land_z);

            if !self.has_ceiling_clearance(landing, 0.30, 1.10) {
                continue;
            }

            if best.is_none_or(|(best_d, _)| dist < best_d) {
                best = Some((dist, landing));
            }
        }

        best.map(|(_, pt)| pt)
    }

    fn find_ladder(&self, foot_pos: Vec3, forward: Vec3) -> Option<LadderVolume> {
        let foot = sanitize_vec3(foot_pos);
        let fwd_raw = sanitize_vec3(forward);
        let fwd = Vec3::new(fwd_raw.x, 0.0, fwd_raw.z)
            .try_normalize()
            .unwrap_or(Vec3::Z);

        let mut best: Option<(f32, LadderVolume)> = None;

        for ladder in &self.ladders {
            let bot = sanitize_vec3(ladder.bottom);
            let top = sanitize_vec3(ladder.top);
            let y_min = bot.y.min(top.y);
            let y_max = bot.y.max(top.y);
            if foot.y < y_min - 0.5 || foot.y > y_max + 0.25 {
                continue;
            }

            let t = ((foot.y - y_min) / (y_max - y_min).max(0.01)).clamp(0.0, 1.0);
            let center = bot.lerp(top, t);
            let n_raw = sanitize_vec3(ladder.normal);
            let normal = Vec3::new(n_raw.x, 0.0, n_raw.z)
                .try_normalize()
                .unwrap_or(Vec3::Z);
            let tangent = Vec3::new(-normal.z, 0.0, normal.x);

            let delta = Vec3::new(foot.x - center.x, 0.0, foot.z - center.z);
            let along_normal = delta.dot(normal);
            let along_width = delta.dot(tangent).abs();
            let hw = sanitize_f32(ladder.half_width, 0.4).max(0.2);

            if !(-0.35..=0.95).contains(&along_normal) || along_width > hw + 0.35 {
                continue;
            }
            // Player must be facing roughly toward the ladder (-normal).
            if fwd.dot(-normal) < 0.25 {
                continue;
            }

            let dist = delta.length();
            if best.is_none_or(|(best_d, _)| dist < best_d) {
                best = Some((
                    dist,
                    LadderVolume {
                        bottom: bot,
                        top,
                        normal,
                        half_width: hw,
                    },
                ));
            }
        }

        best.map(|(_, l)| l)
    }

    fn water_surface_y(&self, _xz: [f32; 2]) -> Option<f32> {
        self.water_y.filter(|y| y.is_finite())
    }
}

// ============================================================================
// 3. Controller State, Input & Output
// ============================================================================

/// Active locomotion / posture stance of [`PlayerController`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlayerStance {
    #[default]
    Standing,
    Crouching,
    Prone,
    Sprinting,
    Airborne,
    Mantling,
    Ladder,
    Swimming,
}

/// Per-tick control inputs consumed by [`PlayerController::step`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlayerControlInput {
    pub move_forward: f32,
    pub move_right: f32,
    pub yaw_rad: f32,
    pub pitch_rad: f32,
    pub sprint: bool,
    pub crouch: bool,
    pub prone: bool,
    pub lean_left: bool,
    pub lean_right: bool,
    pub jump_pressed: bool,
    pub aiming: bool,
    pub hold_breath: bool,
    pub dive: bool,
    pub surface: bool,
}

/// Per-tick simulation snapshot emitted by [`PlayerController::step`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerStepOutput {
    pub position: Vec3,
    pub velocity: Vec3,
    pub yaw_rad: f32,
    pub pitch_rad: f32,
    pub stance: PlayerStance,
    pub capsule_height_m: f32,
    pub lean: f32,
    pub lean_roll_rad: f32,
    pub eye_world: Vec3,
    pub hitbox_top_y: f32,
    pub grounded: bool,
    pub stamina: f32,
    pub exhausted: bool,
    pub breath_s: f32,
    pub weapon_lowered: bool,
    pub fall_damage: f32,
    pub drown_damage: f32,
}

impl PlayerStepOutput {
    /// Converts this controller frame into a [`crate::smart_anim::SmartAnimInput`] ready for
    /// driving the Smart Motion Brain pipeline.
    pub fn to_smart_anim_input(&self, aiming: bool, firing: bool) -> crate::smart_anim::SmartAnimInput {
        let pos = sanitize_vec3(self.position);
        let vel = sanitize_vec3(self.velocity);
        let yaw = wrap_angle(self.yaw_rad);
        let pitch = sanitize_f32(self.pitch_rad, 0.0).clamp(-1.52, 1.52);
        let lean = sanitize_f32(self.lean, 0.0).clamp(-1.0, 1.0);
        let eye = sanitize_vec3(self.eye_world);

        crate::smart_anim::SmartAnimInput {
            world_pos: pos,
            facing_yaw_rad: yaw,
            velocity_world: vel,
            desired_velocity_world: vel,
            desired_facing_yaw_rad: yaw,
            grounded: self.grounded,
            crouching: matches!(self.stance, PlayerStance::Crouching | PlayerStance::Prone),
            aiming: aiming && !self.weapon_lowered,
            firing: firing && !self.weapon_lowered,
            mantle_requested: self.stance == PlayerStance::Mantling,
            peek_dir: lean,
            camera_pos_world: Some(eye),
            aim_yaw_rad: yaw,
            aim_pitch_rad: pitch,
            ..Default::default()
        }
    }
}

/// Stateful, data-driven player character controller.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerController {
    pub config: PlayerControllerConfig,
    pub position: Vec3,
    pub velocity: Vec3,
    pub yaw_rad: f32,
    pub pitch_rad: f32,
    pub stance: PlayerStance,
    pub capsule_height_m: f32,
    pub lean: f32,
    pub grounded: bool,
    pub stamina: f32,
    pub exhausted: bool,
    pub breath_s: f32,

    stamina_regen_delay_timer: f32,
    airborne_peak_y: f32,
    mantle_start: Vec3,
    mantle_target: Vec3,
    mantle_elapsed_s: f32,
    active_ladder: Option<LadderVolume>,
    ladder_reattach_cooldown_s: f32,
}

impl Default for PlayerController {
    fn default() -> Self {
        Self::new(PlayerControllerConfig::default(), Vec3::ZERO)
    }
}

impl PlayerController {
    /// Creates a new [`PlayerController`] spawned at `spawn_pos` with sanitized configuration.
    pub fn new(config: PlayerControllerConfig, spawn_pos: Vec3) -> Self {
        let cfg = config.sanitized();
        let pos = sanitize_vec3(spawn_pos);
        Self {
            capsule_height_m: cfg.standing_height_m,
            stamina: cfg.max_stamina,
            breath_s: cfg.max_breath_s,
            config: cfg,
            position: pos,
            velocity: Vec3::ZERO,
            yaw_rad: 0.0,
            pitch_rad: 0.0,
            stance: PlayerStance::Standing,
            lean: 0.0,
            grounded: true,
            exhausted: false,
            stamina_regen_delay_timer: 0.0,
            airborne_peak_y: pos.y,
            mantle_start: pos,
            mantle_target: pos,
            mantle_elapsed_s: 0.0,
            active_ladder: None,
            ladder_reattach_cooldown_s: 0.0,
        }
    }

    /// Advances the character controller by `dt` seconds against `world`.
    pub fn step(
        &mut self,
        input: &PlayerControlInput,
        world: &dyn PlayerWorldQuery,
        dt: f32,
    ) -> PlayerStepOutput {
        let cfg = self.config.sanitized();
        let dt = sanitize_f32(dt, 0.0).clamp(0.0, 0.25);

        // Sanitize persistent state in case fields were edited directly.
        self.position = sanitize_vec3(self.position);
        self.velocity = sanitize_vec3(self.velocity);
        self.yaw_rad = wrap_angle(sanitize_f32(input.yaw_rad, self.yaw_rad));
        self.pitch_rad = sanitize_f32(input.pitch_rad, self.pitch_rad).clamp(-1.52, 1.52);
        self.capsule_height_m = sanitize_f32(self.capsule_height_m, cfg.standing_height_m)
            .clamp(cfg.prone_height_m, cfg.standing_height_m);
        self.lean = sanitize_f32(self.lean, 0.0).clamp(-1.0, 1.0);
        self.stamina = sanitize_f32(self.stamina, cfg.max_stamina).clamp(0.0, cfg.max_stamina);
        self.breath_s = sanitize_f32(self.breath_s, cfg.max_breath_s).clamp(0.0, cfg.max_breath_s);
        self.airborne_peak_y = sanitize_f32(self.airborne_peak_y, self.position.y);
        self.ladder_reattach_cooldown_s =
            (sanitize_f32(self.ladder_reattach_cooldown_s, 0.0) - dt).max(0.0);

        let move_forward = sanitize_f32(input.move_forward, 0.0).clamp(-1.0, 1.0);
        let move_right = sanitize_f32(input.move_right, 0.0).clamp(-1.0, 1.0);

        let forward = Vec3::new(self.yaw_rad.sin(), 0.0, self.yaw_rad.cos());
        let right = Vec3::new(self.yaw_rad.cos(), 0.0, -self.yaw_rad.sin());
        let mut wish_dir = forward * move_forward + right * move_right;
        let wish_len = wish_dir.length();
        if wish_len > 1.0 {
            wish_dir /= wish_len;
        }

        let mut fall_damage = 0.0f32;
        let mut drown_damage = 0.0f32;

        // Water depth query at current position.
        let water_y = world
            .water_surface_y([self.position.x, self.position.z])
            .filter(|y| y.is_finite());
        let water_depth = water_y.map_or(0.0, |wy| wy - self.position.y);

        // Transition into swimming when water depth exceeds threshold (unless mantling or on ladder).
        if !matches!(self.stance, PlayerStance::Mantling | PlayerStance::Ladder)
            && water_depth > cfg.swim_enter_depth_m
        {
            self.stance = PlayerStance::Swimming;
            self.grounded = false;
            self.airborne_peak_y = self.position.y;
        }

        // Dispatch by active traversal mode.
        match self.stance {
            PlayerStance::Mantling => {
                self.step_mantling(&cfg, input, world, dt);
            }
            PlayerStance::Ladder => {
                self.step_ladder(&cfg, input, move_forward, dt);
            }
            PlayerStance::Swimming => {
                self.step_swimming(&cfg, input, world, wish_dir, water_y, dt);
            }
            _ => {
                // Check ladder attachment first.
                let mut attached_ladder = false;
                if self.ladder_reattach_cooldown_s <= 0.0
                    && move_forward > 0.25
                    && self.stance != PlayerStance::Prone
                {
                    if let Some(ladder) = world.find_ladder(self.position, forward) {
                        self.active_ladder = Some(ladder);
                        self.stance = PlayerStance::Ladder;
                        self.grounded = false;
                        self.velocity = Vec3::ZERO;
                        self.airborne_peak_y = self.position.y;
                        self.step_ladder(&cfg, input, move_forward, dt);
                        attached_ladder = true;
                    }
                }

                // Check ledge mantle trigger next.
                let mut started_mantle = false;
                if !attached_ladder
                    && input.jump_pressed
                    && !self.exhausted
                    && self.stamina >= cfg.mantle_stamina_cost
                {
                    if let Some(ledge_target) = world.probe_mantle_ledge(
                        self.position,
                        forward,
                        cfg.mantle_min_height_m,
                        cfg.mantle_max_height_m,
                    ) {
                        self.stamina = (self.stamina - cfg.mantle_stamina_cost).max(0.0);
                        self.stamina_regen_delay_timer = cfg.regen_delay_s;
                        if self.stamina <= 0.0 {
                            self.exhausted = true;
                        }
                        self.stance = PlayerStance::Mantling;
                        self.mantle_start = self.position;
                        self.mantle_target = sanitize_vec3(ledge_target);
                        self.mantle_elapsed_s = 0.0;
                        self.grounded = false;
                        self.velocity = Vec3::ZERO;
                        self.airborne_peak_y = self.position.y;
                        self.step_mantling(&cfg, input, world, dt);
                        started_mantle = true;
                    }
                }

                if !attached_ladder && !started_mantle {
                    fall_damage = self.step_ground_and_air(
                        &cfg,
                        input,
                        world,
                        wish_dir,
                        move_forward,
                        dt,
                    );
                }
            }
        }

        // Smooth capsule height transition with ceiling guard.
        let target_height = match self.stance {
            PlayerStance::Prone => cfg.prone_height_m,
            PlayerStance::Crouching => cfg.crouch_height_m,
            _ => cfg.standing_height_m,
        };
        let desired_height = move_towards(self.capsule_height_m, target_height, 6.0 * dt);
        if desired_height > self.capsule_height_m {
            if world.has_ceiling_clearance(self.position, cfg.radius_m, desired_height) {
                self.capsule_height_m = desired_height;
            }
        } else {
            self.capsule_height_m = desired_height;
        }

        // Q/E lean smoothing, roll angle, eye position & hitbox lift.
        let can_lean = matches!(self.stance, PlayerStance::Standing | PlayerStance::Crouching)
            && self.grounded;
        let target_lean = if can_lean {
            match (input.lean_left, input.lean_right) {
                (true, false) => -1.0,
                (false, true) => 1.0,
                _ => 0.0,
            }
        } else {
            0.0
        };
        let lean_alpha = if dt > 0.0 {
            1.0 - (-cfg.lean_speed * dt).exp()
        } else {
            0.0
        };
        self.lean = (self.lean + (target_lean - self.lean) * lean_alpha).clamp(-1.0, 1.0);
        if target_lean == 0.0 && self.lean.abs() < 1e-4 {
            self.lean = 0.0;
        }
        let lean_roll_rad = self.lean * cfg.max_lean_angle_deg.to_radians();

        let base_eye_h = (self.capsule_height_m - 0.14).max(0.25);
        let eye_world = self.position
            + Vec3::Y * base_eye_h
            + right * (self.lean * cfg.max_lean_offset_m);
        let hitbox_top_y =
            self.position.y + self.capsule_height_m + self.lean.abs() * cfg.lean_hitbox_lift_m;

        // Stamina drain, exhaustion lockout & regeneration.
        let horiz_speed_sq = self.velocity.x * self.velocity.x + self.velocity.z * self.velocity.z;
        let mut drain_per_s = 0.0f32;
        if self.stance == PlayerStance::Sprinting && horiz_speed_sq > 0.05 {
            drain_per_s += cfg.sprint_drain_per_s;
        }
        if input.hold_breath && input.aiming {
            drain_per_s += cfg.hold_breath_drain_per_s;
        }
        if self.stance == PlayerStance::Swimming && self.velocity.length_squared() > 0.05 {
            drain_per_s += cfg.swim_drain_per_s;
        }

        if drain_per_s > 0.0 {
            self.stamina = (self.stamina - drain_per_s * dt).max(0.0);
            self.stamina_regen_delay_timer = cfg.regen_delay_s;
            if self.stamina <= 0.0 {
                self.stamina = 0.0;
                self.exhausted = true;
                if self.stance == PlayerStance::Sprinting {
                    self.stance = PlayerStance::Standing;
                }
            }
        } else if self.stamina_regen_delay_timer > 0.0 {
            self.stamina_regen_delay_timer = (self.stamina_regen_delay_timer - dt).max(0.0);
        } else {
            self.stamina = (self.stamina + cfg.regen_per_s * dt).min(cfg.max_stamina);
            if self.exhausted && self.stamina >= cfg.exhausted_recovery_threshold {
                self.exhausted = false;
            }
        }

        // Breath & drowning (re-sample water at updated position).
        let final_water_y = world
            .water_surface_y([self.position.x, self.position.z])
            .filter(|y| y.is_finite());
        let head_underwater = final_water_y.is_some_and(|wy| eye_world.y < wy);
        if head_underwater {
            if self.breath_s > 0.0 {
                let next_breath = self.breath_s - dt;
                if next_breath < 0.0 {
                    drown_damage = (-next_breath) * cfg.drown_damage_per_s;
                    self.breath_s = 0.0;
                } else {
                    self.breath_s = next_breath;
                }
            } else {
                drown_damage = cfg.drown_damage_per_s * dt;
            }
        } else {
            self.breath_s = (self.breath_s + 4.0 * dt).min(cfg.max_breath_s);
        }

        let weapon_lowered = matches!(
            self.stance,
            PlayerStance::Sprinting
                | PlayerStance::Mantling
                | PlayerStance::Ladder
                | PlayerStance::Swimming
        );

        PlayerStepOutput {
            position: sanitize_vec3(self.position),
            velocity: sanitize_vec3(self.velocity),
            yaw_rad: self.yaw_rad,
            pitch_rad: self.pitch_rad,
            stance: self.stance,
            capsule_height_m: self.capsule_height_m,
            lean: self.lean,
            lean_roll_rad,
            eye_world: sanitize_vec3(eye_world),
            hitbox_top_y: sanitize_f32(hitbox_top_y, self.position.y + self.capsule_height_m),
            grounded: self.grounded,
            stamina: self.stamina,
            exhausted: self.exhausted,
            breath_s: self.breath_s,
            weapon_lowered,
            fall_damage: sanitize_f32(fall_damage, 0.0).max(0.0),
            drown_damage: sanitize_f32(drown_damage, 0.0).max(0.0),
        }
    }

    fn step_mantling(
        &mut self,
        cfg: &PlayerControllerConfig,
        input: &PlayerControlInput,
        world: &dyn PlayerWorldQuery,
        dt: f32,
    ) {
        self.mantle_elapsed_s += dt;
        let t = (self.mantle_elapsed_s / cfg.mantle_duration_s.max(0.05)).clamp(0.0, 1.0);
        let y_s = smoothstep((t * 1.4).clamp(0.0, 1.0));
        let xz_s = smoothstep(((t - 0.25) / 0.75).clamp(0.0, 1.0));

        let prev = self.position;
        self.position = Vec3::new(
            lerp_f32(self.mantle_start.x, self.mantle_target.x, xz_s),
            lerp_f32(self.mantle_start.y, self.mantle_target.y, y_s),
            lerp_f32(self.mantle_start.z, self.mantle_target.z, xz_s),
        );
        self.velocity = if dt > 1e-6 {
            (self.position - prev) / dt
        } else {
            Vec3::ZERO
        };
        self.grounded = false;
        self.airborne_peak_y = self.position.y;

        if t >= 1.0 {
            self.position = self.mantle_target;
            self.velocity = Vec3::ZERO;
            self.grounded = true;
            self.airborne_peak_y = self.position.y;
            self.stance = if input.crouch
                || !world.has_ceiling_clearance(self.position, cfg.radius_m, cfg.standing_height_m)
            {
                PlayerStance::Crouching
            } else {
                PlayerStance::Standing
            };
        }
    }

    fn step_ladder(
        &mut self,
        cfg: &PlayerControllerConfig,
        input: &PlayerControlInput,
        move_forward: f32,
        dt: f32,
    ) {
        let Some(ladder) = self.active_ladder else {
            self.stance = PlayerStance::Airborne;
            return;
        };

        self.grounded = false;
        self.airborne_peak_y = self.position.y;

        let n = Vec3::new(ladder.normal.x, 0.0, ladder.normal.z)
            .try_normalize()
            .unwrap_or(Vec3::Z);

        if input.jump_pressed {
            self.velocity =
                n * (cfg.walk_speed_mps * 0.6) + Vec3::Y * (cfg.jump_speed_mps * 0.6);
            self.active_ladder = None;
            self.ladder_reattach_cooldown_s = 0.35;
            self.stance = PlayerStance::Airborne;
            return;
        }

        let y_min = ladder.bottom.y.min(ladder.top.y);
        let y_max = ladder.bottom.y.max(ladder.top.y);
        let prev = self.position;
        let new_y = self.position.y + move_forward * cfg.ladder_speed_mps * dt;

        let t = ((new_y - y_min) / (y_max - y_min).max(0.01)).clamp(0.0, 1.0);
        let center = ladder.bottom.lerp(ladder.top, t);
        let standoff = cfg.radius_m + 0.05;
        self.position = Vec3::new(center.x + n.x * standoff, new_y, center.z + n.z * standoff);

        if self.position.y >= y_max && move_forward > 0.0 {
            let step_over = cfg.radius_m + 0.25;
            self.position = Vec3::new(
                ladder.top.x - n.x * step_over,
                y_max,
                ladder.top.z - n.z * step_over,
            );
            self.velocity = Vec3::ZERO;
            self.active_ladder = None;
            self.ladder_reattach_cooldown_s = 0.35;
            self.grounded = true;
            self.stance = PlayerStance::Standing;
        } else if self.position.y <= y_min && move_forward < 0.0 {
            self.position.y = y_min;
            self.velocity = Vec3::ZERO;
            self.active_ladder = None;
            self.ladder_reattach_cooldown_s = 0.35;
            self.grounded = true;
            self.stance = PlayerStance::Standing;
        } else {
            self.velocity = if dt > 1e-6 {
                (self.position - prev) / dt
            } else {
                Vec3::ZERO
            };
        }
    }

    fn step_swimming(
        &mut self,
        cfg: &PlayerControllerConfig,
        input: &PlayerControlInput,
        world: &dyn PlayerWorldQuery,
        wish_dir: Vec3,
        water_y: Option<f32>,
        dt: f32,
    ) {
        self.grounded = false;
        self.airborne_peak_y = self.position.y;

        let Some(wy) = water_y else {
            self.stance = PlayerStance::Airborne;
            return;
        };

        let horiz_vel = wish_dir * cfg.swim_speed_mps;
        let vert_vel = if input.surface && !input.dive {
            cfg.swim_speed_mps * 0.75
        } else if input.dive && !input.surface {
            -cfg.swim_speed_mps * 0.75
        } else {
            // Gentle neutral buoyancy near surface floating depth.
            let target_float_y = wy - cfg.swim_enter_depth_m;
            ((target_float_y - self.position.y) * 2.0)
                .clamp(-cfg.swim_speed_mps * 0.4, cfg.swim_speed_mps * 0.4)
        };

        let old_pos = self.position;
        let mut desired = self.position + Vec3::new(horiz_vel.x, vert_vel, horiz_vel.z) * dt;

        // Prevent swimming above the water surface float ceiling.
        let max_swim_y = wy - cfg.swim_enter_depth_m * 0.70;
        if desired.y > max_swim_y {
            desired.y = max_swim_y;
        }

        // Prevent sinking through seabed.
        if let Some((gy, _)) = world.ground_height([desired.x, desired.z], desired.y + 0.5) {
            if desired.y < gy {
                desired.y = gy;
            }
        }

        let resolved = world.resolve_horizontal_capsule(
            self.position,
            cfg.radius_m,
            self.capsule_height_m,
            desired,
        );
        self.position = resolved;
        self.velocity = if dt > 1e-6 {
            (self.position - old_pos) / dt
        } else {
            Vec3::ZERO
        };

        // Exit swimming if water becomes shallow.
        let new_depth = world
            .water_surface_y([self.position.x, self.position.z])
            .filter(|y| y.is_finite())
            .map_or(0.0, |surface_y| surface_y - self.position.y);
        if new_depth <= cfg.swim_enter_depth_m * 0.85 {
            if let Some((gy, _)) =
                world.ground_height([self.position.x, self.position.z], self.position.y + 0.25)
            {
                if (self.position.y - gy).abs() <= 0.25 {
                    self.position.y = gy;
                    self.grounded = true;
                    self.stance = PlayerStance::Standing;
                    return;
                }
            }
            self.stance = PlayerStance::Airborne;
        }
    }

    fn step_ground_and_air(
        &mut self,
        cfg: &PlayerControllerConfig,
        input: &PlayerControlInput,
        world: &dyn PlayerWorldQuery,
        wish_dir: Vec3,
        move_forward: f32,
        dt: f32,
    ) -> f32 {
        let mut fall_damage = 0.0f32;

        // Resolve grounded stance transitions with ceiling clearance guards.
        if self.grounded {
            let can_stand =
                world.has_ceiling_clearance(self.position, cfg.radius_m, cfg.standing_height_m);
            let can_crouch =
                world.has_ceiling_clearance(self.position, cfg.radius_m, cfg.crouch_height_m);

            let can_sprint = input.sprint
                && move_forward > 0.1
                && !input.crouch
                && !input.prone
                && !input.aiming
                && !self.exhausted
                && self.stamina > 0.0
                && can_stand;

            self.stance = if input.prone {
                PlayerStance::Prone
            } else if input.crouch {
                if can_crouch {
                    PlayerStance::Crouching
                } else {
                    PlayerStance::Prone
                }
            } else if can_sprint {
                PlayerStance::Sprinting
            } else if can_stand {
                PlayerStance::Standing
            } else if can_crouch {
                PlayerStance::Crouching
            } else {
                PlayerStance::Prone
            };
        } else {
            self.stance = PlayerStance::Airborne;
        }

        // Jump initiation.
        if self.grounded
            && input.jump_pressed
            && self.stance != PlayerStance::Prone
            && world.has_ceiling_clearance(self.position, cfg.radius_m, cfg.standing_height_m)
        {
            self.velocity.y = cfg.jump_speed_mps;
            self.grounded = false;
            self.stance = PlayerStance::Airborne;
            self.airborne_peak_y = self.position.y;
        }

        // Compute target horizontal speed.
        let mut speed = match self.stance {
            PlayerStance::Standing | PlayerStance::Airborne => cfg.walk_speed_mps,
            PlayerStance::Sprinting => cfg.sprint_speed_mps,
            PlayerStance::Crouching => cfg.crouch_speed_mps,
            PlayerStance::Prone => cfg.prone_speed_mps,
            _ => cfg.walk_speed_mps,
        };
        if input.aiming && self.stance != PlayerStance::Sprinting {
            speed *= cfg.ads_speed_multiplier;
        }

        let target_vel_xz = wish_dir * speed;
        if self.grounded {
            self.velocity.x = target_vel_xz.x;
            self.velocity.z = target_vel_xz.z;
        } else {
            let air_blend = (3.5 * dt).clamp(0.0, 1.0);
            self.velocity.x = lerp_f32(self.velocity.x, target_vel_xz.x, air_blend);
            self.velocity.z = lerp_f32(self.velocity.z, target_vel_xz.z, air_blend);
        }

        // Horizontal movement + collision resolution (with step-up when grounded).
        let old_pos = self.position;
        let desired_xz = Vec3::new(
            self.position.x + self.velocity.x * dt,
            self.position.y,
            self.position.z + self.velocity.z * dt,
        );
        let mut resolved = world.resolve_horizontal_capsule(
            self.position,
            cfg.radius_m,
            self.capsule_height_m,
            desired_xz,
        );

        if self.grounded && cfg.step_height_m > 0.01 {
            let wanted_move = Vec3::new(desired_xz.x - old_pos.x, 0.0, desired_xz.z - old_pos.z);
            let actual_move = Vec3::new(resolved.x - old_pos.x, 0.0, resolved.z - old_pos.z);
            if wanted_move.length_squared() > 1e-6
                && actual_move.length_squared() < wanted_move.length_squared() * 0.5
            {
                let stepped_origin = self.position + Vec3::Y * cfg.step_height_m;
                let stepped_desired = desired_xz + Vec3::Y * cfg.step_height_m;
                let stepped_resolved = world.resolve_horizontal_capsule(
                    stepped_origin,
                    cfg.radius_m,
                    self.capsule_height_m,
                    stepped_desired,
                );
                let stepped_move =
                    Vec3::new(stepped_resolved.x - old_pos.x, 0.0, stepped_resolved.z - old_pos.z);
                if stepped_move.length_squared() > actual_move.length_squared() {
                    if let Some((gy, normal)) = world.ground_height(
                        [stepped_resolved.x, stepped_resolved.z],
                        self.position.y + cfg.step_height_m + 0.02,
                    ) {
                        let min_ny = cfg.max_slope_deg.to_radians().cos();
                        if normal.y >= min_ny
                            && gy > self.position.y
                            && gy <= self.position.y + cfg.step_height_m + 0.02
                            && world.has_ceiling_clearance(
                                Vec3::new(stepped_resolved.x, gy, stepped_resolved.z),
                                cfg.radius_m,
                                self.capsule_height_m,
                            )
                        {
                            resolved = Vec3::new(stepped_resolved.x, gy, stepped_resolved.z);
                        }
                    }
                }
            }
        }

        self.position.x = resolved.x;
        self.position.z = resolved.z;
        if self.grounded {
            self.position.y = resolved.y;
        }
        if dt > 1e-6 {
            self.velocity.x = (self.position.x - old_pos.x) / dt;
            self.velocity.z = (self.position.z - old_pos.z) / dt;
        }

        // Vertical gravity integration when airborne.
        if !self.grounded {
            self.velocity.y -= cfg.gravity_mps2 * dt;
            let next_y = self.position.y + self.velocity.y * dt;
            if self.velocity.y > 0.0
                && !world.has_ceiling_clearance(
                    Vec3::new(self.position.x, next_y, self.position.z),
                    cfg.radius_m,
                    self.capsule_height_m,
                )
            {
                self.velocity.y = 0.0;
            } else {
                self.position.y = next_y;
            }
            self.airborne_peak_y = self.airborne_peak_y.max(self.position.y);
        }

        // Ground contact, landing & fall damage.
        let probe_max_y = if self.grounded {
            self.position.y + cfg.step_height_m
        } else {
            self.position.y + 0.05
        };
        let min_normal_y = cfg.max_slope_deg.to_radians().cos();

        if let Some((gy, normal)) = world.ground_height([self.position.x, self.position.z], probe_max_y)
        {
            let walkable = normal.y >= min_normal_y;
            if self.grounded {
                if walkable && (self.position.y - gy) <= cfg.step_height_m {
                    self.position.y = gy;
                    self.velocity.y = 0.0;
                    self.airborne_peak_y = gy;
                } else if self.position.y > gy + cfg.step_height_m {
                    self.grounded = false;
                    self.stance = PlayerStance::Airborne;
                    self.airborne_peak_y = self.position.y;
                }
            } else if walkable && self.velocity.y <= 0.0 && self.position.y <= gy + 0.02 {
                self.position.y = gy;
                self.velocity.y = 0.0;
                self.grounded = true;
                let fall_height = (self.airborne_peak_y - gy).max(0.0);
                if fall_height > cfg.safe_fall_height_m {
                    fall_damage = (fall_height - cfg.safe_fall_height_m) * cfg.fall_damage_per_m;
                }
                self.airborne_peak_y = gy;
                self.stance = if input.prone {
                    PlayerStance::Prone
                } else if input.crouch
                    || !world.has_ceiling_clearance(
                        self.position,
                        cfg.radius_m,
                        cfg.standing_height_m,
                    )
                {
                    PlayerStance::Crouching
                } else {
                    PlayerStance::Standing
                };
            }
        } else if self.grounded {
            self.grounded = false;
            self.stance = PlayerStance::Airborne;
            self.airborne_peak_y = self.position.y;
        }

        fall_damage
    }
}

// ============================================================================
// 4. Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn step_n(
        ctrl: &mut PlayerController,
        input: &PlayerControlInput,
        world: &dyn PlayerWorldQuery,
        steps: usize,
        dt: f32,
    ) -> PlayerStepOutput {
        let mut out = ctrl.step(input, world, dt);
        for _ in 1..steps {
            out = ctrl.step(input, world, dt);
        }
        out
    }

    #[test]
    fn stances_lean_and_stamina_exhaustion_behave_deterministically() {
        let cfg = PlayerControllerConfig::default();
        let world = SimplePlayerWorld {
            ground_y: 0.0,
            ..Default::default()
        };
        let mut ctrl = PlayerController::new(cfg.clone(), Vec3::ZERO);
        let dt = 1.0 / 60.0;

        // 1. Walk speed & standing height
        let walk_in = PlayerControlInput {
            move_forward: 1.0,
            ..Default::default()
        };
        let out = step_n(&mut ctrl, &walk_in, &world, 10, dt);
        assert_eq!(out.stance, PlayerStance::Standing);
        assert!((out.velocity.z - cfg.walk_speed_mps).abs() < 1e-3);
        assert!((out.capsule_height_m - cfg.standing_height_m).abs() < 1e-3);
        assert!(!out.weapon_lowered);

        // 2. Crouch speed & capsule height
        let crouch_in = PlayerControlInput {
            move_forward: 1.0,
            crouch: true,
            ..Default::default()
        };
        let out = step_n(&mut ctrl, &crouch_in, &world, 30, dt);
        assert_eq!(out.stance, PlayerStance::Crouching);
        assert!((out.velocity.z - cfg.crouch_speed_mps).abs() < 1e-3);
        assert!((out.capsule_height_m - cfg.crouch_height_m).abs() < 1e-3);

        // 3. Prone speed & capsule height
        let prone_in = PlayerControlInput {
            move_forward: 1.0,
            prone: true,
            ..Default::default()
        };
        let out = step_n(&mut ctrl, &prone_in, &world, 30, dt);
        assert_eq!(out.stance, PlayerStance::Prone);
        assert!((out.velocity.z - cfg.prone_speed_mps).abs() < 1e-3);
        assert!((out.capsule_height_m - cfg.prone_height_m).abs() < 1e-3);

        // 4. Stand back up and test Q/E lean lateral offset & hitbox lift
        let stand_in = PlayerControlInput::default();
        let base_out = step_n(&mut ctrl, &stand_in, &world, 40, dt);
        assert_eq!(base_out.stance, PlayerStance::Standing);
        let base_eye_x = base_out.eye_world.x;
        let base_hitbox_top = base_out.hitbox_top_y;

        let lean_right_in = PlayerControlInput {
            lean_right: true,
            ..Default::default()
        };
        let lean_out = step_n(&mut ctrl, &lean_right_in, &world, 45, dt);
        assert!(lean_out.lean > 0.9);
        assert!(lean_out.lean_roll_rad > 0.2);
        assert!(
            (lean_out.eye_world.x - base_eye_x) > cfg.max_lean_offset_m * 0.85,
            "expected lateral eye offset from right lean"
        );
        assert!(
            (lean_out.hitbox_top_y - base_hitbox_top) > cfg.lean_hitbox_lift_m * 0.85,
            "expected hitbox lift during lean"
        );

        // Verify SmartAnimInput bridge reflects lean & stance
        let anim_in = lean_out.to_smart_anim_input(true, false);
        assert!(anim_in.aiming);
        assert!(anim_in.peek_dir > 0.9);

        // 5. Sprint stamina drain -> exhaustion lockout -> regen recovery
        let sprint_in = PlayerControlInput {
            move_forward: 1.0,
            sprint: true,
            ..Default::default()
        };
        let first_sprint = ctrl.step(&sprint_in, &world, dt);
        assert_eq!(first_sprint.stance, PlayerStance::Sprinting);
        assert!((first_sprint.velocity.z - cfg.sprint_speed_mps).abs() < 1e-3);
        assert!(first_sprint.weapon_lowered);

        // Drain stamina completely until the exact exhaustion tick
        let mut exhausted_out = first_sprint;
        for _ in 0..900 {
            exhausted_out = ctrl.step(&sprint_in, &world, dt);
            if exhausted_out.exhausted {
                break;
            }
        }
        assert!(exhausted_out.exhausted);
        assert!(exhausted_out.stamina <= 1e-3);
        assert_eq!(exhausted_out.stance, PlayerStance::Standing);

        // Wait past regen delay (1.1s) + partial regen (0.5s -> ~8 stamina < 20 threshold)
        let idle = PlayerControlInput::default();
        let partial_regen = step_n(&mut ctrl, &idle, &world, 96, dt);
        assert!(partial_regen.stamina > 1.0);
        assert!(partial_regen.stamina < cfg.exhausted_recovery_threshold);
        assert!(partial_regen.exhausted);

        // Trying to sprint while exhausted must remain locked out
        let locked_out = ctrl.step(&sprint_in, &world, dt);
        assert_eq!(locked_out.stance, PlayerStance::Standing);
        assert!(locked_out.exhausted);

        // Wait until stamina recovers past threshold (>= 20.0)
        let recovered = step_n(&mut ctrl, &idle, &world, 180, dt);
        assert!(!recovered.exhausted);
        assert!(recovered.stamina >= cfg.exhausted_recovery_threshold);

        let can_sprint_again = ctrl.step(&sprint_in, &world, dt);
        assert_eq!(can_sprint_again.stance, PlayerStance::Sprinting);
    }

    #[test]
    fn world_collision_mantle_ladder_swimming_and_fall_damage() {
        let cfg = PlayerControllerConfig::default();
        let dt = 1.0 / 60.0;

        // 1. Wall blocking & diagonal sliding
        let wall_world = SimplePlayerWorld {
            ground_y: 0.0,
            boxes: vec![WorldBoxCollider {
                min: Vec3::new(-5.0, 0.0, 2.0),
                max: Vec3::new(5.0, 3.0, 2.5),
            }],
            ..Default::default()
        };
        let mut ctrl = PlayerController::new(cfg.clone(), Vec3::new(0.0, 0.0, 0.5));
        let diag_in = PlayerControlInput {
            move_forward: 1.0,
            move_right: 1.0,
            ..Default::default()
        };
        let out = step_n(&mut ctrl, &diag_in, &wall_world, 90, dt);
        assert!(
            out.position.z <= 2.0 - cfg.radius_m + 0.02,
            "player penetrated wall: z={}",
            out.position.z
        );
        assert!(
            out.position.x > 1.5,
            "player failed to slide laterally along wall: x={}",
            out.position.x
        );

        // 2. Low ceiling prevents crouch -> stand
        let ceiling_world = SimplePlayerWorld {
            ground_y: 0.0,
            boxes: vec![WorldBoxCollider {
                min: Vec3::new(-2.0, 1.35, -2.0),
                max: Vec3::new(2.0, 2.0, 2.0),
            }],
            ..Default::default()
        };
        let mut ctrl = PlayerController::new(cfg.clone(), Vec3::ZERO);
        ctrl.capsule_height_m = cfg.crouch_height_m;
        ctrl.stance = PlayerStance::Crouching;
        let stand_attempt = PlayerControlInput::default();
        let out = step_n(&mut ctrl, &stand_attempt, &ceiling_world, 30, dt);
        assert_eq!(out.stance, PlayerStance::Crouching);
        assert!(out.capsule_height_m <= 1.35);

        // 3. Ledge mantle climbs onto 1.2m box & deducts stamina
        let mantle_world = SimplePlayerWorld {
            ground_y: 0.0,
            boxes: vec![WorldBoxCollider {
                min: Vec3::new(-1.0, 0.0, 0.5),
                max: Vec3::new(1.0, 1.2, 2.5),
            }],
            ..Default::default()
        };
        let mut ctrl = PlayerController::new(cfg.clone(), Vec3::new(0.0, 0.0, 0.0));
        let start_stamina = ctrl.stamina;
        let mantle_trigger = PlayerControlInput {
            jump_pressed: true,
            ..Default::default()
        };
        let first = ctrl.step(&mantle_trigger, &mantle_world, dt);
        assert_eq!(first.stance, PlayerStance::Mantling);
        assert!(first.weapon_lowered);
        assert!(
            (start_stamina - first.stamina - cfg.mantle_stamina_cost).abs() < 1e-3,
            "expected mantle stamina deduction"
        );
        let after_mantle = step_n(&mut ctrl, &PlayerControlInput::default(), &mantle_world, 45, dt);
        assert_eq!(after_mantle.stance, PlayerStance::Standing);
        assert!((after_mantle.position.y - 1.2).abs() < 0.05);
        assert!(after_mantle.position.z >= 0.5);

        // 4. Ladder attach, climb up, and top-detach onto elevated platform
        let ladder_world = SimplePlayerWorld {
            ground_y: 0.0,
            boxes: vec![WorldBoxCollider {
                min: Vec3::new(-2.0, 0.0, 1.0),
                max: Vec3::new(2.0, 3.0, 5.0),
            }],
            ladders: vec![LadderVolume {
                bottom: Vec3::new(0.0, 0.0, 1.0),
                top: Vec3::new(0.0, 3.0, 1.0),
                normal: Vec3::new(0.0, 0.0, -1.0),
                half_width: 0.5,
            }],
            ..Default::default()
        };
        let mut ctrl = PlayerController::new(cfg.clone(), Vec3::new(0.0, 0.0, 0.5));
        let climb_in = PlayerControlInput {
            move_forward: 1.0,
            ..Default::default()
        };
        let attach = ctrl.step(&climb_in, &ladder_world, dt);
        assert_eq!(attach.stance, PlayerStance::Ladder);
        assert!(attach.weapon_lowered);
        let mid_climb = step_n(&mut ctrl, &climb_in, &ladder_world, 30, dt);
        assert_eq!(mid_climb.stance, PlayerStance::Ladder);
        assert!(mid_climb.position.y > 0.8);
        // Climb past top (3.0m / 2.2mps ~= 1.36s -> 90 more steps)
        let top_out = step_n(&mut ctrl, &climb_in, &ladder_world, 90, dt);
        assert_eq!(top_out.stance, PlayerStance::Standing);
        assert!((top_out.position.y - 3.0).abs() < 0.05);

        // 5. Swimming (> 1.35m water depth), dive, weapon lowered, breath drain & drowning
        let water_world = SimplePlayerWorld {
            ground_y: 0.0,
            water_y: Some(3.0),
            ..Default::default()
        };
        let mut ctrl = PlayerController::new(cfg.clone(), Vec3::new(0.0, 1.0, 0.0));
        let swim_out = ctrl.step(&PlayerControlInput::default(), &water_world, dt);
        assert_eq!(swim_out.stance, PlayerStance::Swimming);
        assert!(swim_out.weapon_lowered);

        let dive_in = PlayerControlInput {
            dive: true,
            ..Default::default()
        };
        let dived = step_n(&mut ctrl, &dive_in, &water_world, 60, dt);
        assert_eq!(dived.stance, PlayerStance::Swimming);
        assert!(dived.eye_world.y < 3.0);
        assert!(dived.breath_s < cfg.max_breath_s);

        // Drain remaining breath and verify drowning damage
        ctrl.breath_s = 0.05;
        let drown_out = step_n(&mut ctrl, &dive_in, &water_world, 10, dt);
        assert!(drown_out.breath_s <= 1e-4);
        assert!(drown_out.drown_damage > 0.0);

        // 6. Fall > 4.2m deals fall damage
        let flat_world = SimplePlayerWorld {
            ground_y: 0.0,
            ..Default::default()
        };
        let mut ctrl = PlayerController::new(cfg.clone(), Vec3::new(0.0, 6.0, 0.0));
        ctrl.grounded = false;
        ctrl.stance = PlayerStance::Airborne;
        ctrl.airborne_peak_y = 6.0;
        let mut total_fall_dmg = 0.0f32;
        for _ in 0..120 {
            let o = ctrl.step(&PlayerControlInput::default(), &flat_world, dt);
            total_fall_dmg += o.fall_damage;
            if o.grounded {
                break;
            }
        }
        let expected_dmg = (6.0 - cfg.safe_fall_height_m) * cfg.fall_damage_per_m;
        assert!(
            (total_fall_dmg - expected_dmg).abs() < 1.0,
            "expected ~{} fall damage, got {}",
            expected_dmg,
            total_fall_dmg
        );
    }

    #[test]
    fn config_json_roundtrip_and_nan_sanitization() {
        let cfg = PlayerControllerConfig::default();
        assert!((cfg.safe_fall_height_m - 4.2).abs() < 1e-5);
        assert!((cfg.fall_damage_per_m - 15.0).abs() < 1e-5);
        assert!((cfg.mantle_stamina_cost - 12.5).abs() < 1e-5);
        assert!((cfg.max_stamina - 120.0).abs() < 1e-5);
        assert!((cfg.sprint_drain_per_s - 14.0).abs() < 1e-5);
        assert!((cfg.hold_breath_drain_per_s - 11.0).abs() < 1e-5);
        assert!((cfg.swim_drain_per_s - 5.5).abs() < 1e-5);
        assert!((cfg.swim_enter_depth_m - 1.35).abs() < 1e-5);
        assert!((cfg.max_breath_s - 32.0).abs() < 1e-5);
        let json = cfg.to_json().expect("serialize config");
        let parsed = PlayerControllerConfig::from_json(&json).expect("deserialize config");
        assert_eq!(cfg, parsed);

        // NaN / Infinity inputs must produce strictly finite outputs
        let bad_cfg = PlayerControllerConfig {
            walk_speed_mps: f32::NAN,
            gravity_mps2: f32::INFINITY,
            max_stamina: f32::NEG_INFINITY,
            ..Default::default()
        };
        let world = SimplePlayerWorld {
            ground_y: 0.0,
            ..Default::default()
        };
        let mut ctrl = PlayerController::new(bad_cfg, Vec3::new(f32::NAN, f32::INFINITY, 0.0));
        let bad_in = PlayerControlInput {
            move_forward: f32::NAN,
            move_right: f32::INFINITY,
            yaw_rad: f32::NEG_INFINITY,
            pitch_rad: f32::NAN,
            sprint: true,
            lean_left: true,
            ..Default::default()
        };
        let out = ctrl.step(&bad_in, &world, f32::NAN);
        assert!(out.position.is_finite());
        assert!(out.velocity.is_finite());
        assert!(out.yaw_rad.is_finite());
        assert!(out.pitch_rad.is_finite());
        assert!(out.capsule_height_m.is_finite());
        assert!(out.lean.is_finite());
        assert!(out.lean_roll_rad.is_finite());
        assert!(out.eye_world.is_finite());
        assert!(out.hitbox_top_y.is_finite());
        assert!(out.stamina.is_finite());
        assert!(out.breath_s.is_finite());
        assert!(out.fall_damage.is_finite());
        assert!(out.drown_damage.is_finite());
    }
}
