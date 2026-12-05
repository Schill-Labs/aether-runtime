//! Full-Body First-Person & Third-Person Weapon Rig and Socket System.
//!
//! Drives the **exact same 52-bone humanoid skeleton** for both First-Person (FP) and
//! Third-Person (TP) views:
//! - Data-driven `WeaponRigDef` & `SocketDef` with JSON serialization.
//! - Separate world FOV and weapon view FOV (`FirstPersonCameraSplit`).
//! - Head-bone FP camera anchoring that scales only the `Head` joint to `0.001` in FP
//!   so legs, torso, shoulders, and arms remain 100% visible when looking down.
//! - Rail-mounted light (`right_light_rail_local`) and laser (`top_laser_rail_local`)
//!   beams guaranteed to originate strictly from their rail sockets and run parallel
//!   to `barrel_dir_world = (muzzle_world - breech_world).normalize()` in both FP and TP.
//! - Recoil spring-damper, mass-scaled figure-8 sway (reduced by hold-breath), ADS blend,
//!   and weapon action state machine (`Ready`, `Firing`, `TacticalReload`, `EmptyReload`,
//!   `MagCheck`, `Lowered`) with two-hand analytical arm IK.

use crate::animation::{JointPose, Skeleton};
use crate::mixamo::{canonical_mixamo_role, normalize_mixamo_bone_name};
use crate::motion::{solve_hand_weapon_ik, HandWeaponIkTarget};
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

const MAX_DT_S: f32 = 0.1;
const MIN_FIRE_INTERVAL_S: f32 = 0.095;
const MAX_PITCH_RAD: f32 = 1.48; // ~85 deg
const MAX_LEAN_ROLL_RAD: f32 = 0.24; // ~13.7 deg
const MAX_LEAN_OFFSET_M: f32 = 0.14;
const HEAD_HIDE_SCALE: f32 = 0.001;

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
fn sanitize_arr3(v: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    [
        sanitize_f32(v[0], fallback[0]),
        sanitize_f32(v[1], fallback[1]),
        sanitize_f32(v[2], fallback[2]),
    ]
}

#[inline]
fn sanitize_vec3(v: Vec3, fallback: Vec3) -> Vec3 {
    if v.is_finite() {
        v
    } else {
        Vec3::new(
            sanitize_f32(v.x, fallback.x),
            sanitize_f32(v.y, fallback.y),
            sanitize_f32(v.z, fallback.z),
        )
    }
}

#[inline]
fn sanitize_quat(q: Quat) -> Quat {
    if q.is_finite() && q.length_squared() > 1.0e-8 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

#[inline]
fn sanitize_mat4(m: Mat4) -> Mat4 {
    if m.is_finite() {
        m
    } else {
        Mat4::IDENTITY
    }
}

#[inline]
fn smoothstep01(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

// ============================================================================
// 1. Data-Driven Socket & Weapon Definitions
// ============================================================================

/// Data-driven attachment socket relative to a named skeleton bone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SocketDef {
    pub name: String,
    pub parent_bone: String,
    pub local_offset: [f32; 3],
    pub local_euler_deg: [f32; 3],
}

impl SocketDef {
    /// Convert `local_euler_deg` (XYZ degrees) into a normalized quaternion.
    pub fn local_rotation(&self) -> Quat {
        let e = sanitize_arr3(self.local_euler_deg, [0.0, 0.0, 0.0]);
        sanitize_quat(Quat::from_euler(
            EulerRot::XYZ,
            e[0].to_radians(),
            e[1].to_radians(),
            e[2].to_radians(),
        ))
    }

    /// Evaluate this socket's world-space position and rotation given its parent bone's world pose.
    pub fn evaluate_world(&self, parent_pos: Vec3, parent_rot: Quat) -> (Vec3, Quat) {
        let p_pos = sanitize_vec3(parent_pos, Vec3::ZERO);
        let p_rot = sanitize_quat(parent_rot);
        let pos = evaluate_socket_world(p_pos, p_rot, self.local_offset);
        let rot = sanitize_quat(p_rot * self.local_rotation());
        (pos, rot)
    }
}

/// Complete data-driven definition for a weapon rig, attachment sockets, recoil, sway,
/// reload timings, and rail-mounted optical/illumination devices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeaponRigDef {
    pub id: String,
    pub weapon_fov_deg: f32,
    pub world_fov_deg: f32,
    pub ads_world_fov_deg: f32,
    pub attach_bone: String,
    /// Relative to chest in character space (Mixamo `-X` right shoulder, `+Y` up, `+Z` forward).
    pub hip_offset_local: [f32; 3],
    /// Relative to chest in character space when aiming down sights (aligned with eye-sight line).
    pub ads_offset_local: [f32; 3],
    pub primary_grip_local: [f32; 3],
    pub offhand_grip_local: [f32; 3],
    pub magazine_local: [f32; 3],
    pub breech_local: [f32; 3],
    pub muzzle_local: [f32; 3],
    pub optic_rail_local: [f32; 3],
    /// Top rail mount behind the front sight for rail laser emitter.
    pub top_laser_rail_local: [f32; 3],
    /// Right-side rail mount for weapon light emitter.
    pub right_light_rail_local: [f32; 3],
    pub weapon_mass_kg: f32,
    pub recoil_pitch_kick_rad: f32,
    pub recoil_yaw_kick_rad: f32,
    pub recoil_back_kick_m: f32,
    pub recoil_damping: f32,
    pub sway_amp_rad: f32,
    pub hold_breath_sway_scale: f32,
    pub tactical_reload_s: f32,
    pub empty_reload_s: f32,
    pub mag_check_s: f32,
    pub magazine_capacity: u32,
    pub mounted_light_cone_deg: f32,
    pub mounted_light_range_m: f32,
    pub mounted_laser_range_m: f32,
}

impl Default for WeaponRigDef {
    fn default() -> Self {
        Self::default_carbine()
    }
}

impl WeaponRigDef {
    /// Standard neutral carbine rig definition with Mixamo `-X` right-shoulder offsets
    /// and dedicated top-rail laser & right-rail weapon light sockets.
    pub fn default_carbine() -> Self {
        Self {
            id: "standard_carbine".to_string(),
            weapon_fov_deg: 58.0,
            world_fov_deg: 75.0,
            ads_world_fov_deg: 58.0,
            attach_bone: "mixamorig:RightHand".to_string(),
            hip_offset_local: [0.16, -0.17, 0.42],
            ads_offset_local: [0.0, -0.075, 0.34],
            primary_grip_local: [0.0, -0.04, -0.06],
            offhand_grip_local: [0.0, -0.02, 0.24],
            magazine_local: [0.0, -0.11, 0.08],
            breech_local: [0.0, 0.02, 0.02],
            muzzle_local: [0.0, 0.02, 0.56],
            optic_rail_local: [0.0, 0.07, 0.00],
            top_laser_rail_local: [0.0, 0.058, 0.38],
            right_light_rail_local: [-0.042, 0.015, 0.40],
            weapon_mass_kg: 3.2,
            recoil_pitch_kick_rad: 0.028,
            recoil_yaw_kick_rad: 0.008,
            recoil_back_kick_m: 0.032,
            recoil_damping: 14.0,
            sway_amp_rad: 0.014,
            hold_breath_sway_scale: 0.22,
            tactical_reload_s: 1.9,
            empty_reload_s: 2.4,
            mag_check_s: 1.2,
            magazine_capacity: 30,
            mounted_light_cone_deg: 34.0,
            mounted_light_range_m: 42.0,
            mounted_laser_range_m: 80.0,
        }
    }

    /// Deserialize a `WeaponRigDef` from JSON, sanitizing all numeric fields.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let parsed: Self = serde_json::from_str(json)?;
        Ok(parsed.sanitized())
    }

    /// Serialize this `WeaponRigDef` to formatted JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(&self.sanitized())
    }

    /// Return a copy with all floating-point parameters sanitized against NaN/Infinity
    /// and clamped to physically valid ranges.
    pub fn sanitized(&self) -> Self {
        let def = Self::default_carbine();
        Self {
            id: if self.id.trim().is_empty() {
                def.id
            } else {
                self.id.clone()
            },
            weapon_fov_deg: sanitize_f32(self.weapon_fov_deg, def.weapon_fov_deg).clamp(20.0, 120.0),
            world_fov_deg: sanitize_f32(self.world_fov_deg, def.world_fov_deg).clamp(30.0, 130.0),
            ads_world_fov_deg: sanitize_f32(self.ads_world_fov_deg, def.ads_world_fov_deg)
                .clamp(10.0, 120.0),
            attach_bone: if self.attach_bone.trim().is_empty() {
                def.attach_bone
            } else {
                self.attach_bone.clone()
            },
            hip_offset_local: sanitize_arr3(self.hip_offset_local, def.hip_offset_local),
            ads_offset_local: sanitize_arr3(self.ads_offset_local, def.ads_offset_local),
            primary_grip_local: sanitize_arr3(self.primary_grip_local, def.primary_grip_local),
            offhand_grip_local: sanitize_arr3(self.offhand_grip_local, def.offhand_grip_local),
            magazine_local: sanitize_arr3(self.magazine_local, def.magazine_local),
            breech_local: sanitize_arr3(self.breech_local, def.breech_local),
            muzzle_local: sanitize_arr3(self.muzzle_local, def.muzzle_local),
            optic_rail_local: sanitize_arr3(self.optic_rail_local, def.optic_rail_local),
            top_laser_rail_local: sanitize_arr3(self.top_laser_rail_local, def.top_laser_rail_local),
            right_light_rail_local: sanitize_arr3(
                self.right_light_rail_local,
                def.right_light_rail_local,
            ),
            weapon_mass_kg: sanitize_f32(self.weapon_mass_kg, def.weapon_mass_kg).clamp(0.3, 30.0),
            recoil_pitch_kick_rad: sanitize_f32(
                self.recoil_pitch_kick_rad,
                def.recoil_pitch_kick_rad,
            )
            .clamp(0.0, 0.5),
            recoil_yaw_kick_rad: sanitize_f32(self.recoil_yaw_kick_rad, def.recoil_yaw_kick_rad)
                .clamp(0.0, 0.5),
            recoil_back_kick_m: sanitize_f32(self.recoil_back_kick_m, def.recoil_back_kick_m)
                .clamp(0.0, 0.2),
            recoil_damping: sanitize_f32(self.recoil_damping, def.recoil_damping).clamp(1.0, 60.0),
            sway_amp_rad: sanitize_f32(self.sway_amp_rad, def.sway_amp_rad).clamp(0.0, 0.25),
            hold_breath_sway_scale: sanitize_f32(
                self.hold_breath_sway_scale,
                def.hold_breath_sway_scale,
            )
            .clamp(0.0, 1.0),
            tactical_reload_s: sanitize_f32(self.tactical_reload_s, def.tactical_reload_s)
                .clamp(0.2, 15.0),
            empty_reload_s: sanitize_f32(self.empty_reload_s, def.empty_reload_s).clamp(0.2, 15.0),
            mag_check_s: sanitize_f32(self.mag_check_s, def.mag_check_s).clamp(0.2, 10.0),
            magazine_capacity: self.magazine_capacity.max(1),
            mounted_light_cone_deg: sanitize_f32(
                self.mounted_light_cone_deg,
                def.mounted_light_cone_deg,
            )
            .clamp(1.0, 120.0),
            mounted_light_range_m: sanitize_f32(
                self.mounted_light_range_m,
                def.mounted_light_range_m,
            )
            .clamp(0.5, 500.0),
            mounted_laser_range_m: sanitize_f32(
                self.mounted_laser_range_m,
                def.mounted_laser_range_m,
            )
            .clamp(0.5, 500.0),
        }
    }
}

// ============================================================================
// 2. Enums, Inputs, and Outputs
// ============================================================================

/// Active camera perspective sharing the exact same 52-bone full-body skeleton.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum CameraViewMode {
    #[default]
    FirstPerson,
    ThirdPerson {
        /// `+1.0` for right-shoulder offset, `-1.0` for left-shoulder offset.
        shoulder_sign: f32,
        /// Distance behind the head/shoulder pivot in meters.
        distance_m: f32,
    },
}

/// Active weapon handling state driven by `FullBodyFirstPersonRig`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum WeaponActionState {
    #[default]
    Ready,
    Firing,
    TacticalReload {
        progress: f32,
    },
    EmptyReload {
        progress: f32,
    },
    MagCheck {
        progress: f32,
    },
    Lowered,
}

/// Camera split output separating world projection FOV from weapon rendering FOV.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FirstPersonCameraSplit {
    pub eye_world: Vec3,
    pub target_world: Vec3,
    pub up_world: Vec3,
    pub world_fov_deg: f32,
    pub weapon_fov_deg: f32,
    pub hide_head_mesh: bool,
}

/// Rail-mounted illumination or laser beam evaluated strictly from its weapon rail socket.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MountedDeviceBeam {
    pub enabled: bool,
    pub origin_world: Vec3,
    pub direction_world: Vec3,
    pub range_m: f32,
    pub cone_deg: f32,
}

/// Per-frame control input for `FullBodyFirstPersonRig::step`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FirstPersonRigInput {
    pub world_pos: Vec3,
    pub facing_yaw_rad: f32,
    pub pitch_rad: f32,
    pub lean: f32,
    pub aiming: bool,
    pub firing: bool,
    pub reload_pressed: bool,
    pub mag_check_held: bool,
    pub hold_breath: bool,
    pub light_enabled: bool,
    pub laser_enabled: bool,
    pub lowered: bool,
    pub move_speed_mps: f32,
    pub view_mode: CameraViewMode,
}

impl Default for FirstPersonRigInput {
    fn default() -> Self {
        Self {
            world_pos: Vec3::ZERO,
            facing_yaw_rad: 0.0,
            pitch_rad: 0.0,
            lean: 0.0,
            aiming: false,
            firing: false,
            reload_pressed: false,
            mag_check_held: false,
            hold_breath: false,
            light_enabled: false,
            laser_enabled: false,
            lowered: false,
            move_speed_mps: 0.0,
            view_mode: CameraViewMode::FirstPerson,
        }
    }
}

/// Evaluated full-body first-person / third-person weapon rig output for a single frame.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FirstPersonRigOutput {
    pub camera: FirstPersonCameraSplit,
    pub weapon_world_pos: Vec3,
    pub weapon_world_rot: Quat,
    pub primary_hand_world: Vec3,
    pub offhand_world: Vec3,
    pub muzzle_world: Vec3,
    pub barrel_dir_world: Vec3,
    pub mounted_light: MountedDeviceBeam,
    pub mounted_laser: MountedDeviceBeam,
    pub action_state: WeaponActionState,
    pub ammo_in_mag: u32,
    pub recoil_pitch_rad: f32,
    pub sway_offset: [f32; 2],
}

// ============================================================================
// 3. Socket Evaluation Helper
// ============================================================================

/// Evaluate a weapon-local socket offset into world space.
#[inline]
pub fn evaluate_socket_world(weapon_pos: Vec3, weapon_rot: Quat, local_offset: [f32; 3]) -> Vec3 {
    let pos = sanitize_vec3(weapon_pos, Vec3::ZERO);
    let rot = sanitize_quat(weapon_rot);
    let offset = Vec3::from_array(sanitize_arr3(local_offset, [0.0, 0.0, 0.0]));
    pos + rot * offset
}

// ============================================================================
// 4. FullBodyFirstPersonRig
// ============================================================================

/// Full-body FP/TP weapon & camera rig that drives a shared 52-bone humanoid skeleton.
#[derive(Clone, Debug)]
pub struct FullBodyFirstPersonRig {
    weapon: WeaponRigDef,
    action_state: WeaponActionState,
    ammo_in_mag: u32,
    ads_alpha: f32,
    sway_phase: f32,
    recoil_pitch: f32,
    recoil_pitch_vel: f32,
    recoil_yaw: f32,
    recoil_yaw_vel: f32,
    recoil_back: f32,
    recoil_back_vel: f32,
    fire_cooldown_s: f32,
    shot_counter: u32,
}

impl Default for FullBodyFirstPersonRig {
    fn default() -> Self {
        Self::new(WeaponRigDef::default_carbine())
    }
}

impl FullBodyFirstPersonRig {
    /// Construct a new rig initialized with a full magazine for `weapon`.
    pub fn new(weapon: WeaponRigDef) -> Self {
        let def = weapon.sanitized();
        let cap = def.magazine_capacity;
        Self {
            weapon: def,
            action_state: WeaponActionState::Ready,
            ammo_in_mag: cap,
            ads_alpha: 0.0,
            sway_phase: 0.0,
            recoil_pitch: 0.0,
            recoil_pitch_vel: 0.0,
            recoil_yaw: 0.0,
            recoil_yaw_vel: 0.0,
            recoil_back: 0.0,
            recoil_back_vel: 0.0,
            fire_cooldown_s: 0.0,
            shot_counter: 0,
        }
    }

    pub fn weapon(&self) -> &WeaponRigDef {
        &self.weapon
    }

    pub fn set_weapon(&mut self, weapon: WeaponRigDef) {
        self.weapon = weapon.sanitized();
        self.ammo_in_mag = self.ammo_in_mag.min(self.weapon.magazine_capacity);
    }

    pub fn ammo_in_mag(&self) -> u32 {
        self.ammo_in_mag
    }

    pub fn set_ammo_in_mag(&mut self, ammo: u32) {
        self.ammo_in_mag = ammo.min(self.weapon.magazine_capacity);
    }

    pub fn ads_alpha(&self) -> f32 {
        self.ads_alpha
    }

    pub fn action_state(&self) -> WeaponActionState {
        self.action_state
    }

    /// Step the weapon rig state machine, recoil spring, sway oscillator, camera split,
    /// weapon world transform, hand IK targets, and rail-mounted light/laser beams.
    pub fn step(
        &mut self,
        dt: f32,
        input: &FirstPersonRigInput,
        skeleton: &Skeleton,
        world_matrices: &[Mat4],
        root_xform: Mat4,
    ) -> FirstPersonRigOutput {
        let dt = sanitize_f32(dt, 0.0).clamp(0.0, MAX_DT_S);
        let root_xform = sanitize_mat4(root_xform);
        let world_pos = sanitize_vec3(input.world_pos, Vec3::ZERO);
        let yaw = sanitize_f32(input.facing_yaw_rad, 0.0);
        let pitch = sanitize_f32(input.pitch_rad, 0.0).clamp(-MAX_PITCH_RAD, MAX_PITCH_RAD);
        let lean = sanitize_f32(input.lean, 0.0).clamp(-1.0, 1.0);
        let move_speed = sanitize_f32(input.move_speed_mps, 0.0).clamp(0.0, 12.0);

        let def = self.weapon.sanitized();

        // 1. Step weapon action state machine & fire cadence.
        let shot_fired = self.step_action_state(dt, input, &def);

        // 2. Step ADS blend (suppressed during reload, mag-check, or lowered).
        let can_ads = input.aiming
            && !input.lowered
            && !matches!(
                self.action_state,
                WeaponActionState::TacticalReload { .. }
                    | WeaponActionState::EmptyReload { .. }
                    | WeaponActionState::MagCheck { .. }
                    | WeaponActionState::Lowered
            );
        let ads_target = if can_ads { 1.0 } else { 0.0 };
        let ads_rate = 10.0;
        let ads_blend = 1.0 - (-ads_rate * dt).exp();
        self.ads_alpha = (self.ads_alpha + (ads_target - self.ads_alpha) * ads_blend).clamp(0.0, 1.0);

        // 3. Step recoil spring-damper.
        if shot_fired {
            let mass_scale = (3.2 / def.weapon_mass_kg).clamp(0.25, 2.5);
            let ads_scale = 1.0 - 0.30 * self.ads_alpha;
            let yaw_sign = if self.shot_counter.is_multiple_of(2) {
                1.0
            } else {
                -1.0
            };
            self.recoil_pitch_vel += def.recoil_pitch_kick_rad * mass_scale * ads_scale * 16.0;
            self.recoil_yaw_vel +=
                def.recoil_yaw_kick_rad * yaw_sign * mass_scale * ads_scale * 14.0;
            self.recoil_back_vel += def.recoil_back_kick_m * mass_scale * ads_scale * 18.0;
        }
        self.step_recoil_spring(dt, def.recoil_damping);

        // 4. Step weight-scaled figure-8 sway (attenuated by ADS and hold-breath).
        let sway_freq = (1.35 + move_speed * 0.45) * (3.2 / def.weapon_mass_kg).sqrt().clamp(0.6, 1.5);
        self.sway_phase = (self.sway_phase + dt * sway_freq) % (std::f32::consts::TAU * 1000.0);
        let mass_sway_scale = (def.weapon_mass_kg / 3.2).sqrt().clamp(0.5, 2.0);
        let move_sway_scale = 1.0 + move_speed * 0.25;
        let ads_sway_scale = 1.0 - 0.55 * self.ads_alpha;
        let breath_scale = if input.hold_breath {
            def.hold_breath_sway_scale
        } else {
            1.0
        };
        let amp = def.sway_amp_rad * mass_sway_scale * move_sway_scale * ads_sway_scale * breath_scale;
        let sway_yaw = self.sway_phase.sin() * amp;
        let sway_pitch = (self.sway_phase * 2.0).sin() * amp * 0.55;

        // 5. Resolve anatomical anchor positions from the shared 52-bone skeleton.
        let roles = SkeletonRoleIndices::from_skeleton(skeleton);
        let fallback_root = if root_xform == Mat4::IDENTITY && world_pos != Vec3::ZERO {
            Mat4::from_rotation_translation(Quat::from_rotation_y(yaw), world_pos)
        } else {
            root_xform
        };
        let chest_world = sample_joint_world(
            roles.chest,
            world_matrices,
            fallback_root,
            Vec3::new(0.0, 1.37, 0.0),
        );
        let head_world = sample_joint_world(
            roles.head.or(roles.neck),
            world_matrices,
            fallback_root,
            Vec3::new(0.0, 1.64, 0.0),
        );

        // 6. Compute camera split (FP head-anchored vs TP over-shoulder).
        let yaw_rot = Quat::from_rotation_y(yaw);
        let pitch_rot = Quat::from_rotation_x(-pitch);
        let lean_roll_rot = Quat::from_rotation_z(lean * MAX_LEAN_ROLL_RAD);
        let look_rot = sanitize_quat(yaw_rot * pitch_rot);
        let look_dir = sanitize_vec3(look_rot * Vec3::Z, Vec3::Z).normalize_or_zero();
        let look_dir = if look_dir.length_squared() > 0.5 {
            look_dir
        } else {
            Vec3::Z
        };

        let world_fov_deg =
            def.world_fov_deg + (def.ads_world_fov_deg - def.world_fov_deg) * self.ads_alpha;

        let lean_lateral = yaw_rot * Vec3::new(-lean * MAX_LEAN_OFFSET_M, 0.0, 0.0);
        let fp_eye_world = head_world + lean_lateral + yaw_rot * Vec3::new(0.0, 0.04, 0.13);

        let camera = match input.view_mode {
            CameraViewMode::FirstPerson => {
                let up_world = sanitize_vec3(yaw_rot * lean_roll_rot * Vec3::Y, Vec3::Y)
                    .normalize_or_zero();
                let up_world = if up_world.length_squared() > 0.5 {
                    up_world
                } else {
                    Vec3::Y
                };
                FirstPersonCameraSplit {
                    eye_world: fp_eye_world,
                    target_world: fp_eye_world + look_dir,
                    up_world,
                    world_fov_deg,
                    weapon_fov_deg: def.weapon_fov_deg,
                    hide_head_mesh: true,
                }
            }
            CameraViewMode::ThirdPerson {
                shoulder_sign,
                distance_m,
            } => {
                let sign = sanitize_f32(shoulder_sign, 1.0);
                let sign = if sign.abs() < 1.0e-4 { 1.0 } else { sign.signum() };
                let dist = sanitize_f32(distance_m, 2.6).clamp(0.8, 12.0);
                let pivot = head_world + lean_lateral + yaw_rot * Vec3::new(-sign * 0.36, 0.06, 0.0);
                let eye_world = pivot - look_dir * dist;
                FirstPersonCameraSplit {
                    eye_world,
                    target_world: pivot + look_dir * 8.0,
                    up_world: Vec3::Y,
                    world_fov_deg,
                    weapon_fov_deg: def.weapon_fov_deg,
                    hide_head_mesh: false,
                }
            }
        };

        // 7. Compute weapon world transform from chest/eye anchor + ADS + recoil + sway + action pose.
        let aim_rot = sanitize_quat(
            yaw_rot
                * lean_roll_rot
                * Quat::from_rotation_y(self.recoil_yaw + sway_yaw)
                * Quat::from_rotation_x(-(pitch + self.recoil_pitch + sway_pitch)),
        );

        let (action_pos_offset, action_rot_offset) = self.action_weapon_offset();
        let weapon_world_rot = sanitize_quat(aim_rot * action_rot_offset);

        let hip_offset = Vec3::from_array(def.hip_offset_local);
        let ads_offset = Vec3::from_array(def.ads_offset_local);
        let base_local_offset = hip_offset.lerp(ads_offset, self.ads_alpha);

        // Anchor weapon position from chest + lean in aim frame, then apply recoil kickback and action offset.
        let anchor_origin = chest_world + lean_lateral;
        let recoil_back_vec = Vec3::new(0.0, 0.0, -self.recoil_back);
        let weapon_world_pos = sanitize_vec3(
            anchor_origin + aim_rot * (base_local_offset + recoil_back_vec + action_pos_offset),
            anchor_origin,
        );

        // 8. Evaluate weapon sockets strictly from (weapon_world_pos, weapon_world_rot).
        let primary_hand_world =
            evaluate_socket_world(weapon_world_pos, weapon_world_rot, def.primary_grip_local);
        let offhand_grip_world =
            evaluate_socket_world(weapon_world_pos, weapon_world_rot, def.offhand_grip_local);
        let magazine_world =
            evaluate_socket_world(weapon_world_pos, weapon_world_rot, def.magazine_local);
        let breech_world =
            evaluate_socket_world(weapon_world_pos, weapon_world_rot, def.breech_local);
        let muzzle_world =
            evaluate_socket_world(weapon_world_pos, weapon_world_rot, def.muzzle_local);
        let top_laser_rail_world =
            evaluate_socket_world(weapon_world_pos, weapon_world_rot, def.top_laser_rail_local);
        let right_light_rail_world =
            evaluate_socket_world(weapon_world_pos, weapon_world_rot, def.right_light_rail_local);

        let barrel_vec = muzzle_world - breech_world;
        let barrel_dir_world = if barrel_vec.length_squared() > 1.0e-8 {
            barrel_vec.normalize()
        } else {
            let fallback = (weapon_world_rot * Vec3::Z).normalize_or_zero();
            if fallback.length_squared() > 0.5 {
                fallback
            } else {
                Vec3::Z
            }
        };

        // 9. Compute offhand target (moves smoothly to magazine / chest pouch / breech during reloads & mag-check).
        let chest_pouch_world =
            anchor_origin + yaw_rot * Vec3::new(0.08, -0.18, 0.16);
        let offhand_world = self.compute_offhand_world(
            offhand_grip_world,
            magazine_world,
            breech_world,
            chest_pouch_world,
            weapon_world_rot,
        );

        // 10. Rail-mounted devices strictly originate from their rail sockets along barrel_dir_world.
        let mounted_light = MountedDeviceBeam {
            enabled: input.light_enabled,
            origin_world: right_light_rail_world,
            direction_world: barrel_dir_world,
            range_m: def.mounted_light_range_m,
            cone_deg: def.mounted_light_cone_deg,
        };
        let mounted_laser = MountedDeviceBeam {
            enabled: input.laser_enabled,
            origin_world: top_laser_rail_world,
            direction_world: barrel_dir_world,
            range_m: def.mounted_laser_range_m,
            cone_deg: 0.0,
        };

        FirstPersonRigOutput {
            camera,
            weapon_world_pos,
            weapon_world_rot,
            primary_hand_world,
            offhand_world,
            muzzle_world,
            barrel_dir_world,
            mounted_light,
            mounted_laser,
            action_state: self.action_state,
            ammo_in_mag: self.ammo_in_mag,
            recoil_pitch_rad: self.recoil_pitch,
            sway_offset: [sway_yaw, sway_pitch],
        }
    }

    /// Apply two-hand arm IK onto `out.primary_hand_world` & `out.offhand_world` and
    /// scale the `Head` bone to `0.001` ONLY when `out.camera.hide_head_mesh` is true
    /// (leaving legs, torso, shoulders, and arms 100% visible in First-Person).
    pub fn apply_to_skeleton(
        &self,
        skeleton: &Skeleton,
        root_xform: Mat4,
        out: &FirstPersonRigOutput,
        poses: &mut [JointPose],
    ) {
        let n = skeleton.joints.len();
        if n == 0 || poses.len() < n {
            return;
        }

        let roles = SkeletonRoleIndices::from_skeleton(skeleton);

        // Hide head and neck meshes in FP; restore rest scale in TP.
        for joint_idx in [roles.head, roles.neck].into_iter().flatten() {
            if out.camera.hide_head_mesh {
                poses[joint_idx].scale = Vec3::splat(HEAD_HIDE_SCALE);
            } else {
                poses[joint_idx].scale =
                    sanitize_vec3(skeleton.joints[joint_idx].rest_scale, Vec3::ONE);
            }
        }

        // Convert world-space hand targets into skeleton model space for two-bone arm IK.
        let root_clean = sanitize_mat4(root_xform);
        let inv_root = if root_clean.determinant().abs() > 1.0e-6 {
            sanitize_mat4(root_clean.inverse())
        } else {
            Mat4::IDENTITY
        };

        let primary_model = sanitize_vec3(
            inv_root.transform_point3(sanitize_vec3(out.primary_hand_world, Vec3::ZERO)),
            Vec3::ZERO,
        );
        let offhand_model = sanitize_vec3(
            inv_root.transform_point3(sanitize_vec3(out.offhand_world, Vec3::ZERO)),
            Vec3::ZERO,
        );

        if let (
            Some(r_shoulder),
            Some(r_elbow),
            Some(r_hand),
            Some(l_shoulder),
            Some(l_elbow),
            Some(l_hand),
        ) = (
            roles.right_upper_arm,
            roles.right_forearm,
            roles.right_hand,
            roles.left_upper_arm,
            roles.left_forearm,
            roles.left_hand,
        ) {
            let mut model_mats = skeleton.compute_world_matrices(poses);
            let r_sp = model_mats[r_shoulder].transform_point3(Vec3::ZERO);
            let r_ep = model_mats[r_elbow].transform_point3(Vec3::ZERO);
            let r_hp = model_mats[r_hand].transform_point3(Vec3::ZERO);
            let l_sp = model_mats[l_shoulder].transform_point3(Vec3::ZERO);
            let l_ep = model_mats[l_elbow].transform_point3(Vec3::ZERO);
            let l_hp = model_mats[l_hand].transform_point3(Vec3::ZERO);

            let mirrored = model_mats[r_shoulder].w_axis.x < -0.01;
            let r_pole_x = if mirrored { -0.45 } else { 0.45 };
            let l_pole_x = -r_pole_x;
            let right_pole = r_sp + Vec3::new(r_pole_x, -0.35, -0.35);
            let left_pole = l_sp + Vec3::new(l_pole_x, -0.35, -0.35);

            let clamp_reach = |shoulder: Vec3, elbow: Vec3, hand: Vec3, target: Vec3| -> Vec3 {
                let l1 = (elbow - shoulder).length().max(1.0e-4);
                let l2 = (hand - elbow).length().max(1.0e-4);
                let max_reach = 0.94 * (l1 + l2);
                let delta = target - shoulder;
                let dist = delta.length();
                if dist.is_finite() && dist > max_reach && dist > 1.0e-5 {
                    shoulder + (delta / dist) * max_reach
                } else {
                    target
                }
            };
            let primary_clamped = clamp_reach(r_sp, r_ep, r_hp, primary_model);
            let offhand_clamped = clamp_reach(l_sp, l_ep, l_hp, offhand_model);

            let ik_target = HandWeaponIkTarget {
                right_shoulder: r_shoulder,
                right_elbow: r_elbow,
                right_hand: r_hand,
                left_shoulder: l_shoulder,
                left_elbow: l_elbow,
                left_hand: l_hand,
                weapon_grip_world: primary_clamped,
                offhand_foregrip_world: offhand_clamped,
                right_pole,
                left_pole,
                weight: 1.0,
            };
            let _ = solve_hand_weapon_ik(skeleton, poses, &mut model_mats, &ik_target);
        }

        // Sanitize all modified poses to guarantee finiteness.
        for p in poses.iter_mut().take(n) {
            p.translation = sanitize_vec3(p.translation, Vec3::ZERO);
            p.rotation = sanitize_quat(p.rotation);
            p.scale = sanitize_vec3(p.scale, Vec3::ONE);
        }
    }

    fn step_action_state(
        &mut self,
        dt: f32,
        input: &FirstPersonRigInput,
        def: &WeaponRigDef,
    ) -> bool {
        self.fire_cooldown_s = (self.fire_cooldown_s - dt).max(0.0);

        // Progress active reload first.
        match self.action_state {
            WeaponActionState::TacticalReload { progress } => {
                let next = (progress + dt / def.tactical_reload_s).min(1.0);
                if next >= 1.0 {
                    self.ammo_in_mag = def.magazine_capacity;
                    self.action_state = WeaponActionState::Ready;
                } else {
                    self.action_state = WeaponActionState::TacticalReload { progress: next };
                }
                return false;
            }
            WeaponActionState::EmptyReload { progress } => {
                let next = (progress + dt / def.empty_reload_s).min(1.0);
                if next >= 1.0 {
                    self.ammo_in_mag = def.magazine_capacity;
                    self.action_state = WeaponActionState::Ready;
                } else {
                    self.action_state = WeaponActionState::EmptyReload { progress: next };
                }
                return false;
            }
            WeaponActionState::MagCheck { progress } => {
                if input.mag_check_held && !input.lowered {
                    let next = (progress + dt / def.mag_check_s).min(1.0);
                    self.action_state = WeaponActionState::MagCheck { progress: next };
                    return false;
                }
                self.action_state = WeaponActionState::Ready;
            }
            _ => {}
        }

        // Trigger reload if requested and magazine is not full.
        if input.reload_pressed && self.ammo_in_mag < def.magazine_capacity {
            if self.ammo_in_mag == 0 {
                self.action_state = WeaponActionState::EmptyReload { progress: 0.0 };
            } else {
                self.action_state = WeaponActionState::TacticalReload { progress: 0.0 };
            }
            return false;
        }

        // Trigger mag check if held and not lowered.
        if input.mag_check_held && !input.lowered {
            self.action_state = WeaponActionState::MagCheck { progress: 0.0 };
            return false;
        }

        // Lowered / low-ready state.
        if input.lowered {
            self.action_state = WeaponActionState::Lowered;
            return false;
        }

        // Firing state.
        if input.firing && self.ammo_in_mag > 0 {
            self.action_state = WeaponActionState::Firing;
            if self.fire_cooldown_s <= 0.0 {
                self.ammo_in_mag = self.ammo_in_mag.saturating_sub(1);
                self.fire_cooldown_s = MIN_FIRE_INTERVAL_S;
                self.shot_counter = self.shot_counter.wrapping_add(1);
                return true;
            }
            return false;
        }

        self.action_state = WeaponActionState::Ready;
        false
    }

    fn step_recoil_spring(&mut self, dt: f32, damping: f32) {
        if dt <= 0.0 {
            return;
        }
        let stiffness = damping * damping * 0.35;

        let acc_p = -stiffness * self.recoil_pitch - damping * self.recoil_pitch_vel;
        self.recoil_pitch_vel = sanitize_f32(self.recoil_pitch_vel + acc_p * dt, 0.0).clamp(-20.0, 20.0);
        self.recoil_pitch =
            sanitize_f32(self.recoil_pitch + self.recoil_pitch_vel * dt, 0.0).clamp(-0.35, 0.45);

        let acc_y = -stiffness * self.recoil_yaw - damping * self.recoil_yaw_vel;
        self.recoil_yaw_vel = sanitize_f32(self.recoil_yaw_vel + acc_y * dt, 0.0).clamp(-20.0, 20.0);
        self.recoil_yaw =
            sanitize_f32(self.recoil_yaw + self.recoil_yaw_vel * dt, 0.0).clamp(-0.25, 0.25);

        let acc_b = -stiffness * self.recoil_back - damping * self.recoil_back_vel;
        self.recoil_back_vel = sanitize_f32(self.recoil_back_vel + acc_b * dt, 0.0).clamp(-10.0, 10.0);
        self.recoil_back =
            sanitize_f32(self.recoil_back + self.recoil_back_vel * dt, 0.0).clamp(0.0, 0.12);
    }

    fn action_weapon_offset(&self) -> (Vec3, Quat) {
        match self.action_state {
            WeaponActionState::Ready | WeaponActionState::Firing => (Vec3::ZERO, Quat::IDENTITY),
            WeaponActionState::Lowered => (
                Vec3::new(0.04, -0.14, -0.04),
                Quat::from_euler(EulerRot::YXZ, 0.32, 0.48, -0.18),
            ),
            WeaponActionState::TacticalReload { progress } => {
                let envelope = (progress * std::f32::consts::PI).sin().clamp(0.0, 1.0);
                (
                    Vec3::new(0.04 * envelope, -0.05 * envelope, -0.03 * envelope),
                    Quat::from_euler(
                        EulerRot::YXZ,
                        0.16 * envelope,
                        -0.18 * envelope,
                        0.32 * envelope,
                    ),
                )
            }
            WeaponActionState::EmptyReload { progress } => {
                let envelope = (progress * std::f32::consts::PI).sin().clamp(0.0, 1.0);
                (
                    Vec3::new(0.05 * envelope, -0.06 * envelope, -0.04 * envelope),
                    Quat::from_euler(
                        EulerRot::YXZ,
                        0.20 * envelope,
                        -0.22 * envelope,
                        0.38 * envelope,
                    ),
                )
            }
            WeaponActionState::MagCheck { progress } => {
                let envelope = smoothstep01(progress * 2.5);
                (
                    Vec3::new(0.03 * envelope, -0.02 * envelope, -0.04 * envelope),
                    Quat::from_euler(
                        EulerRot::YXZ,
                        0.12 * envelope,
                        -0.14 * envelope,
                        0.45 * envelope,
                    ),
                )
            }
        }
    }

    fn compute_offhand_world(
        &self,
        offhand_grip: Vec3,
        magazine: Vec3,
        breech: Vec3,
        chest_pouch: Vec3,
        weapon_rot: Quat,
    ) -> Vec3 {
        match self.action_state {
            WeaponActionState::Ready | WeaponActionState::Firing | WeaponActionState::Lowered => {
                offhand_grip
            }
            WeaponActionState::TacticalReload { progress } => {
                let p = progress.clamp(0.0, 1.0);
                if p < 0.25 {
                    offhand_grip.lerp(magazine, smoothstep01(p / 0.25))
                } else if p < 0.55 {
                    magazine.lerp(chest_pouch, smoothstep01((p - 0.25) / 0.30))
                } else if p < 0.80 {
                    chest_pouch.lerp(magazine, smoothstep01((p - 0.55) / 0.25))
                } else {
                    magazine.lerp(offhand_grip, smoothstep01((p - 0.80) / 0.20))
                }
            }
            WeaponActionState::EmptyReload { progress } => {
                let p = progress.clamp(0.0, 1.0);
                if p < 0.20 {
                    offhand_grip.lerp(magazine, smoothstep01(p / 0.20))
                } else if p < 0.48 {
                    magazine.lerp(chest_pouch, smoothstep01((p - 0.20) / 0.28))
                } else if p < 0.72 {
                    chest_pouch.lerp(magazine, smoothstep01((p - 0.48) / 0.24))
                } else if p < 0.88 {
                    magazine.lerp(breech, smoothstep01((p - 0.72) / 0.16))
                } else {
                    breech.lerp(offhand_grip, smoothstep01((p - 0.88) / 0.12))
                }
            }
            WeaponActionState::MagCheck { progress } => {
                let p = progress.clamp(0.0, 1.0);
                let inspected_mag = magazine + weapon_rot * Vec3::new(0.0, -0.07, -0.02);
                if p < 0.35 {
                    offhand_grip.lerp(magazine, smoothstep01(p / 0.35))
                } else if p < 0.75 {
                    magazine.lerp(inspected_mag, smoothstep01((p - 0.35) / 0.40))
                } else {
                    inspected_mag.lerp(magazine, smoothstep01((p - 0.75) / 0.25))
                }
            }
        }
    }
}

// ============================================================================
// Internal Skeleton Role Lookup
// ============================================================================

#[derive(Default)]
struct SkeletonRoleIndices {
    chest: Option<usize>,
    neck: Option<usize>,
    head: Option<usize>,
    right_upper_arm: Option<usize>,
    right_forearm: Option<usize>,
    right_hand: Option<usize>,
    left_upper_arm: Option<usize>,
    left_forearm: Option<usize>,
    left_hand: Option<usize>,
}

impl SkeletonRoleIndices {
    fn from_skeleton(skeleton: &Skeleton) -> Self {
        let mut out = Self::default();
        for (idx, joint) in skeleton.joints.iter().enumerate() {
            let norm = normalize_mixamo_bone_name(&joint.name);
            let Some((role, is_finger)) = canonical_mixamo_role(&norm) else {
                continue;
            };
            if is_finger {
                continue;
            }
            match role {
                "chest" => out.chest = Some(idx),
                "neck" => out.neck = Some(idx),
                "head" => out.head = Some(idx),
                "right_upper_arm" => out.right_upper_arm = Some(idx),
                "right_forearm" => out.right_forearm = Some(idx),
                "right_hand" => out.right_hand = Some(idx),
                "left_upper_arm" => out.left_upper_arm = Some(idx),
                "left_forearm" => out.left_forearm = Some(idx),
                "left_hand" => out.left_hand = Some(idx),
                _ => {}
            }
        }
        out
    }
}

fn sample_joint_world(
    joint_idx: Option<usize>,
    world_matrices: &[Mat4],
    root_xform: Mat4,
    fallback_local: Vec3,
) -> Vec3 {
    if let Some(idx) = joint_idx {
        if let Some(&mat) = world_matrices.get(idx) {
            let p = (root_xform * sanitize_mat4(mat)).transform_point3(Vec3::ZERO);
            if p.is_finite() {
                return p;
            }
        }
    }
    sanitize_vec3(root_xform.transform_point3(fallback_local), fallback_local)
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::Joint;

    /// Build a full 52-bone Mixamo skeleton (`mixamorig:*`, 22 body + 30 fingers).
    fn build_mixamo_52_skeleton() -> Skeleton {
        let specs: Vec<(&str, Option<usize>, [f32; 3])> = vec![
            ("mixamorig:Hips", None, [0.0, 0.98, 0.0]),               // 0
            ("mixamorig:Spine", Some(0), [0.0, 0.12, 0.0]),           // 1
            ("mixamorig:Spine1", Some(1), [0.0, 0.13, 0.0]),          // 2
            ("mixamorig:Spine2", Some(2), [0.0, 0.14, 0.0]),          // 3
            ("mixamorig:Neck", Some(3), [0.0, 0.15, 0.0]),            // 4
            ("mixamorig:Head", Some(4), [0.0, 0.12, 0.0]),            // 5
            ("mixamorig:LeftShoulder", Some(3), [0.08, 0.11, 0.0]),   // 6
            ("mixamorig:LeftArm", Some(6), [0.12, -0.02, 0.0]),       // 7
            ("mixamorig:LeftForeArm", Some(7), [0.02, -0.28, 0.02]),  // 8
            ("mixamorig:LeftHand", Some(8), [0.0, -0.26, 0.03]),      // 9
            ("mixamorig:RightShoulder", Some(3), [-0.08, 0.11, 0.0]), // 10
            ("mixamorig:RightArm", Some(10), [-0.12, -0.02, 0.0]),    // 11
            ("mixamorig:RightForeArm", Some(11), [-0.02, -0.28, 0.02]), // 12
            ("mixamorig:RightHand", Some(12), [0.0, -0.26, 0.03]),    // 13
            ("mixamorig:LeftUpLeg", Some(0), [0.11, -0.04, 0.0]),     // 14
            ("mixamorig:LeftLeg", Some(14), [0.0, -0.45, 0.0]),       // 15
            ("mixamorig:LeftFoot", Some(15), [0.0, -0.45, 0.0]),      // 16
            ("mixamorig:LeftToeBase", Some(16), [0.0, -0.04, 0.14]),  // 17
            ("mixamorig:RightUpLeg", Some(0), [-0.11, -0.04, 0.0]),   // 18
            ("mixamorig:RightLeg", Some(18), [0.0, -0.45, 0.0]),      // 19
            ("mixamorig:RightFoot", Some(19), [0.0, -0.45, 0.0]),     // 20
            ("mixamorig:RightToeBase", Some(20), [0.0, -0.04, 0.14]), // 21
        ];

        let fingers = ["Thumb", "Index", "Middle", "Ring", "Pinky"];
        let mut names_owned: Vec<String> = specs.iter().map(|s| s.0.to_string()).collect();
        let mut parents: Vec<Option<usize>> = specs.iter().map(|s| s.1).collect();
        let mut trans: Vec<[f32; 3]> = specs.iter().map(|s| s.2).collect();

        for (side_name, hand_idx, x_sign) in [("Left", 9usize, 1.0_f32), ("Right", 13usize, -1.0_f32)] {
            for (fi, fname) in fingers.iter().enumerate() {
                let mut parent = hand_idx;
                for ph in 1..=3 {
                    let jname = format!("mixamorig:{side_name}Hand{fname}{ph}");
                    let idx = names_owned.len();
                    names_owned.push(jname);
                    parents.push(Some(parent));
                    let offset = if ph == 1 {
                        [x_sign * (0.015 + fi as f32 * 0.008), -0.04, 0.02]
                    } else {
                        [0.0, -0.025, 0.005]
                    };
                    trans.push(offset);
                    parent = idx;
                }
            }
        }

        let joints: Vec<Joint> = names_owned
            .into_iter()
            .zip(parents)
            .zip(trans)
            .map(|((name, parent), t)| Joint {
                name,
                parent,
                rest_translation: Vec3::from_array(t),
                rest_rotation: Quat::IDENTITY,
                rest_scale: Vec3::ONE,
            })
            .collect();
        let n = joints.len();
        assert_eq!(n, 52);
        let temp = Skeleton {
            joints,
            inverse_bind_matrices: vec![Mat4::IDENTITY; n],
        };
        let rest_w = temp.compute_world_matrices(&temp.rest_poses());
        let ibms = rest_w.into_iter().map(|m| m.inverse()).collect();
        Skeleton {
            joints: temp.joints,
            inverse_bind_matrices: ibms,
        }
    }

    #[test]
    fn mounted_light_and_laser_originate_from_rails_and_run_parallel_to_barrel_in_fp_and_tp() {
        let skel = build_mixamo_52_skeleton();
        let def = WeaponRigDef::default_carbine();
        let mut rig = FullBodyFirstPersonRig::new(def.clone());

        let view_modes = [
            CameraViewMode::FirstPerson,
            CameraViewMode::ThirdPerson {
                shoulder_sign: 1.0,
                distance_m: 2.6,
            },
        ];

        // (label, aiming, lean, crouch_hips_drop, firing, yaw, pitch)
        let scenarios = [
            ("idle", false, 0.0_f32, 0.0_f32, false, 0.35_f32, 0.05_f32),
            ("ads", true, 0.0, 0.0, false, -0.60, 0.12),
            ("lean_q", false, -1.0, 0.0, false, 0.80, -0.10),
            ("lean_e", true, 1.0, 0.0, false, -1.20, 0.22),
            ("crouch", true, -0.5, -0.36, false, 0.25, -0.18),
            ("firing_recoil", true, 0.25, 0.0, true, 1.10, 0.08),
        ];

        for view_mode in view_modes {
            for (label, aiming, lean, hips_drop, firing, yaw, pitch) in scenarios {
                let mut poses = skel.rest_poses();
                poses[0].translation.y += hips_drop;
                let model_mats = skel.compute_world_matrices(&poses);

                let world_pos = Vec3::new(3.0, 0.0, -2.0);
                let root_xform =
                    Mat4::from_rotation_translation(Quat::from_rotation_y(yaw), world_pos);
                let chest_world = (root_xform * model_mats[3]).transform_point3(Vec3::ZERO);

                let input = FirstPersonRigInput {
                    world_pos,
                    facing_yaw_rad: yaw,
                    pitch_rad: pitch,
                    lean,
                    aiming,
                    firing,
                    light_enabled: true,
                    laser_enabled: true,
                    view_mode,
                    ..Default::default()
                };

                // Step several frames so ADS/recoil engage cleanly.
                let mut out = rig.step(1.0 / 60.0, &input, &skel, &model_mats, root_xform);
                for _ in 0..8 {
                    out = rig.step(1.0 / 60.0, &input, &skel, &model_mats, root_xform);
                }

                assert!(out.mounted_light.enabled);
                assert!(out.mounted_laser.enabled);

                // 1. Both beams strictly parallel to barrel_dir_world.
                let light_dot = out.mounted_light.direction_world.dot(out.barrel_dir_world);
                let laser_dot = out.mounted_laser.direction_world.dot(out.barrel_dir_world);
                assert!(
                    light_dot > 0.9999,
                    "{label} ({view_mode:?}): light not parallel to barrel (dot={light_dot})"
                );
                assert!(
                    laser_dot > 0.9999,
                    "{label} ({view_mode:?}): laser not parallel to barrel (dot={laser_dot})"
                );

                // 2. Both beams originate strictly from their exact rail sockets.
                let expected_light_origin = evaluate_socket_world(
                    out.weapon_world_pos,
                    out.weapon_world_rot,
                    def.right_light_rail_local,
                );
                let expected_laser_origin = evaluate_socket_world(
                    out.weapon_world_pos,
                    out.weapon_world_rot,
                    def.top_laser_rail_local,
                );
                assert!(
                    (out.mounted_light.origin_world - expected_light_origin).length() < 1.0e-5,
                    "{label} ({view_mode:?}): light origin drifted from right rail socket"
                );
                assert!(
                    (out.mounted_laser.origin_world - expected_laser_origin).length() < 1.0e-5,
                    "{label} ({view_mode:?}): laser origin drifted from top rail socket"
                );

                // 3. Neither originates from chest, receiver, optic, or hands.
                let optic_world = evaluate_socket_world(
                    out.weapon_world_pos,
                    out.weapon_world_rot,
                    def.optic_rail_local,
                );
                for (dev_name, origin) in [
                    ("light", out.mounted_light.origin_world),
                    ("laser", out.mounted_laser.origin_world),
                ] {
                    let d_chest = (origin - chest_world).length();
                    let d_primary = (origin - out.primary_hand_world).length();
                    let d_offhand = (origin - out.offhand_world).length();
                    let d_receiver = (origin - out.weapon_world_pos).length();
                    let d_optic = (origin - optic_world).length();
                    assert!(
                        d_chest > 0.20,
                        "{label} ({view_mode:?}): {dev_name} too close to chest ({d_chest:.3}m)"
                    );
                    assert!(
                        d_primary > 0.05 && d_offhand > 0.05,
                        "{label} ({view_mode:?}): {dev_name} too close to hands (primary={d_primary:.3}m, offhand={d_offhand:.3}m)"
                    );
                    assert!(
                        d_receiver > 0.20 && d_optic > 0.20,
                        "{label} ({view_mode:?}): {dev_name} must not originate at receiver/optic (recv={d_receiver:.3}m, optic={d_optic:.3}m)"
                    );
                }
            }
        }
    }

    #[test]
    fn reload_empty_reload_and_mag_check_drive_offhand_and_ammo_counts() {
        let skel = build_mixamo_52_skeleton();
        let poses = skel.rest_poses();
        let model_mats = skel.compute_world_matrices(&poses);
        let root_xform = Mat4::IDENTITY;
        let def = WeaponRigDef::default_carbine();
        let mut rig = FullBodyFirstPersonRig::new(def.clone());

        assert_eq!(rig.ammo_in_mag(), 30);

        // 1. Fire down several rounds.
        let fire_in = FirstPersonRigInput {
            firing: true,
            ..Default::default()
        };
        let mut out = rig.step(0.05, &fire_in, &skel, &model_mats, root_xform);
        for _ in 0..10 {
            out = rig.step(0.05, &fire_in, &skel, &model_mats, root_xform);
        }
        assert!(
            out.ammo_in_mag < 30 && out.ammo_in_mag > 0,
            "expected partial mag after burst, got {}",
            out.ammo_in_mag
        );
        assert!(out.recoil_pitch_rad > 0.0, "firing should induce recoil pitch");

        // 2. Tactical reload (partial mag -> full 30 over tactical_reload_s).
        let reload_press = FirstPersonRigInput {
            reload_pressed: true,
            ..Default::default()
        };
        out = rig.step(0.05, &reload_press, &skel, &model_mats, root_xform);
        assert!(matches!(
            out.action_state,
            WeaponActionState::TacticalReload { .. }
        ));

        let idle_in = FirstPersonRigInput::default();
        let mut max_offhand_dev = 0.0_f32;
        for _ in 0..42 {
            out = rig.step(0.05, &idle_in, &skel, &model_mats, root_xform);
            let grip_world = evaluate_socket_world(
                out.weapon_world_pos,
                out.weapon_world_rot,
                def.offhand_grip_local,
            );
            max_offhand_dev = max_offhand_dev.max((out.offhand_world - grip_world).length());
        }
        assert!(
            max_offhand_dev > 0.12,
            "offhand should travel to magazine/chest pouch during tactical reload (max_dev={max_offhand_dev:.3}m)"
        );
        assert_eq!(out.action_state, WeaponActionState::Ready);
        assert_eq!(out.ammo_in_mag, def.magazine_capacity);

        // 3. Fire down to 0 ammo and trigger EmptyReload.
        rig.set_ammo_in_mag(1);
        out = rig.step(0.10, &fire_in, &skel, &model_mats, root_xform);
        assert_eq!(out.ammo_in_mag, 0);

        out = rig.step(0.05, &reload_press, &skel, &model_mats, root_xform);
        assert!(matches!(
            out.action_state,
            WeaponActionState::EmptyReload { .. }
        ));

        // After tactical_reload_s (1.9s), empty reload (2.4s) must still be in progress.
        for _ in 0..38 {
            out = rig.step(0.05, &idle_in, &skel, &model_mats, root_xform);
        }
        assert!(
            matches!(out.action_state, WeaponActionState::EmptyReload { .. }),
            "empty reload should still be running at 1.95s, got {:?}",
            out.action_state
        );
        assert_eq!(out.ammo_in_mag, 0);

        // Finish empty reload.
        for _ in 0..14 {
            out = rig.step(0.05, &idle_in, &skel, &model_mats, root_xform);
        }
        assert_eq!(out.action_state, WeaponActionState::Ready);
        assert_eq!(out.ammo_in_mag, def.magazine_capacity);

        // 4. MagCheck drives offhand to magazine without changing ammo count.
        rig.set_ammo_in_mag(17);
        let mag_check_in = FirstPersonRigInput {
            mag_check_held: true,
            ..Default::default()
        };
        for _ in 0..12 {
            out = rig.step(0.05, &mag_check_in, &skel, &model_mats, root_xform);
        }
        assert!(matches!(
            out.action_state,
            WeaponActionState::MagCheck { .. }
        ));
        let mag_world = evaluate_socket_world(
            out.weapon_world_pos,
            out.weapon_world_rot,
            def.magazine_local,
        );
        let grip_world = evaluate_socket_world(
            out.weapon_world_pos,
            out.weapon_world_rot,
            def.offhand_grip_local,
        );
        assert!(
            (out.offhand_world - mag_world).length() < (out.offhand_world - grip_world).length(),
            "offhand should move to magazine during MagCheck"
        );
        assert_eq!(out.ammo_in_mag, 17);

        // Releasing mag_check_held returns to Ready.
        out = rig.step(0.05, &idle_in, &skel, &model_mats, root_xform);
        assert_eq!(out.action_state, WeaponActionState::Ready);
    }

    #[test]
    fn full_body_fp_camera_anchors_to_head_keeps_legs_below_eye_and_splits_weapon_fov() {
        let skel = build_mixamo_52_skeleton();
        let mut poses = skel.rest_poses();
        let model_mats = skel.compute_world_matrices(&poses);
        let root_xform = Mat4::from_translation(Vec3::new(1.5, 0.0, 2.5));

        let head_idx = 5usize; // mixamorig:Head
        let head_world = (root_xform * model_mats[head_idx]).transform_point3(Vec3::ZERO);

        let def = WeaponRigDef::default_carbine();
        let mut rig = FullBodyFirstPersonRig::new(def);

        // 1. First-Person mode.
        let fp_input = FirstPersonRigInput {
            world_pos: Vec3::new(1.5, 0.0, 2.5),
            view_mode: CameraViewMode::FirstPerson,
            ..Default::default()
        };
        let fp_out = rig.step(1.0 / 60.0, &fp_input, &skel, &model_mats, root_xform);

        assert!(
            (fp_out.camera.eye_world - head_world).length() < 0.15,
            "FP eye {:?} should anchor to head bone {:?}",
            fp_out.camera.eye_world,
            head_world
        );
        assert!(
            (fp_out.camera.weapon_fov_deg - fp_out.camera.world_fov_deg).abs() > 1.0,
            "weapon FOV ({}) should be split from world FOV ({})",
            fp_out.camera.weapon_fov_deg,
            fp_out.camera.world_fov_deg
        );
        assert!(fp_out.camera.hide_head_mesh);

        rig.apply_to_skeleton(&skel, root_xform, &fp_out, &mut poses);
        assert!(
            poses[head_idx].scale.max_element() <= 0.002,
            "Head bone should scale to 0.001 in FP, got {:?}",
            poses[head_idx].scale
        );

        // Verify legs, torso, shoulders, and arms remain visible and legs stay below eye.
        let post_mats = skel.compute_world_matrices(&poses);
        for leg_idx in [14usize, 15, 16, 18, 19, 20] {
            let leg_world = (root_xform * post_mats[leg_idx]).transform_point3(Vec3::ZERO);
            assert!(
                leg_world.y < fp_out.camera.eye_world.y - 0.5,
                "leg joint {} ({}) should be well below FP eye ({})",
                skel.joints[leg_idx].name,
                leg_world.y,
                fp_out.camera.eye_world.y
            );
            assert!(
                (poses[leg_idx].scale - Vec3::ONE).length() < 1.0e-5,
                "leg joint {} must stay full scale in FP",
                skel.joints[leg_idx].name
            );
        }
        for body_idx in [0usize, 1, 2, 3, 6, 7, 8, 9, 10, 11, 12, 13] {
            assert!(
                (poses[body_idx].scale - Vec3::ONE).length() < 1.0e-5,
                "torso/arm joint {} must stay full scale in FP",
                skel.joints[body_idx].name
            );
        }

        // 2. Third-Person mode on the exact same 52-bone skeleton restores Head visibility.
        let tp_input = FirstPersonRigInput {
            world_pos: Vec3::new(1.5, 0.0, 2.5),
            view_mode: CameraViewMode::ThirdPerson {
                shoulder_sign: 1.0,
                distance_m: 2.8,
            },
            ..Default::default()
        };
        let tp_out = rig.step(1.0 / 60.0, &tp_input, &skel, &post_mats, root_xform);
        assert!(!tp_out.camera.hide_head_mesh);
        assert!(
            (tp_out.camera.eye_world - head_world).length() > 1.5,
            "TP eye should orbit behind character"
        );

        rig.apply_to_skeleton(&skel, root_xform, &tp_out, &mut poses);
        assert!(
            (poses[head_idx].scale - Vec3::ONE).length() < 1.0e-5,
            "Head bone must be visible (scale 1.0) in TP, got {:?}",
            poses[head_idx].scale
        );
    }

    #[test]
    fn weapon_rig_def_json_roundtrip_hold_breath_and_nan_sanitization() {
        let def = WeaponRigDef::default_carbine();
        assert!((def.mounted_light_cone_deg - 34.0).abs() < 1e-5);
        assert!((def.mounted_light_range_m - 42.0).abs() < 1e-5);
        let json = def.to_json().expect("serialize WeaponRigDef");
        let back = WeaponRigDef::from_json(&json).expect("deserialize WeaponRigDef");
        assert_eq!(def, back);

        // Hold breath reduces sway magnitude.
        let skel = build_mixamo_52_skeleton();
        let poses = skel.rest_poses();
        let mats = skel.compute_world_matrices(&poses);
        let mut rig_normal = FullBodyFirstPersonRig::new(def.clone());
        let mut rig_breath = FullBodyFirstPersonRig::new(def);

        let normal_in = FirstPersonRigInput {
            aiming: true,
            hold_breath: false,
            ..Default::default()
        };
        let breath_in = FirstPersonRigInput {
            aiming: true,
            hold_breath: true,
            ..Default::default()
        };
        let mut out_n = rig_normal.step(0.05, &normal_in, &skel, &mats, Mat4::IDENTITY);
        let mut out_b = rig_breath.step(0.05, &breath_in, &skel, &mats, Mat4::IDENTITY);
        for _ in 0..10 {
            out_n = rig_normal.step(0.05, &normal_in, &skel, &mats, Mat4::IDENTITY);
            out_b = rig_breath.step(0.05, &breath_in, &skel, &mats, Mat4::IDENTITY);
        }
        let mag_n = (out_n.sway_offset[0].powi(2) + out_n.sway_offset[1].powi(2)).sqrt();
        let mag_b = (out_b.sway_offset[0].powi(2) + out_b.sway_offset[1].powi(2)).sqrt();
        assert!(
            mag_b < mag_n * 0.5,
            "hold breath should strongly reduce sway (normal={mag_n:.5}, breath={mag_b:.5})"
        );

        // NaN/Infinity inputs never poison outputs.
        let bad_in = FirstPersonRigInput {
            world_pos: Vec3::new(f32::NAN, f32::INFINITY, f32::NEG_INFINITY),
            facing_yaw_rad: f32::NAN,
            pitch_rad: f32::INFINITY,
            lean: f32::NEG_INFINITY,
            move_speed_mps: f32::NAN,
            view_mode: CameraViewMode::ThirdPerson {
                shoulder_sign: f32::NAN,
                distance_m: f32::INFINITY,
            },
            ..Default::default()
        };
        let safe_out = rig_normal.step(f32::NAN, &bad_in, &skel, &mats, Mat4::from_scale(Vec3::NAN));
        assert!(safe_out.camera.eye_world.is_finite());
        assert!(safe_out.camera.target_world.is_finite());
        assert!(safe_out.weapon_world_pos.is_finite());
        assert!(safe_out.weapon_world_rot.is_finite());
        assert!(safe_out.barrel_dir_world.is_finite());
        assert!(safe_out.mounted_light.origin_world.is_finite());
        assert!(safe_out.mounted_laser.origin_world.is_finite());
    }
}
