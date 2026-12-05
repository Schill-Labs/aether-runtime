//! Automatic Object Affordance, Mass/Feel Physics & Procedural 5-Finger Surface-Contact Grasping.
//!
//! Infers semantic and geometric object affordances (firearms, one- and two-handed tools,
//! heavy carry boxes, small props, surface braces, and ledge edges), simulates mass/inertia/recoil
//! feel via critically-damped spring-dampers, solves per-finger analytical SDF surface-contact
//! wrapping with zero interpenetration, and applies solved finger curls directly onto skeletal rigs.

use crate::animation::{JointPose, Skeleton};
use glam::{EulerRot, Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Private serde adapters for glam::Vec3 / Option<Vec3> / glam::Quat
// ---------------------------------------------------------------------------

mod serde_vec3 {
    use glam::Vec3;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(v: &Vec3, s: S) -> Result<S::Ok, S::Error> {
        v.to_array().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec3, D::Error> {
        let arr = <[f32; 3]>::deserialize(d)?;
        Ok(Vec3::from_array(arr))
    }
}

mod serde_opt_vec3 {
    use glam::Vec3;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(v: &Option<Vec3>, s: S) -> Result<S::Ok, S::Error> {
        (*v).map(|x| x.to_array()).serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec3>, D::Error> {
        let opt = Option::<[f32; 3]>::deserialize(d)?;
        Ok(opt.map(Vec3::from_array))
    }
}

mod serde_quat {
    use glam::Quat;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(q: &Quat, s: S) -> Result<S::Ok, S::Error> {
        q.to_array().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Quat, D::Error> {
        let arr = <[f32; 4]>::deserialize(d)?;
        Ok(Quat::from_array(arr))
    }
}

// ---------------------------------------------------------------------------
// Floating-point sanitization helpers
// ---------------------------------------------------------------------------

#[inline]
fn sanitize_f32(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

#[inline]
fn sanitize_vec3(v: Vec3, fallback: Vec3) -> Vec3 {
    Vec3::new(
        sanitize_f32(v.x, fallback.x),
        sanitize_f32(v.y, fallback.y),
        sanitize_f32(v.z, fallback.z),
    )
}

#[inline]
fn sanitize_dir(v: Vec3, fallback: Vec3) -> Vec3 {
    let s = sanitize_vec3(v, fallback);
    s.try_normalize().unwrap_or(fallback)
}

#[inline]
fn sanitize_quat(q: Quat) -> Quat {
    if q.is_finite() && q.length_squared() > 1e-10 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

// ---------------------------------------------------------------------------
// Public Enums
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AffordanceCategory {
    #[default]
    None,
    Pistol,
    Rifle,
    HeavyWeapon,
    OneHandTool,
    TwoHandTool,
    SmallProp,
    TwoHandCarryBox,
    SurfaceBrace,
    LedgeEdge,
}

impl AffordanceCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Pistol => "pistol",
            Self::Rifle => "rifle",
            Self::HeavyWeapon => "heavy_weapon",
            Self::OneHandTool => "one_hand_tool",
            Self::TwoHandTool => "two_hand_tool",
            Self::SmallProp => "small_prop",
            Self::TwoHandCarryBox => "two_hand_carry_box",
            Self::SurfaceBrace => "surface_brace",
            Self::LedgeEdge => "ledge_edge",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GraspStyle {
    #[default]
    RelaxedIdle,
    PistolTrigger,
    RifleForendCClamp,
    CylindricalPower,
    SphericalPalm,
    PrecisionPinch,
    FlatSurfaceBrace,
    LedgeHook,
}

impl GraspStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RelaxedIdle => "relaxed_idle",
            Self::PistolTrigger => "pistol_trigger",
            Self::RifleForendCClamp => "rifle_forend_c_clamp",
            Self::CylindricalPower => "cylindrical_power",
            Self::SphericalPalm => "spherical_palm",
            Self::PrecisionPinch => "precision_pinch",
            Self::FlatSurfaceBrace => "flat_surface_brace",
            Self::LedgeHook => "ledge_hook",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HandSide {
    Left,
    #[default]
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum GraspSurface {
    #[default]
    None,
    Cylinder {
        #[serde(with = "serde_vec3")]
        center: Vec3,
        #[serde(with = "serde_vec3")]
        axis: Vec3,
        radius: f32,
        half_len: f32,
    },
    BoxSurface {
        #[serde(with = "serde_vec3")]
        center: Vec3,
        #[serde(with = "serde_vec3")]
        half_extents: Vec3,
        #[serde(with = "serde_quat")]
        rotation: Quat,
    },
    Sphere {
        #[serde(with = "serde_vec3")]
        center: Vec3,
        radius: f32,
    },
    Plane {
        #[serde(with = "serde_vec3")]
        point: Vec3,
        #[serde(with = "serde_vec3")]
        normal: Vec3,
    },
}

impl GraspSurface {
    /// Exact analytical signed distance from `point` to the surface.
    /// Negative values indicate penetration inside the volume.
    /// Returns `f32::INFINITY` for `GraspSurface::None` or non-finite inputs.
    pub fn signed_distance(&self, point: Vec3) -> f32 {
        if !point.is_finite() {
            return f32::INFINITY;
        }
        match *self {
            Self::None => f32::INFINITY,
            Self::Cylinder {
                center,
                axis,
                radius,
                half_len,
            } => {
                let c = sanitize_vec3(center, Vec3::ZERO);
                let a = sanitize_dir(axis, Vec3::Y);
                let r = sanitize_f32(radius, 0.02).max(0.0);
                let hl = sanitize_f32(half_len, 0.1).max(0.0);

                let rel = point - c;
                let axial = rel.dot(a);
                let radial = (rel - a * axial).length();

                let dx = radial - r;
                let dy = axial.abs() - hl;
                dx.max(dy).min(0.0) + dx.max(0.0).hypot(dy.max(0.0))
            }
            Self::BoxSurface {
                center,
                half_extents,
                rotation,
            } => {
                let c = sanitize_vec3(center, Vec3::ZERO);
                let he = sanitize_vec3(half_extents, Vec3::splat(0.05)).abs();
                let rot = sanitize_quat(rotation);

                let local = rot.inverse() * (point - c);
                let q = local.abs() - he;
                let outside = q.max(Vec3::ZERO).length();
                let inside = q.x.max(q.y.max(q.z)).min(0.0);
                outside + inside
            }
            Self::Sphere { center, radius } => {
                let c = sanitize_vec3(center, Vec3::ZERO);
                let r = sanitize_f32(radius, 0.04).max(0.0);
                (point - c).length() - r
            }
            Self::Plane {
                point: plane_pt,
                normal,
            } => {
                let pp = sanitize_vec3(plane_pt, Vec3::ZERO);
                let n = sanitize_dir(normal, Vec3::Y);
                (point - pp).dot(n)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Public Structs
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjectFeelProfile {
    pub mass_kg: f32,
    pub inertia_lag: f32,
    pub carry_fatigue_rate: f32,
    pub recoil_kick_rad: f32,
    pub recoil_damping: f32,
    pub torso_counterbalance_pitch: f32,
    pub swing_arc_overshoot: f32,
    pub handling_snappiness: f32,
}

impl Default for ObjectFeelProfile {
    fn default() -> Self {
        Self {
            mass_kg: 0.5,
            inertia_lag: 0.08,
            carry_fatigue_rate: 0.02,
            recoil_kick_rad: 0.0,
            recoil_damping: 14.0,
            torso_counterbalance_pitch: 0.01,
            swing_arc_overshoot: 0.04,
            handling_snappiness: 14.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GripAnchor {
    #[serde(with = "serde_vec3")]
    pub primary_hand_local: Vec3,
    #[serde(with = "serde_vec3")]
    pub primary_palm_normal: Vec3,
    #[serde(with = "serde_vec3")]
    pub primary_grip_axis: Vec3,
    pub primary_radius_m: f32,
    pub primary_style: GraspStyle,
    #[serde(with = "serde_opt_vec3")]
    pub secondary_hand_local: Option<Vec3>,
    #[serde(with = "serde_vec3")]
    pub secondary_palm_normal: Vec3,
    #[serde(with = "serde_vec3")]
    pub secondary_grip_axis: Vec3,
    pub secondary_radius_m: f32,
    pub secondary_style: GraspStyle,
    #[serde(with = "serde_opt_vec3")]
    pub stock_contact_local: Option<Vec3>,
    #[serde(with = "serde_opt_vec3")]
    pub trigger_point_local: Option<Vec3>,
    #[serde(with = "serde_vec3")]
    pub muzzle_or_tip_local: Vec3,
}

impl Default for GripAnchor {
    fn default() -> Self {
        Self {
            primary_hand_local: Vec3::ZERO,
            primary_palm_normal: Vec3::NEG_X,
            primary_grip_axis: Vec3::Y,
            primary_radius_m: 0.02,
            primary_style: GraspStyle::RelaxedIdle,
            secondary_hand_local: None,
            secondary_palm_normal: Vec3::Y,
            secondary_grip_axis: Vec3::Z,
            secondary_radius_m: 0.022,
            secondary_style: GraspStyle::RelaxedIdle,
            stock_contact_local: None,
            trigger_point_local: None,
            muzzle_or_tip_local: Vec3::new(0.0, 0.0, 0.1),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjectAffordance {
    pub name: String,
    pub category: AffordanceCategory,
    pub two_handed: bool,
    pub feel: ObjectFeelProfile,
    pub grip: GripAnchor,
    #[serde(with = "serde_vec3")]
    pub half_extents: Vec3,
}

impl Default for ObjectAffordance {
    fn default() -> Self {
        Self {
            name: String::new(),
            category: AffordanceCategory::None,
            two_handed: false,
            feel: ObjectFeelProfile::default(),
            grip: GripAnchor::default(),
            half_extents: Vec3::splat(0.05),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SolvedFingerPose {
    pub finger_name: String,
    pub mcp_curl_rad: f32,
    pub pip_curl_rad: f32,
    pub dip_curl_rad: f32,
    pub splay_rad: f32,
    pub joint_world_positions: [[f32; 3]; 4],
    pub in_contact: bool,
    pub contact_error_m: f32,
}

impl Default for SolvedFingerPose {
    fn default() -> Self {
        Self {
            finger_name: String::new(),
            mcp_curl_rad: 0.0,
            pip_curl_rad: 0.0,
            dip_curl_rad: 0.0,
            splay_rad: 0.0,
            joint_world_positions: [[0.0; 3]; 4],
            in_contact: false,
            contact_error_m: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SolvedHandPose {
    pub side: HandSide,
    pub style: GraspStyle,
    pub palm_world_pos: [f32; 3],
    pub palm_world_rot: [f32; 4],
    pub fingers: [SolvedFingerPose; 5],
    pub fingers_in_contact: u8,
    pub trigger_curl: f32,
}

impl Default for SolvedHandPose {
    fn default() -> Self {
        let names = ["thumb", "index", "middle", "ring", "pinky"];
        Self {
            side: HandSide::Right,
            style: GraspStyle::RelaxedIdle,
            palm_world_pos: [0.0; 3],
            palm_world_rot: [0.0, 0.0, 0.0, 1.0],
            fingers: std::array::from_fn(|i| SolvedFingerPose {
                finger_name: names[i].to_string(),
                ..SolvedFingerPose::default()
            }),
            fingers_in_contact: 0,
            trigger_curl: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HeldItemWorldPose {
    pub world_pos: Vec3,
    pub world_rot: Quat,
    pub primary_hand_target: Vec3,
    pub primary_hand_rot: Quat,
    pub secondary_hand_target: Option<Vec3>,
    pub secondary_hand_rot: Quat,
    pub primary_surface: GraspSurface,
    pub secondary_surface: GraspSurface,
    pub muzzle_world: Vec3,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HeldObjectFeelState {
    pub pos_offset: Vec3,
    pub pos_vel: Vec3,
    pub rot_offset_rad: Vec3,
    pub rot_vel_rad: Vec3,
    pub recoil_rad: f32,
    pub recoil_vel: f32,
}

impl HeldObjectFeelState {
    /// Step the critically-damped mass/inertia/recoil spring-damper tracker.
    /// Returns `(pos_offset, rot_offset_quat, recoil_rad)` with all non-finite inputs sanitized.
    pub fn step(
        &mut self,
        feel: &ObjectFeelProfile,
        linear_accel_local: Vec3,
        yaw_rate_rad: f32,
        pitch_rate_rad: f32,
        fire_impulse: f32,
        dt: f32,
    ) -> (Vec3, Quat, f32) {
        // Sanitize internal state first so prior NaN/Inf can never poison future frames.
        self.pos_offset = sanitize_vec3(self.pos_offset, Vec3::ZERO);
        self.pos_vel = sanitize_vec3(self.pos_vel, Vec3::ZERO);
        self.rot_offset_rad = sanitize_vec3(self.rot_offset_rad, Vec3::ZERO);
        self.rot_vel_rad = sanitize_vec3(self.rot_vel_rad, Vec3::ZERO);
        self.recoil_rad = sanitize_f32(self.recoil_rad, 0.0);
        self.recoil_vel = sanitize_f32(self.recoil_vel, 0.0);

        let dt = sanitize_f32(dt, 0.0).clamp(0.0, 0.1);
        let lin_accel = sanitize_vec3(linear_accel_local, Vec3::ZERO);
        let yaw_rate = sanitize_f32(yaw_rate_rad, 0.0).clamp(-20.0, 20.0);
        let pitch_rate = sanitize_f32(pitch_rate_rad, 0.0).clamp(-20.0, 20.0);
        let impulse = sanitize_f32(fire_impulse, 0.0).clamp(0.0, 10.0);

        let lag = sanitize_f32(feel.inertia_lag, 0.1).clamp(0.01, 2.0);
        let snappiness = sanitize_f32(feel.handling_snappiness, 12.0).clamp(2.5, 35.0);
        let overshoot = sanitize_f32(feel.swing_arc_overshoot, 0.05).clamp(0.0, 1.0);
        let recoil_kick = sanitize_f32(feel.recoil_kick_rad, 0.0).clamp(0.0, 0.9);
        let recoil_damp = sanitize_f32(feel.recoil_damping, 14.0).clamp(3.0, 40.0);

        if dt > 0.0 {
            // Critically-damped spring-damper helper (exact analytical exponential step for stability).
            let omega = snappiness;
            let target_pos = (-lin_accel * (lag * 0.018)).clamp(Vec3::splat(-0.18), Vec3::splat(0.18));
            let (new_pos, new_pos_vel) =
                step_critically_damped_vec3(self.pos_offset, self.pos_vel, target_pos, omega, dt);
            self.pos_offset = new_pos.clamp(Vec3::splat(-0.20), Vec3::splat(0.20));
            self.pos_vel = new_pos_vel;

            let sway_scale = lag * (0.28 + overshoot * 0.65);
            let target_rot = Vec3::new(
                (-pitch_rate * sway_scale * 0.45).clamp(-0.45, 0.45),
                (-yaw_rate * sway_scale * 0.55).clamp(-0.55, 0.55),
                (yaw_rate * sway_scale * 0.35).clamp(-0.45, 0.45),
            );
            let rot_omega = (omega * 0.9).max(2.5);
            let (new_rot, new_rot_vel) = step_critically_damped_vec3(
                self.rot_offset_rad,
                self.rot_vel_rad,
                target_rot,
                rot_omega,
                dt,
            );
            self.rot_offset_rad = new_rot.clamp(Vec3::splat(-0.6), Vec3::splat(0.6));
            self.rot_vel_rad = new_rot_vel;

            // Recoil kick impulse + critically-damped recovery toward 0.
            if impulse > 0.0 && recoil_kick > 0.0 {
                // For a critically damped oscillator x'' + 2*w*x' + w^2*x = 0,
                // peak displacement from initial velocity v0 is v0 / (e * w).
                // So v0 = recoil_kick * e * w gives peak ~= recoil_kick.
                self.recoil_vel += impulse * recoil_kick * std::f32::consts::E * recoil_damp;
            }
            let (new_rec, new_rec_vel) =
                step_critically_damped_f32(self.recoil_rad, self.recoil_vel, 0.0, recoil_damp, dt);
            self.recoil_rad = new_rec.clamp(0.0, 0.85);
            self.recoil_vel = new_rec_vel;
        }

        let rot_quat = Quat::from_euler(
            EulerRot::YXZ,
            self.rot_offset_rad.y,
            self.rot_offset_rad.x,
            self.rot_offset_rad.z,
        )
        .normalize();

        (self.pos_offset, rot_quat, self.recoil_rad)
    }
}

#[inline]
fn step_critically_damped_f32(x: f32, v: f32, target: f32, omega: f32, dt: f32) -> (f32, f32) {
    let e = (-omega * dt).exp();
    let dx = x - target;
    let c1 = dx;
    let c2 = v + omega * dx;
    let next_x = target + (c1 + c2 * dt) * e;
    let next_v = (c2 - omega * (c1 + c2 * dt)) * e;
    (sanitize_f32(next_x, target), sanitize_f32(next_v, 0.0))
}

#[inline]
fn step_critically_damped_vec3(
    x: Vec3,
    v: Vec3,
    target: Vec3,
    omega: f32,
    dt: f32,
) -> (Vec3, Vec3) {
    let (nx, nvx) = step_critically_damped_f32(x.x, v.x, target.x, omega, dt);
    let (ny, nvy) = step_critically_damped_f32(x.y, v.y, target.y, omega, dt);
    let (nz, nvz) = step_critically_damped_f32(x.z, v.z, target.z, omega, dt);
    (Vec3::new(nx, ny, nz), Vec3::new(nvx, nvy, nvz))
}

// ---------------------------------------------------------------------------
// Automatic Object Affordance Inference
// ---------------------------------------------------------------------------

fn contains_any_keyword(haystack: &str, tokens: &[&str], keywords: &[&str]) -> bool {
    for &kw in keywords {
        if haystack.contains(kw) || tokens.contains(&kw) {
            return true;
        }
    }
    false
}

fn classify_affordance(name: &str, tags: &[&str], size: Vec3) -> AffordanceCategory {
    let mut combined = name.to_ascii_lowercase();
    for tag in tags {
        combined.push(' ');
        combined.push_str(&tag.to_ascii_lowercase());
    }
    let tokens: Vec<&str> = combined
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();

    // 1. Semantic keyword classification (specific before generic)
    if contains_any_keyword(
        &combined,
        &tokens,
        &[
            "minigun",
            "launcher",
            "rpg",
            "heavy",
            "bazooka",
            "gatling",
            "cannon",
            "flamethrower",
            "lmg",
        ],
    ) {
        // Distinguish "heavy_crate" / "heavy_box" from HeavyWeapon
        if !contains_any_keyword(
            &combined,
            &tokens,
            &["crate", "box", "barrel", "boulder", "chest", "supply"],
        ) {
            return AffordanceCategory::HeavyWeapon;
        }
    }

    if contains_any_keyword(
        &combined,
        &tokens,
        &["pistol", "glock", "revolver", "handgun", "sidearm", "deagle"],
    ) {
        return AffordanceCategory::Pistol;
    }

    if contains_any_keyword(
        &combined,
        &tokens,
        &[
            "rifle", "carbine", "shotgun", "smg", "gun", "ar15", "ak", "sniper", "dmr",
        ],
    ) {
        return AffordanceCategory::Rifle;
    }

    if contains_any_keyword(
        &combined,
        &tokens,
        &[
            "crate", "box", "barrel", "boulder", "chest", "supply", "container",
        ],
    ) {
        return AffordanceCategory::TwoHandCarryBox;
    }

    if contains_any_keyword(
        &combined,
        &tokens,
        &[
            "sledge",
            "pickaxe",
            "shovel",
            "greatsword",
            "staff",
            "spear",
            "halberd",
            "claymore",
            "battleaxe",
            "two_hand",
            "twohand",
        ],
    ) || (tokens.contains(&"axe") && !combined.contains("hatchet"))
        || (combined.contains("axe") && !combined.contains("hatchet"))
    {
        return AffordanceCategory::TwoHandTool;
    }

    if contains_any_keyword(
        &combined,
        &tokens,
        &[
            "hammer",
            "wrench",
            "knife",
            "flashlight",
            "hatchet",
            "sword",
            "drill",
            "dagger",
            "machete",
            "crowbar",
            "torch",
        ],
    ) {
        return AffordanceCategory::OneHandTool;
    }

    if contains_any_keyword(
        &combined,
        &tokens,
        &[
            "cup", "bottle", "grenade", "orb", "phone", "key", "medkit", "mug", "ball", "can",
            "potion", "radio",
        ],
    ) {
        return AffordanceCategory::SmallProp;
    }

    if contains_any_keyword(&combined, &tokens, &["ledge", "railing", "rung", "ladder"]) {
        return AffordanceCategory::LedgeEdge;
    }

    if contains_any_keyword(
        &combined,
        &tokens,
        &["wall", "pillar", "brace", "surface", "panel"],
    ) {
        return AffordanceCategory::SurfaceBrace;
    }

    // 2. Geometric aspect-ratio & volume fallback when keywords are absent
    let mut dims = [size.x, size.y, size.z];
    dims.sort_by(|a, b| a.total_cmp(b));
    let (d_min, d_mid, d_max) = (dims[0], dims[1], dims[2]);
    let volume = size.x * size.y * size.z;
    let aspect_long = d_max / d_mid.max(0.01);

    if d_max >= 0.75 && aspect_long >= 3.0 {
        AffordanceCategory::TwoHandTool
    } else if d_max >= 0.52 && aspect_long >= 2.2 && d_min <= 0.16 {
        AffordanceCategory::Rifle
    } else if d_max >= 0.30 && d_mid >= 0.24 && volume >= 0.025 {
        AffordanceCategory::TwoHandCarryBox
    } else if d_max <= 0.22 && aspect_long < 2.2 {
        AffordanceCategory::SmallProp
    } else if d_max >= 0.20 && aspect_long >= 1.8 {
        AffordanceCategory::OneHandTool
    } else {
        AffordanceCategory::SmallProp
    }
}

fn estimate_mass_kg(category: AffordanceCategory, volume: f32) -> f32 {
    let v = sanitize_f32(volume, 0.005).max(1e-5);
    match category {
        AffordanceCategory::None | AffordanceCategory::SurfaceBrace | AffordanceCategory::LedgeEdge => {
            0.0
        }
        AffordanceCategory::Pistol => (0.85 + v * 60.0).clamp(0.65, 1.6),
        AffordanceCategory::Rifle => (3.0 + v * 45.0).clamp(2.4, 5.8),
        AffordanceCategory::HeavyWeapon => (10.5 + v * 90.0).clamp(8.5, 24.0),
        AffordanceCategory::OneHandTool => (0.9 + v * 120.0).clamp(0.4, 3.2),
        AffordanceCategory::TwoHandTool => (2.6 + v * 90.0).clamp(2.0, 8.5),
        AffordanceCategory::SmallProp => (0.25 + v * 80.0).clamp(0.1, 1.2),
        AffordanceCategory::TwoHandCarryBox => (v * 160.0).clamp(7.0, 38.0),
    }
}

fn build_feel_profile(category: AffordanceCategory, mass_kg: f32) -> ObjectFeelProfile {
    let m = sanitize_f32(mass_kg, 0.5).clamp(0.0, 80.0);
    let mass_norm = (m / 15.0).clamp(0.0, 2.0);

    match category {
        AffordanceCategory::Pistol => ObjectFeelProfile {
            mass_kg: m,
            inertia_lag: (0.05 + mass_norm * 0.10).clamp(0.04, 0.20),
            carry_fatigue_rate: 0.015 + m * 0.006,
            recoil_kick_rad: 0.14,
            recoil_damping: 16.0,
            torso_counterbalance_pitch: (0.008 + m * 0.004).clamp(0.005, 0.04),
            swing_arc_overshoot: 0.04,
            handling_snappiness: (18.0 - m * 1.5).clamp(10.0, 20.0),
        },
        AffordanceCategory::Rifle => ObjectFeelProfile {
            mass_kg: m,
            inertia_lag: (0.14 + mass_norm * 0.16).clamp(0.10, 0.40),
            carry_fatigue_rate: 0.03 + m * 0.008,
            recoil_kick_rad: 0.095,
            recoil_damping: 14.5,
            torso_counterbalance_pitch: (0.025 + m * 0.006).clamp(0.02, 0.10),
            swing_arc_overshoot: 0.10,
            handling_snappiness: (14.0 - m * 0.7).clamp(7.0, 16.0),
        },
        AffordanceCategory::HeavyWeapon => ObjectFeelProfile {
            mass_kg: m,
            inertia_lag: (0.34 + mass_norm * 0.24).clamp(0.28, 0.85),
            carry_fatigue_rate: 0.10 + m * 0.012,
            recoil_kick_rad: 0.18,
            recoil_damping: 9.5,
            torso_counterbalance_pitch: (0.10 + m * 0.008).clamp(0.09, 0.30),
            swing_arc_overshoot: 0.28,
            handling_snappiness: (8.5 - mass_norm * 2.2).clamp(4.0, 9.5),
        },
        AffordanceCategory::OneHandTool => ObjectFeelProfile {
            mass_kg: m,
            inertia_lag: (0.08 + mass_norm * 0.14).clamp(0.06, 0.28),
            carry_fatigue_rate: 0.02 + m * 0.008,
            recoil_kick_rad: 0.0,
            recoil_damping: 14.0,
            torso_counterbalance_pitch: (0.012 + m * 0.005).clamp(0.01, 0.06),
            swing_arc_overshoot: (0.09 + m * 0.04).clamp(0.06, 0.28),
            handling_snappiness: (15.5 - m * 1.2).clamp(8.5, 18.0),
        },
        AffordanceCategory::TwoHandTool => ObjectFeelProfile {
            mass_kg: m,
            inertia_lag: (0.20 + mass_norm * 0.20).clamp(0.16, 0.55),
            carry_fatigue_rate: 0.045 + m * 0.01,
            recoil_kick_rad: 0.0,
            recoil_damping: 11.0,
            torso_counterbalance_pitch: (0.04 + m * 0.008).clamp(0.03, 0.16),
            swing_arc_overshoot: (0.20 + m * 0.035).clamp(0.16, 0.45),
            handling_snappiness: (11.5 - m * 0.7).clamp(5.5, 13.0),
        },
        AffordanceCategory::SmallProp => ObjectFeelProfile {
            mass_kg: m,
            inertia_lag: (0.04 + mass_norm * 0.06).clamp(0.03, 0.14),
            carry_fatigue_rate: 0.005 + m * 0.004,
            recoil_kick_rad: 0.0,
            recoil_damping: 16.0,
            torso_counterbalance_pitch: (0.004 + m * 0.003).clamp(0.002, 0.025),
            swing_arc_overshoot: 0.03,
            handling_snappiness: (20.0 - m * 2.0).clamp(12.0, 22.0),
        },
        AffordanceCategory::TwoHandCarryBox => ObjectFeelProfile {
            mass_kg: m,
            inertia_lag: (0.32 + mass_norm * 0.26).clamp(0.28, 0.90),
            carry_fatigue_rate: 0.09 + m * 0.014,
            recoil_kick_rad: 0.0,
            recoil_damping: 10.0,
            torso_counterbalance_pitch: (0.11 + m * 0.009).clamp(0.10, 0.36),
            swing_arc_overshoot: 0.24,
            handling_snappiness: (8.0 - mass_norm * 2.2).clamp(3.8, 9.0),
        },
        AffordanceCategory::SurfaceBrace
        | AffordanceCategory::LedgeEdge
        | AffordanceCategory::None => ObjectFeelProfile {
            mass_kg: 0.0,
            inertia_lag: 0.04,
            carry_fatigue_rate: 0.0,
            recoil_kick_rad: 0.0,
            recoil_damping: 16.0,
            torso_counterbalance_pitch: 0.0,
            swing_arc_overshoot: 0.0,
            handling_snappiness: 18.0,
        },
    }
}

fn build_grip_anchor(
    category: AffordanceCategory,
    half_extents: Vec3,
    name_lower: &str,
) -> (bool, GripAnchor) {
    let he = half_extents.max(Vec3::splat(0.01));
    match category {
        AffordanceCategory::Pistol => (
            false,
            GripAnchor {
                primary_hand_local: Vec3::new(0.0, -he.y * 0.55, -he.z * 0.40),
                primary_palm_normal: Vec3::NEG_X,
                primary_grip_axis: Vec3::new(0.0, 0.96, -0.28).normalize(),
                primary_radius_m: he.x.clamp(0.015, 0.026),
                primary_style: GraspStyle::PistolTrigger,
                secondary_hand_local: None,
                secondary_palm_normal: Vec3::X,
                secondary_grip_axis: Vec3::Y,
                secondary_radius_m: 0.022,
                secondary_style: GraspStyle::RelaxedIdle,
                stock_contact_local: None,
                trigger_point_local: Some(Vec3::new(0.0, -he.y * 0.15, -he.z * 0.10)),
                muzzle_or_tip_local: Vec3::new(0.0, he.y * 0.35, he.z),
            },
        ),
        AffordanceCategory::Rifle => (
            true,
            GripAnchor {
                primary_hand_local: Vec3::new(0.0, -he.y * 0.45, -he.z * 0.25),
                primary_palm_normal: Vec3::NEG_X,
                primary_grip_axis: Vec3::new(0.0, 0.94, -0.34).normalize(),
                primary_radius_m: 0.019,
                primary_style: GraspStyle::PistolTrigger,
                secondary_hand_local: Some(Vec3::new(0.0, -he.y * 0.15, he.z * 0.38)),
                secondary_palm_normal: Vec3::Y,
                secondary_grip_axis: Vec3::Z,
                secondary_radius_m: he.x.clamp(0.022, 0.036),
                secondary_style: GraspStyle::RifleForendCClamp,
                stock_contact_local: Some(Vec3::new(0.0, 0.0, -he.z * 0.92)),
                trigger_point_local: Some(Vec3::new(0.0, -he.y * 0.20, -he.z * 0.12)),
                muzzle_or_tip_local: Vec3::new(0.0, he.y * 0.15, he.z),
            },
        ),
        AffordanceCategory::HeavyWeapon => (
            true,
            GripAnchor {
                primary_hand_local: Vec3::new(0.0, -he.y * 0.35, -he.z * 0.45),
                primary_palm_normal: Vec3::NEG_X,
                primary_grip_axis: Vec3::Y,
                primary_radius_m: 0.024,
                primary_style: GraspStyle::CylindricalPower,
                secondary_hand_local: Some(Vec3::new(0.0, he.y * 0.65, he.z * 0.12)),
                secondary_palm_normal: Vec3::NEG_Y,
                secondary_grip_axis: Vec3::X,
                secondary_radius_m: 0.024,
                secondary_style: GraspStyle::CylindricalPower,
                stock_contact_local: None,
                trigger_point_local: Some(Vec3::new(0.0, -he.y * 0.25, -he.z * 0.35)),
                muzzle_or_tip_local: Vec3::new(0.0, 0.0, he.z),
            },
        ),
        AffordanceCategory::OneHandTool => {
            let radius = he.x.min(he.z).clamp(0.014, 0.028);
            (
                false,
                GripAnchor {
                    primary_hand_local: Vec3::new(0.0, -he.y * 0.45, 0.0),
                    primary_palm_normal: Vec3::NEG_X,
                    primary_grip_axis: Vec3::Y,
                    primary_radius_m: radius,
                    primary_style: GraspStyle::CylindricalPower,
                    secondary_hand_local: None,
                    secondary_palm_normal: Vec3::X,
                    secondary_grip_axis: Vec3::Y,
                    secondary_radius_m: radius,
                    secondary_style: GraspStyle::RelaxedIdle,
                    stock_contact_local: None,
                    trigger_point_local: None,
                    muzzle_or_tip_local: Vec3::new(0.0, he.y, 0.0),
                },
            )
        }
        AffordanceCategory::TwoHandTool => {
            let radius = he.x.min(he.z).clamp(0.016, 0.030);
            (
                true,
                GripAnchor {
                    primary_hand_local: Vec3::new(0.0, -he.y * 0.55, 0.0),
                    primary_palm_normal: Vec3::NEG_X,
                    primary_grip_axis: Vec3::Y,
                    primary_radius_m: radius,
                    primary_style: GraspStyle::CylindricalPower,
                    secondary_hand_local: Some(Vec3::new(0.0, -he.y * 0.05, 0.0)),
                    secondary_palm_normal: Vec3::X,
                    secondary_grip_axis: Vec3::Y,
                    secondary_radius_m: radius,
                    secondary_style: GraspStyle::CylindricalPower,
                    stock_contact_local: None,
                    trigger_point_local: None,
                    muzzle_or_tip_local: Vec3::new(0.0, he.y, 0.0),
                },
            )
        }
        AffordanceCategory::TwoHandCarryBox => (
            true,
            GripAnchor {
                primary_hand_local: Vec3::new(he.x, -he.y * 0.25, 0.0),
                primary_palm_normal: Vec3::NEG_X,
                primary_grip_axis: Vec3::Z,
                primary_radius_m: he.y.clamp(0.04, 0.18),
                primary_style: GraspStyle::FlatSurfaceBrace,
                secondary_hand_local: Some(Vec3::new(-he.x, -he.y * 0.25, 0.0)),
                secondary_palm_normal: Vec3::X,
                secondary_grip_axis: Vec3::Z,
                secondary_radius_m: he.y.clamp(0.04, 0.18),
                secondary_style: GraspStyle::FlatSurfaceBrace,
                stock_contact_local: None,
                trigger_point_local: None,
                muzzle_or_tip_local: Vec3::new(0.0, 0.0, he.z),
            },
        ),
        AffordanceCategory::SmallProp => {
            let is_pinch = name_lower.contains("key") || name_lower.contains("coin");
            let style = if is_pinch {
                GraspStyle::PrecisionPinch
            } else {
                GraspStyle::SphericalPalm
            };
            let radius = ((he.x + he.y + he.z) / 3.0).clamp(0.015, 0.065);
            (
                false,
                GripAnchor {
                    primary_hand_local: Vec3::ZERO,
                    primary_palm_normal: Vec3::NEG_X,
                    primary_grip_axis: Vec3::Y,
                    primary_radius_m: radius,
                    primary_style: style,
                    secondary_hand_local: None,
                    secondary_palm_normal: Vec3::X,
                    secondary_grip_axis: Vec3::Y,
                    secondary_radius_m: radius,
                    secondary_style: GraspStyle::RelaxedIdle,
                    stock_contact_local: None,
                    trigger_point_local: None,
                    muzzle_or_tip_local: Vec3::new(0.0, he.y, 0.0),
                },
            )
        }
        AffordanceCategory::SurfaceBrace => (
            false,
            GripAnchor {
                primary_hand_local: Vec3::ZERO,
                primary_palm_normal: Vec3::NEG_Z,
                primary_grip_axis: Vec3::X,
                primary_radius_m: 0.05,
                primary_style: GraspStyle::FlatSurfaceBrace,
                secondary_hand_local: None,
                secondary_palm_normal: Vec3::NEG_Z,
                secondary_grip_axis: Vec3::X,
                secondary_radius_m: 0.05,
                secondary_style: GraspStyle::FlatSurfaceBrace,
                stock_contact_local: None,
                trigger_point_local: None,
                muzzle_or_tip_local: Vec3::Z * 0.05,
            },
        ),
        AffordanceCategory::LedgeEdge => (
            true,
            GripAnchor {
                primary_hand_local: Vec3::new(0.18, 0.0, 0.0),
                primary_palm_normal: Vec3::NEG_Y,
                primary_grip_axis: Vec3::X,
                primary_radius_m: 0.025,
                primary_style: GraspStyle::LedgeHook,
                secondary_hand_local: Some(Vec3::new(-0.18, 0.0, 0.0)),
                secondary_palm_normal: Vec3::NEG_Y,
                secondary_grip_axis: Vec3::X,
                secondary_radius_m: 0.025,
                secondary_style: GraspStyle::LedgeHook,
                stock_contact_local: None,
                trigger_point_local: None,
                muzzle_or_tip_local: Vec3::Z * 0.1,
            },
        ),
        AffordanceCategory::None => (false, GripAnchor::default()),
    }
}

/// Automatically infer object affordance category, mass/feel physics, and local grip anchors
/// from semantic keywords (`name`, `tags`) and axis-aligned bounding geometry.
pub fn infer_object_affordance(
    name: &str,
    tags: &[&str],
    bounds_min: Vec3,
    bounds_max: Vec3,
    explicit_mass_kg: Option<f32>,
) -> ObjectAffordance {
    let bmin = sanitize_vec3(bounds_min, Vec3::splat(-0.05));
    let bmax = sanitize_vec3(bounds_max, Vec3::splat(0.05));
    let lo = bmin.min(bmax);
    let hi = bmin.max(bmax);
    let size = (hi - lo).max(Vec3::splat(0.02));
    let half_extents = size * 0.5;
    let volume = size.x * size.y * size.z;

    let category = classify_affordance(name, tags, size);
    let mass_kg = explicit_mass_kg
        .filter(|m| m.is_finite() && *m >= 0.0)
        .unwrap_or_else(|| estimate_mass_kg(category, volume));

    let feel = build_feel_profile(category, mass_kg);
    let name_lower = name.to_ascii_lowercase();
    let (two_handed, grip) = build_grip_anchor(category, half_extents, &name_lower);

    ObjectAffordance {
        name: name.to_string(),
        category,
        two_handed,
        feel,
        grip,
        half_extents,
    }
}

/// Built-in preset affordances for common held items.
/// Returns `None` for `"none"`, empty strings, or unknown preset names.
pub fn builtin_held_item_affordance(preset_name: &str) -> Option<ObjectAffordance> {
    match preset_name.trim().to_ascii_lowercase().as_str() {
        "" | "none" => None,
        "pistol" => Some(infer_object_affordance(
            "pistol",
            &["pistol"],
            Vec3::new(-0.022, -0.075, -0.085),
            Vec3::new(0.022, 0.075, 0.135),
            Some(0.95),
        )),
        "rifle" | "assault_rifle" | "carbine" | "shotgun" | "smg" | "sniper" => {
            Some(infer_object_affordance(
                "rifle",
                &["rifle"],
                Vec3::new(-0.032, -0.095, -0.36),
                Vec3::new(0.032, 0.095, 0.50),
                Some(3.6),
            ))
        }
        "heavy_weapon" | "heavy" | "minigun" | "launcher" => Some(infer_object_affordance(
            "heavy_weapon",
            &["heavy_weapon"],
            Vec3::new(-0.11, -0.14, -0.42),
            Vec3::new(0.11, 0.14, 0.64),
            Some(13.5),
        )),
        "hammer" => Some(infer_object_affordance(
            "hammer",
            &["hammer"],
            Vec3::new(-0.03, -0.18, -0.065),
            Vec3::new(0.03, 0.18, 0.065),
            Some(1.3),
        )),
        "two_hand_axe" | "axe" => Some(infer_object_affordance(
            "two_hand_axe",
            &["two_hand", "axe"],
            Vec3::new(-0.03, -0.46, -0.095),
            Vec3::new(0.03, 0.46, 0.095),
            Some(3.8),
        )),
        "heavy_crate" | "crate" => Some(infer_object_affordance(
            "heavy_crate",
            &["crate"],
            Vec3::new(-0.24, -0.22, -0.24),
            Vec3::new(0.24, 0.22, 0.24),
            Some(18.0),
        )),
        "grenade" => Some(infer_object_affordance(
            "grenade",
            &["grenade"],
            Vec3::new(-0.035, -0.052, -0.035),
            Vec3::new(0.035, 0.052, 0.035),
            Some(0.42),
        )),
        "orb" => Some(infer_object_affordance(
            "orb",
            &["orb"],
            Vec3::new(-0.045, -0.045, -0.045),
            Vec3::new(0.045, 0.045, 0.045),
            Some(0.5),
        )),
        "flashlight" => Some(infer_object_affordance(
            "flashlight",
            &["flashlight"],
            Vec3::new(-0.024, -0.024, -0.115),
            Vec3::new(0.024, 0.024, 0.115),
            Some(0.45),
        )),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Procedural 5-Finger Analytical Surface-Contact Grasp Solver
// ---------------------------------------------------------------------------

struct FingerAnatomy {
    name: &'static str,
    /// MCP origin in right-hand palm-local frame (`+Z` distal, `-Y` palmar, `+X` ulnar).
    mcp_local_right: Vec3,
    /// Phalanx lengths `[proximal, intermediate, distal]` in meters.
    lengths: [f32; 3],
    /// Finger tissue radius in meters.
    radius: f32,
}

const FINGER_ANATOMY: [FingerAnatomy; 5] = [
    FingerAnatomy {
        name: "thumb",
        mcp_local_right: Vec3::new(-0.034, -0.008, 0.012),
        lengths: [0.032, 0.026, 0.022],
        radius: 0.0095,
    },
    FingerAnatomy {
        name: "index",
        mcp_local_right: Vec3::new(-0.026, 0.0, 0.040),
        lengths: [0.038, 0.024, 0.019],
        radius: 0.0080,
    },
    FingerAnatomy {
        name: "middle",
        mcp_local_right: Vec3::new(-0.007, 0.0, 0.044),
        lengths: [0.042, 0.027, 0.020],
        radius: 0.0082,
    },
    FingerAnatomy {
        name: "ring",
        mcp_local_right: Vec3::new(0.013, 0.0, 0.041),
        lengths: [0.039, 0.025, 0.019],
        radius: 0.0078,
    },
    FingerAnatomy {
        name: "pinky",
        mcp_local_right: Vec3::new(0.031, 0.0, 0.035),
        lengths: [0.031, 0.019, 0.016],
        radius: 0.0070,
    },
];

#[derive(Clone, Copy)]
struct FingerStyleLimits {
    splay_rad: f32,
    min_curls: [f32; 3],
    max_curls: [f32; 3],
    fallback_curls: [f32; 3],
    use_surface_contact: bool,
}

fn style_limits_for_finger(
    style: GraspStyle,
    finger_idx: usize,
    side_sign: f32,
    grip_strength: f32,
    trigger_pull: f32,
) -> FingerStyleLimits {
    let g = grip_strength.clamp(0.0, 1.0);
    let tp = trigger_pull.clamp(0.0, 1.0);

    match style {
        GraspStyle::RelaxedIdle => {
            let splays = [-0.22, -0.08, 0.0, 0.07, 0.14];
            let base = if finger_idx == 0 {
                [0.24, 0.22, 0.15]
            } else {
                [0.26, 0.34, 0.18]
            };
            FingerStyleLimits {
                splay_rad: splays[finger_idx] * side_sign,
                min_curls: [0.0, 0.0, 0.0],
                max_curls: [base[0] * 1.2, base[1] * 1.2, base[2] * 1.2],
                fallback_curls: base,
                use_surface_contact: false,
            }
        }
        GraspStyle::PistolTrigger => {
            if finger_idx == 1 {
                // Index finger trigger discipline: straight along frame when trigger_pull < 0.05,
                // progressively curling onto trigger as trigger_pull -> 1.0.
                let pull_t = if tp < 0.05 { 0.0 } else { (tp - 0.05) / 0.95 };
                let curls = [
                    0.06 + pull_t * 0.52,
                    0.07 + pull_t * 0.98,
                    0.04 + pull_t * 0.62,
                ];
                FingerStyleLimits {
                    splay_rad: -0.05 * side_sign,
                    min_curls: curls,
                    max_curls: curls,
                    fallback_curls: curls,
                    use_surface_contact: false,
                }
            } else {
                let splays = [-0.18, -0.04, 0.0, 0.05, 0.10];
                let scale = 0.55 + 0.45 * g;
                let max_c = if finger_idx == 0 {
                    [0.95 * scale, 0.85 * scale, 0.65 * scale]
                } else {
                    [1.50 * scale, 1.55 * scale, 1.25 * scale]
                };
                FingerStyleLimits {
                    splay_rad: splays[finger_idx] * side_sign,
                    min_curls: [0.05, 0.05, 0.02],
                    max_curls: max_c,
                    fallback_curls: [max_c[0] * 0.78, max_c[1] * 0.82, max_c[2] * 0.72],
                    use_surface_contact: true,
                }
            }
        }
        GraspStyle::RifleForendCClamp => {
            let splays = [-0.30, -0.10, 0.0, 0.08, 0.16];
            let scale = 0.55 + 0.45 * g;
            let max_c = if finger_idx == 0 {
                [0.85 * scale, 0.75 * scale, 0.55 * scale]
            } else {
                [1.35 * scale, 1.40 * scale, 1.10 * scale]
            };
            FingerStyleLimits {
                splay_rad: splays[finger_idx] * side_sign,
                min_curls: [0.02, 0.02, 0.02],
                max_curls: max_c,
                fallback_curls: [max_c[0] * 0.65, max_c[1] * 0.70, max_c[2] * 0.55],
                use_surface_contact: true,
            }
        }
        GraspStyle::CylindricalPower => {
            let splays = [-0.16, -0.05, 0.0, 0.05, 0.10];
            let scale = 0.50 + 0.50 * g;
            let max_c = if finger_idx == 0 {
                [1.05 * scale, 0.95 * scale, 0.75 * scale]
            } else {
                [1.55 * scale, 1.60 * scale, 1.30 * scale]
            };
            FingerStyleLimits {
                splay_rad: splays[finger_idx] * side_sign,
                min_curls: [0.0, 0.0, 0.0],
                max_curls: max_c,
                fallback_curls: [max_c[0] * 0.80, max_c[1] * 0.85, max_c[2] * 0.75],
                use_surface_contact: true,
            }
        }
        GraspStyle::SphericalPalm => {
            let splays = [-0.28, -0.16, 0.0, 0.14, 0.26];
            let scale = 0.50 + 0.50 * g;
            let max_c = [1.25 * scale, 1.25 * scale, 0.95 * scale];
            FingerStyleLimits {
                splay_rad: splays[finger_idx] * side_sign,
                min_curls: [0.0, 0.0, 0.0],
                max_curls: max_c,
                fallback_curls: [max_c[0] * 0.62, max_c[1] * 0.65, max_c[2] * 0.55],
                use_surface_contact: true,
            }
        }
        GraspStyle::PrecisionPinch => {
            let splays = [-0.12, -0.04, 0.02, 0.08, 0.14];
            if finger_idx <= 1 {
                let scale = 0.60 + 0.40 * g;
                let max_c = [1.05 * scale, 1.15 * scale, 0.85 * scale];
                FingerStyleLimits {
                    splay_rad: splays[finger_idx] * side_sign,
                    min_curls: [0.05, 0.05, 0.02],
                    max_curls: max_c,
                    fallback_curls: [0.68 * scale, 0.82 * scale, 0.55 * scale],
                    use_surface_contact: true,
                }
            } else {
                // Middle, ring, pinky lightly tucked away during pinch
                let tucked = [0.65, 0.85, 0.55];
                FingerStyleLimits {
                    splay_rad: splays[finger_idx] * side_sign,
                    min_curls: [0.2, 0.2, 0.1],
                    max_curls: tucked,
                    fallback_curls: tucked,
                    use_surface_contact: false,
                }
            }
        }
        GraspStyle::FlatSurfaceBrace => {
            let splays = [-0.26, -0.12, 0.0, 0.11, 0.22];
            FingerStyleLimits {
                splay_rad: splays[finger_idx] * side_sign,
                min_curls: [-0.25, -0.25, -0.20],
                max_curls: [0.32, 0.25, 0.20],
                fallback_curls: [0.02, 0.02, 0.01],
                use_surface_contact: true,
            }
        }
        GraspStyle::LedgeHook => {
            let splays = [-0.14, -0.04, 0.0, 0.05, 0.10];
            let scale = 0.55 + 0.45 * g;
            let max_c = if finger_idx == 0 {
                [0.65 * scale, 0.60 * scale, 0.45 * scale]
            } else {
                [0.45 * scale, 1.45 * scale, 1.30 * scale]
            };
            FingerStyleLimits {
                splay_rad: splays[finger_idx] * side_sign,
                min_curls: [0.05, 0.20, 0.15],
                max_curls: max_c,
                fallback_curls: [max_c[0] * 0.70, max_c[1] * 0.88, max_c[2] * 0.82],
                use_surface_contact: true,
            }
        }
    }
}

/// Direction of a phalanx in palm-local space given cumulative curl angle `theta` and `splay`.
#[inline]
fn finger_phalanx_dir_local(
    finger_idx: usize,
    side_sign: f32,
    splay: f32,
    cumulative_curl: f32,
) -> Vec3 {
    let (sc, cc) = cumulative_curl.sin_cos();
    if finger_idx == 0 {
        // Opposable thumb plane: curls medially (+X * side_sign) and palmar (-Y).
        let (ss, cs) = splay.sin_cos();
        let fwd = Vec3::new((-0.28 + ss * 0.35) * side_sign, -0.12, 0.94 * cs).normalize();
        let raw_inward = Vec3::new(0.80 * side_sign, -0.60, 0.0).normalize();
        let inward = (raw_inward - fwd * raw_inward.dot(fwd))
            .try_normalize()
            .unwrap_or(Vec3::NEG_Y);
        (fwd * cc + inward * sc).normalize()
    } else {
        let (ss, cs) = splay.sin_cos();
        Vec3::new(ss * cc, -sc, cs * cc).normalize()
    }
}

/// Evaluate signed clearance `min(sdf(mid), sdf(end)) - finger_radius` for a phalanx segment.
#[inline]
fn phalanx_clearance(surface: &GraspSurface, start: Vec3, end: Vec3, finger_radius: f32) -> f32 {
    let mid = start.lerp(end, 0.5);
    let d_mid = surface.signed_distance(mid);
    let d_end = surface.signed_distance(end);
    d_mid.min(d_end) - finger_radius
}

/// March a single phalanx curl angle within `[min_a, max_a]` until the phalanx contacts
/// `surface` without penetrating (`clearance >= 0.0`).
/// Returns `(solved_angle, end_world_pos, hit_contact, abs_clearance)`.
#[allow(clippy::too_many_arguments)]
fn march_phalanx_contact(
    surface: &GraspSurface,
    palm_rot: Quat,
    finger_idx: usize,
    side_sign: f32,
    splay: f32,
    prev_cumulative_curl: f32,
    start_world: Vec3,
    phalanx_len: f32,
    finger_radius: f32,
    min_a: f32,
    max_a: f32,
    fallback_a: f32,
) -> (f32, Vec3, bool, f32) {
    let eval_end = |a: f32| -> Vec3 {
        let dir = finger_phalanx_dir_local(finger_idx, side_sign, splay, prev_cumulative_curl + a);
        start_world + palm_rot * (dir * phalanx_len)
    };

    let c_min = phalanx_clearance(surface, start_world, eval_end(min_a), finger_radius);
    if !c_min.is_finite() {
        let end = eval_end(fallback_a);
        return (fallback_a, end, false, f32::INFINITY);
    }

    // If already penetrating at min_a, march outward down to (min_a - 0.85).max(-1.0)
    // to lift the phalanx cleanly out of penetration to exact surface contact (c >= 0.0).
    if c_min <= 0.0 {
        let ext_min = (min_a - 0.85).max(-1.0);
        const EXT_STEPS: usize = 24;
        let mut prev_a = min_a;
        let mut best_a = min_a;
        let mut best_c = c_min;
        for s in 1..=EXT_STEPS {
            let t = s as f32 / EXT_STEPS as f32;
            let a = min_a + (ext_min - min_a) * t;
            let c = phalanx_clearance(surface, start_world, eval_end(a), finger_radius);
            if c > best_c {
                best_c = c;
                best_a = a;
            }
            if c >= 0.0 {
                // Bracketed between prev_a (penetrating, c <= 0) and a (clear, c >= 0).
                let mut pen = prev_a;
                let mut clr = a;
                for _ in 0..8 {
                    let mid = 0.5 * (pen + clr);
                    let cm = phalanx_clearance(surface, start_world, eval_end(mid), finger_radius);
                    if cm >= 0.0 {
                        clr = mid;
                    } else {
                        pen = mid;
                    }
                }
                let end = eval_end(clr);
                let final_c = phalanx_clearance(surface, start_world, end, finger_radius);
                return (clr, end, true, final_c.abs());
            }
            prev_a = a;
        }
        // Still penetrating across outward extension: scan [min_a, max_a] too for max clearance.
        for s in 1..=EXT_STEPS {
            let t = s as f32 / EXT_STEPS as f32;
            let a = min_a + (max_a - min_a) * t;
            let c = phalanx_clearance(surface, start_world, eval_end(a), finger_radius);
            if c > best_c {
                best_c = c;
                best_a = a;
            }
        }
        let end = eval_end(best_a);
        return (best_a, end, best_c.abs() <= 0.015, best_c.abs());
    }

    const STEPS: usize = 24;
    let mut prev_a = min_a;
    let mut prev_c = c_min;

    for s in 1..=STEPS {
        let t = s as f32 / STEPS as f32;
        let a = min_a + (max_a - min_a) * t;
        let c = phalanx_clearance(surface, start_world, eval_end(a), finger_radius);
        if c <= 0.0 {
            // Bracketed contact between prev_a (c > 0) and a (c <= 0): refine via binary search.
            let mut lo = prev_a;
            let mut hi = a;
            for _ in 0..8 {
                let mid = 0.5 * (lo + hi);
                let cm = phalanx_clearance(surface, start_world, eval_end(mid), finger_radius);
                if cm <= 0.0 {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            // Choose `lo` so clearance is strictly >= 0.0 (zero interpenetration).
            let end = eval_end(lo);
            let final_c = phalanx_clearance(surface, start_world, end, finger_radius);
            return (lo, end, true, final_c.abs());
        }
        prev_a = a;
        prev_c = c;
    }

    // Did not touch surface before max_a: stay at max_a (or fallback if closer to natural pose).
    let end_max = eval_end(max_a);
    let near_contact = prev_c <= 0.012;
    (max_a, end_max, near_contact, prev_c.abs())
}

/// Solve per-finger, per-phalanx (MCP, PIP, DIP -> Tip) analytical surface-contact grasping.
///
/// Marches each phalanx inward until `surface.signed_distance(pt) <= finger_radius` so fingers
/// wrap tightly around cylinders, boxes, spheres, and planes without interpenetration.
pub fn solve_hand_grasp(
    side: HandSide,
    palm_world_pos: Vec3,
    palm_world_rot: Quat,
    style: GraspStyle,
    surface: &GraspSurface,
    grip_strength: f32,
    trigger_pull: f32,
) -> SolvedHandPose {
    let palm_pos = sanitize_vec3(palm_world_pos, Vec3::ZERO);
    let palm_rot = sanitize_quat(palm_world_rot);
    let grip = sanitize_f32(grip_strength, 1.0).clamp(0.0, 1.0);
    let trig = sanitize_f32(trigger_pull, 0.0).clamp(0.0, 1.0);
    let side_sign = match side {
        HandSide::Right => 1.0,
        HandSide::Left => -1.0,
    };

    let has_surface = !matches!(surface, GraspSurface::None);
    let mut fingers_in_contact: u8 = 0;

    let fingers: [SolvedFingerPose; 5] = std::array::from_fn(|idx| {
        let anat = &FINGER_ANATOMY[idx];
        let limits = style_limits_for_finger(style, idx, side_sign, grip, trig);

        let mcp_local = Vec3::new(
            anat.mcp_local_right.x * side_sign,
            anat.mcp_local_right.y,
            anat.mcp_local_right.z,
        );
        let p_mcp = palm_pos + palm_rot * mcp_local;

        let mut curls = limits.fallback_curls;
        let mut pts = [p_mcp; 4];
        let mut any_contact = false;
        let mut min_err = f32::INFINITY;

        if has_surface && limits.use_surface_contact {
            let mut cum = 0.0_f32;
            let mut cur_start = p_mcp;

            for seg in 0..3 {
                let (a, end_pt, hit, err) = march_phalanx_contact(
                    surface,
                    palm_rot,
                    idx,
                    side_sign,
                    limits.splay_rad,
                    cum,
                    cur_start,
                    anat.lengths[seg],
                    anat.radius,
                    limits.min_curls[seg],
                    limits.max_curls[seg],
                    limits.fallback_curls[seg],
                );
                curls[seg] = a;
                cum += a;
                pts[seg + 1] = end_pt;
                cur_start = end_pt;
                if hit {
                    any_contact = true;
                }
                if err < min_err {
                    min_err = err;
                }
            }
        } else {
            let mut cum = 0.0_f32;
            let mut cur_start = p_mcp;
            for seg in 0..3 {
                cum += curls[seg];
                let dir = finger_phalanx_dir_local(idx, side_sign, limits.splay_rad, cum);
                let end_pt = cur_start + palm_rot * (dir * anat.lengths[seg]);
                pts[seg + 1] = end_pt;
                cur_start = end_pt;
                if has_surface {
                    let c = phalanx_clearance(surface, pts[seg], end_pt, anat.radius).abs();
                    if c < min_err {
                        min_err = c;
                    }
                }
            }
        }

        if any_contact {
            fingers_in_contact = fingers_in_contact.saturating_add(1);
        }

        SolvedFingerPose {
            finger_name: anat.name.to_string(),
            mcp_curl_rad: sanitize_f32(curls[0], 0.0),
            pip_curl_rad: sanitize_f32(curls[1], 0.0),
            dip_curl_rad: sanitize_f32(curls[2], 0.0),
            splay_rad: sanitize_f32(limits.splay_rad, 0.0),
            joint_world_positions: [
                pts[0].to_array(),
                pts[1].to_array(),
                pts[2].to_array(),
                pts[3].to_array(),
            ],
            in_contact: any_contact,
            contact_error_m: if min_err.is_finite() { min_err } else { 0.0 },
        }
    });

    let trigger_curl = if style == GraspStyle::PistolTrigger {
        if trig < 0.05 {
            0.0
        } else {
            (trig - 0.05) / 0.95
        }
    } else {
        0.0
    };

    SolvedHandPose {
        side,
        style,
        palm_world_pos: palm_pos.to_array(),
        palm_world_rot: palm_rot.to_array(),
        fingers,
        fingers_in_contact,
        trigger_curl,
    }
}

// ---------------------------------------------------------------------------
// Skeleton Finger Pose Application (Mixamo / UE5 / Unity / glTF)
// ---------------------------------------------------------------------------

fn joint_matches_side(name_lower: &str, side: HandSide) -> bool {
    let is_left = name_lower.contains("left")
        || name_lower.ends_with("_l")
        || name_lower.ends_with(".l")
        || name_lower.ends_with("-l")
        || name_lower.starts_with("l_")
        || name_lower.starts_with("l.")
        || name_lower.contains("_l_");

    let is_right = name_lower.contains("right")
        || name_lower.ends_with("_r")
        || name_lower.ends_with(".r")
        || name_lower.ends_with("-r")
        || name_lower.starts_with("r_")
        || name_lower.starts_with("r.")
        || name_lower.contains("_r_");

    match side {
        HandSide::Left => is_left && !is_right,
        HandSide::Right => is_right && !is_left,
    }
}

fn match_finger_and_phalanx(name_lower: &str) -> Option<(usize, usize)> {
    // Skip non-articulated metacarpal / tip / end joints
    if name_lower.contains("metacarpal")
        || name_lower.contains("tip")
        || name_lower.contains("end")
        || name_lower.contains("_00")
    {
        return None;
    }

    let finger_idx = if name_lower.contains("thumb") {
        0
    } else if name_lower.contains("index") {
        1
    } else if name_lower.contains("middle") {
        2
    } else if name_lower.contains("ring") {
        3
    } else if name_lower.contains("pinky") || name_lower.contains("little") {
        4
    } else {
        return None;
    };

    let phalanx = if name_lower.contains("01")
        || name_lower.contains("1")
        || name_lower.contains("proximal")
    {
        0
    } else if name_lower.contains("02")
        || name_lower.contains("2")
        || name_lower.contains("intermediate")
    {
        1
    } else if name_lower.contains("03")
        || name_lower.contains("3")
        || name_lower.contains("distal")
    {
        2
    } else {
        return None;
    };

    Some((finger_idx, phalanx))
}

/// Apply a solved 5-finger grasp pose onto a skeleton's local joint poses.
///
/// Matches Mixamo (`LeftHandThumb1..3`, `RightHandIndex1..3`), UE5 (`thumb_01_l`, `index_01_r`),
/// and Unity/glTF finger joint names case-insensitively. Safely no-ops if no finger bones exist.
pub fn apply_hand_grasp_to_skeleton(
    skeleton: &Skeleton,
    poses: &mut [JointPose],
    grasp: &SolvedHandPose,
) {
    let count = skeleton.joints.len().min(poses.len());
    let side_sign = match grasp.side {
        HandSide::Right => 1.0_f32,
        HandSide::Left => -1.0_f32,
    };

    #[allow(clippy::needless_range_loop)]
    for i in 0..count {
        let name_lower = skeleton.joints[i].name.to_ascii_lowercase();
        if !joint_matches_side(&name_lower, grasp.side) {
            continue;
        }
        let Some((finger_idx, phalanx)) = match_finger_and_phalanx(&name_lower) else {
            continue;
        };

        let finger = &grasp.fingers[finger_idx];
        let curl = sanitize_f32(
            match phalanx {
                0 => finger.mcp_curl_rad,
                1 => finger.pip_curl_rad,
                _ => finger.dip_curl_rad,
            },
            0.0,
        );
        let splay = if phalanx == 0 {
            sanitize_f32(finger.splay_rad, 0.0)
        } else {
            0.0
        };

        let delta = if finger_idx == 0 {
            Quat::from_euler(EulerRot::YXZ, splay, curl, 0.25 * curl * side_sign)
        } else {
            Quat::from_euler(EulerRot::YXZ, splay, curl, 0.0)
        };

        let base_rot = sanitize_quat(poses[i].rotation);
        poses[i].rotation = (base_rot * delta).normalize();
    }
}

// ---------------------------------------------------------------------------
// Held-Item World Pose & Hand Target Solver
// ---------------------------------------------------------------------------

/// Build a hand palm world rotation where `-Y` points along `palm_normal_world` (toward the
/// grasped object) and `+X` aligns with `grip_axis_world`.
fn hand_rot_from_palm_and_axis(palm_normal_world: Vec3, grip_axis_world: Vec3) -> Quat {
    let y_axis = sanitize_dir(-palm_normal_world, Vec3::Y);
    let mut x_axis = sanitize_dir(grip_axis_world, Vec3::X);
    // Orthonormalize X against Y
    x_axis = (x_axis - y_axis * x_axis.dot(y_axis))
        .try_normalize()
        .unwrap_or_else(|| {
            let fallback = if y_axis.x.abs() < 0.9 {
                Vec3::X
            } else {
                Vec3::Z
            };
            y_axis.cross(fallback).normalize()
        });
    let z_axis = x_axis.cross(y_axis).normalize();
    Quat::from_mat3(&Mat3::from_cols(x_axis, y_axis, z_axis)).normalize()
}

/// Solve world-space pose, hand targets, grasp surfaces, and muzzle position for a held item
/// relative to the character's chest and facing orientation.
#[allow(clippy::too_many_arguments)]
pub fn solve_held_item_pose(
    affordance: &ObjectAffordance,
    chest_world: Vec3,
    facing_rot: Quat,
    aim_weight: f32,
    wall_tuck: f32,
    recoil_kick: f32,
    inertia_offset: Vec3,
    inertia_rot: Quat,
) -> HeldItemWorldPose {
    let chest = sanitize_vec3(chest_world, Vec3::ZERO);
    let facing = sanitize_quat(facing_rot);
    let aim = sanitize_f32(aim_weight, 0.0).clamp(0.0, 1.0);
    let tuck = sanitize_f32(wall_tuck, 0.0).clamp(0.0, 1.0);
    let recoil = sanitize_f32(recoil_kick, 0.0).clamp(0.0, 1.2);
    let in_off = sanitize_vec3(inertia_offset, Vec3::ZERO);
    let in_rot = sanitize_quat(inertia_rot);
    let he = sanitize_vec3(affordance.half_extents, Vec3::splat(0.05)).abs();

    let (hip_local, aim_local) = match affordance.category {
        AffordanceCategory::Pistol => (
            Vec3::new(0.17, -0.06, 0.34),
            Vec3::new(0.03, 0.08, 0.46),
        ),
        AffordanceCategory::Rifle => (
            Vec3::new(0.14, -0.09, 0.34),
            Vec3::new(0.11, 0.04, 0.38),
        ),
        AffordanceCategory::HeavyWeapon => (
            Vec3::new(0.20, -0.18, 0.36),
            Vec3::new(0.16, -0.08, 0.42),
        ),
        AffordanceCategory::OneHandTool => (
            Vec3::new(0.24, -0.12, 0.30),
            Vec3::new(0.14, 0.04, 0.38),
        ),
        AffordanceCategory::TwoHandTool => (
            Vec3::new(0.14, -0.10, 0.34),
            Vec3::new(0.08, 0.06, 0.40),
        ),
        AffordanceCategory::TwoHandCarryBox => {
            let z_pad = he.z.min(0.35);
            (
                Vec3::new(0.0, -0.20, 0.30 + z_pad * 0.55),
                Vec3::new(0.0, -0.14, 0.32 + z_pad * 0.55),
            )
        }
        AffordanceCategory::SmallProp => (
            Vec3::new(0.20, -0.08, 0.28),
            Vec3::new(0.10, 0.06, 0.36),
        ),
        AffordanceCategory::SurfaceBrace
        | AffordanceCategory::LedgeEdge
        | AffordanceCategory::None => (
            Vec3::new(0.18, -0.06, 0.30),
            Vec3::new(0.18, -0.06, 0.30),
        ),
    };

    let mut local_pos = hip_local.lerp(aim_local, aim);
    local_pos.z -= tuck * 0.18 + recoil * 0.08;
    local_pos += in_off;

    let tuck_rot = Quat::from_euler(EulerRot::YXZ, -tuck * 0.45, -tuck * 0.55, 0.0);
    let recoil_rot = Quat::from_rotation_x(-recoil);

    let world_rot = (facing * tuck_rot * recoil_rot * in_rot).normalize();
    let world_pos = chest + facing * local_pos;

    let grip = &affordance.grip;
    let prim_local = sanitize_vec3(grip.primary_hand_local, Vec3::ZERO);
    let primary_hand_target = world_pos + world_rot * prim_local;
    let prim_palm_n = world_rot * sanitize_dir(grip.primary_palm_normal, Vec3::NEG_X);
    let prim_axis = world_rot * sanitize_dir(grip.primary_grip_axis, Vec3::Y);
    let primary_hand_rot = hand_rot_from_palm_and_axis(prim_palm_n, prim_axis);

    let primary_surface = match affordance.category {
        AffordanceCategory::TwoHandCarryBox => GraspSurface::BoxSurface {
            center: world_pos,
            half_extents: he,
            rotation: world_rot,
        },
        AffordanceCategory::SmallProp if grip.primary_style == GraspStyle::SphericalPalm => {
            GraspSurface::Sphere {
                center: world_pos,
                radius: sanitize_f32(grip.primary_radius_m, 0.04).max(0.015),
            }
        }
        AffordanceCategory::SurfaceBrace => GraspSurface::Plane {
            point: primary_hand_target,
            normal: sanitize_dir(-prim_palm_n, Vec3::Z),
        },
        AffordanceCategory::None => GraspSurface::None,
        _ => GraspSurface::Cylinder {
            center: primary_hand_target,
            axis: prim_axis,
            radius: sanitize_f32(grip.primary_radius_m, 0.02).max(0.008),
            half_len: he.max_element().clamp(0.06, 0.45),
        },
    };

    let (secondary_hand_target, secondary_hand_rot, secondary_surface) =
        if let Some(sec_local_raw) = grip.secondary_hand_local {
            let sec_local = sanitize_vec3(sec_local_raw, Vec3::ZERO);
            let sec_target = world_pos + world_rot * sec_local;
            let sec_palm_n = world_rot * sanitize_dir(grip.secondary_palm_normal, Vec3::Y);
            let sec_axis = world_rot * sanitize_dir(grip.secondary_grip_axis, Vec3::Z);
            let sec_rot = hand_rot_from_palm_and_axis(sec_palm_n, sec_axis);
            let sec_surf = match affordance.category {
                AffordanceCategory::TwoHandCarryBox => GraspSurface::BoxSurface {
                    center: world_pos,
                    half_extents: he,
                    rotation: world_rot,
                },
                _ => GraspSurface::Cylinder {
                    center: sec_target,
                    axis: sec_axis,
                    radius: sanitize_f32(grip.secondary_radius_m, 0.022).max(0.008),
                    half_len: he.max_element().clamp(0.06, 0.45),
                },
            };
            (Some(sec_target), sec_rot, sec_surf)
        } else {
            (None, Quat::IDENTITY, GraspSurface::None)
        };

    let muzzle_world = world_pos + world_rot * sanitize_vec3(grip.muzzle_or_tip_local, Vec3::Z * 0.1);

    HeldItemWorldPose {
        world_pos,
        world_rot,
        primary_hand_target,
        primary_hand_rot,
        secondary_hand_target,
        secondary_hand_rot,
        primary_surface,
        secondary_surface,
        muzzle_world,
    }
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::Joint;
    use glam::Mat4;

    #[test]
    fn auto_inference_classifies_common_objects() {
        let pistol = infer_object_affordance(
            "tactical_pistol",
            &[],
            Vec3::new(-0.02, -0.07, -0.08),
            Vec3::new(0.02, 0.07, 0.12),
            None,
        );
        assert_eq!(pistol.category, AffordanceCategory::Pistol);
        assert!(!pistol.two_handed);
        assert_eq!(pistol.grip.primary_style, GraspStyle::PistolTrigger);
        assert!(pistol.feel.mass_kg > 0.5 && pistol.feel.mass_kg < 2.0);

        let rifle = infer_object_affordance(
            "ar15_carbine",
            &["weapon"],
            Vec3::new(-0.03, -0.09, -0.35),
            Vec3::new(0.03, 0.09, 0.50),
            None,
        );
        assert_eq!(rifle.category, AffordanceCategory::Rifle);
        assert!(rifle.two_handed);
        assert_eq!(rifle.grip.primary_style, GraspStyle::PistolTrigger);
        assert_eq!(rifle.grip.secondary_style, GraspStyle::RifleForendCClamp);
        assert!(rifle.feel.mass_kg > 2.0 && rifle.feel.mass_kg < 6.5);

        let heavy = infer_object_affordance(
            "minigun_mk2",
            &[],
            Vec3::new(-0.12, -0.14, -0.45),
            Vec3::new(0.12, 0.14, 0.65),
            None,
        );
        assert_eq!(heavy.category, AffordanceCategory::HeavyWeapon);
        assert!(heavy.two_handed);
        assert_eq!(heavy.grip.primary_style, GraspStyle::CylindricalPower);
        assert!(heavy.feel.mass_kg >= 8.5);

        let hammer = infer_object_affordance(
            "claw_hammer",
            &[],
            Vec3::new(-0.03, -0.17, -0.06),
            Vec3::new(0.03, 0.17, 0.06),
            None,
        );
        assert_eq!(hammer.category, AffordanceCategory::OneHandTool);
        assert!(!hammer.two_handed);
        assert_eq!(hammer.grip.primary_style, GraspStyle::CylindricalPower);

        let axe = infer_object_affordance(
            "two_hand_axe",
            &[],
            Vec3::new(-0.03, -0.45, -0.09),
            Vec3::new(0.03, 0.45, 0.09),
            None,
        );
        assert_eq!(axe.category, AffordanceCategory::TwoHandTool);
        assert!(axe.two_handed);
        assert_eq!(axe.grip.primary_style, GraspStyle::CylindricalPower);
        assert!(axe.grip.secondary_hand_local.is_some());

        let crate_obj = infer_object_affordance(
            "supply_crate",
            &[],
            Vec3::new(-0.25, -0.25, -0.25),
            Vec3::new(0.25, 0.25, 0.25),
            None,
        );
        assert_eq!(crate_obj.category, AffordanceCategory::TwoHandCarryBox);
        assert!(crate_obj.two_handed);
        assert_eq!(crate_obj.grip.primary_style, GraspStyle::FlatSurfaceBrace);
        assert!(crate_obj.feel.mass_kg >= 7.0);

        let orb = infer_object_affordance(
            "energy_orb",
            &[],
            Vec3::new(-0.045, -0.045, -0.045),
            Vec3::new(0.045, 0.045, 0.045),
            None,
        );
        assert_eq!(orb.category, AffordanceCategory::SmallProp);
        assert!(!orb.two_handed);
        assert_eq!(orb.grip.primary_style, GraspStyle::SphericalPalm);
        assert!(orb.feel.mass_kg < 1.5);

        // Builtin presets smoke check
        assert!(builtin_held_item_affordance("none").is_none());
        assert!(builtin_held_item_affordance("").is_none());
        assert_eq!(
            builtin_held_item_affordance("pistol").unwrap().category,
            AffordanceCategory::Pistol
        );
        assert_eq!(
            builtin_held_item_affordance("flashlight").unwrap().category,
            AffordanceCategory::OneHandTool
        );
    }

    #[test]
    fn finger_wrap_cylinder_thin_vs_thick_no_penetration() {
        let palm_pos = Vec3::ZERO;
        let palm_rot = Quat::IDENTITY;

        let thin_r = 0.016;
        let thin_cyl = GraspSurface::Cylinder {
            center: Vec3::new(0.0, -(thin_r + 0.014), 0.032),
            axis: Vec3::X,
            radius: thin_r,
            half_len: 0.12,
        };

        let thick_r = 0.045;
        let thick_cyl = GraspSurface::Cylinder {
            center: Vec3::new(0.0, -(thick_r + 0.014), 0.032),
            axis: Vec3::X,
            radius: thick_r,
            half_len: 0.12,
        };

        let thin_pose = solve_hand_grasp(
            HandSide::Right,
            palm_pos,
            palm_rot,
            GraspStyle::CylindricalPower,
            &thin_cyl,
            1.0,
            0.0,
        );
        let thick_pose = solve_hand_grasp(
            HandSide::Right,
            palm_pos,
            palm_rot,
            GraspStyle::CylindricalPower,
            &thick_cyl,
            1.0,
            0.0,
        );

        assert!(
            thin_pose.fingers_in_contact >= 3,
            "expected >=3 fingers contacting thin cylinder, got {}",
            thin_pose.fingers_in_contact
        );
        assert!(
            thick_pose.fingers_in_contact >= 3,
            "expected >=3 fingers contacting thick cylinder, got {}",
            thick_pose.fingers_in_contact
        );

        // Average curl across index..pinky must be strictly smaller on the wider cylinder.
        let avg_curl = |pose: &SolvedHandPose| -> f32 {
            pose.fingers[1..5]
                .iter()
                .map(|f| f.mcp_curl_rad + f.pip_curl_rad + f.dip_curl_rad)
                .sum::<f32>()
                / 4.0
        };
        let thin_curl = avg_curl(&thin_pose);
        let thick_curl = avg_curl(&thick_pose);
        assert!(
            thick_curl < thin_curl,
            "wider cylinder ({thick_curl:.3}) should yield smaller curl than thin cylinder ({thin_curl:.3})"
        );

        // Verify zero interpenetration on all solved joint positions for both cylinders.
        for (label, pose, surf) in [
            ("thin", &thin_pose, &thin_cyl),
            ("thick", &thick_pose, &thick_cyl),
        ] {
            for (fi, finger) in pose.fingers.iter().enumerate() {
                let r = FINGER_ANATOMY[fi].radius;
                for ji in 1..4 {
                    let pt = Vec3::from_array(finger.joint_world_positions[ji]);
                    let sdf = surf.signed_distance(pt);
                    assert!(
                        sdf >= r - 0.002,
                        "{label} cylinder finger {} joint {ji} penetrated surface: sdf={sdf:.5}, r={r:.5}",
                        finger.finger_name
                    );
                }
            }
        }
    }

    #[test]
    fn pistol_trigger_discipline_index_curl() {
        let grip_cyl = GraspSurface::Cylinder {
            center: Vec3::new(0.0, -0.032, 0.030),
            axis: Vec3::X,
            radius: 0.018,
            half_len: 0.08,
        };

        let off_trigger = solve_hand_grasp(
            HandSide::Right,
            Vec3::ZERO,
            Quat::IDENTITY,
            GraspStyle::PistolTrigger,
            &grip_cyl,
            1.0,
            0.0,
        );
        let on_trigger = solve_hand_grasp(
            HandSide::Right,
            Vec3::ZERO,
            Quat::IDENTITY,
            GraspStyle::PistolTrigger,
            &grip_cyl,
            1.0,
            1.0,
        );

        let off_index = &off_trigger.fingers[1];
        let on_index = &on_trigger.fingers[1];
        let off_sum = off_index.mcp_curl_rad + off_index.pip_curl_rad + off_index.dip_curl_rad;
        let on_sum = on_index.mcp_curl_rad + on_index.pip_curl_rad + on_index.dip_curl_rad;

        assert!(
            off_sum < 0.30,
            "index finger should stay straight off trigger, got total curl {off_sum:.3}"
        );
        assert!(
            on_sum > off_sum + 1.0,
            "pulling trigger should substantially curl index finger: off={off_sum:.3}, on={on_sum:.3}"
        );
        assert_eq!(off_trigger.trigger_curl, 0.0);
        assert!((on_trigger.trigger_curl - 1.0).abs() < 1e-5);
    }

    #[test]
    fn flat_wall_brace_keeps_fingers_extended_and_flush() {
        let wall_plane = GraspSurface::Plane {
            point: Vec3::new(0.0, -0.018, 0.0),
            normal: Vec3::Y,
        };
        let brace = solve_hand_grasp(
            HandSide::Right,
            Vec3::ZERO,
            Quat::IDENTITY,
            GraspStyle::FlatSurfaceBrace,
            &wall_plane,
            1.0,
            0.0,
        );

        assert!(
            brace.fingers_in_contact >= 4,
            "expected >=4 fingers flush against plane, got {}",
            brace.fingers_in_contact
        );
        for (fi, finger) in brace.fingers.iter().enumerate() {
            assert!(
                finger.mcp_curl_rad.abs() <= 0.35
                    && finger.pip_curl_rad.abs() <= 0.30
                    && finger.dip_curl_rad.abs() <= 0.25,
                "finger {} should remain extended during flat brace: ({:.3}, {:.3}, {:.3})",
                finger.finger_name,
                finger.mcp_curl_rad,
                finger.pip_curl_rad,
                finger.dip_curl_rad
            );
            let tip = Vec3::from_array(finger.joint_world_positions[3]);
            let sdf = wall_plane.signed_distance(tip);
            assert!(
                sdf >= FINGER_ANATOMY[fi].radius - 0.002,
                "finger {} tip penetrated wall plane: sdf={sdf:.5}",
                finger.finger_name
            );
        }
    }

    #[test]
    fn heavy_crate_has_larger_counterbalance_and_inertia_than_pistol() {
        let pistol = builtin_held_item_affordance("pistol").unwrap();
        let heavy_crate = builtin_held_item_affordance("heavy_crate").unwrap();

        assert!(
            heavy_crate.feel.torso_counterbalance_pitch > pistol.feel.torso_counterbalance_pitch * 3.0,
            "crate pitch ({}) should far exceed pistol pitch ({})",
            heavy_crate.feel.torso_counterbalance_pitch,
            pistol.feel.torso_counterbalance_pitch
        );
        assert!(
            heavy_crate.feel.inertia_lag > pistol.feel.inertia_lag * 3.0,
            "crate inertia_lag ({}) should far exceed pistol inertia_lag ({})",
            heavy_crate.feel.inertia_lag,
            pistol.feel.inertia_lag
        );
    }

    #[test]
    fn apply_hand_grasp_mutates_finger_joints_with_normalized_quaternions() {
        let joint_names = [
            "Hips",
            "RightHand",
            "RightHandThumb1",
            "RightHandThumb2",
            "RightHandThumb3",
            "RightHandIndex1",
            "RightHandIndex2",
            "RightHandIndex3",
            "index_01_l", // opposite side: must remain untouched for Right hand
        ];
        let skeleton = Skeleton {
            joints: joint_names
                .iter()
                .enumerate()
                .map(|(i, n)| Joint {
                    name: (*n).to_string(),
                    parent: if i == 0 { None } else { Some(0) },
                    rest_translation: Vec3::ZERO,
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                })
                .collect(),
            inverse_bind_matrices: vec![Mat4::IDENTITY; joint_names.len()],
        };
        let mut poses = skeleton.rest_poses();

        let cyl = GraspSurface::Cylinder {
            center: Vec3::new(0.0, -0.032, 0.030),
            axis: Vec3::X,
            radius: 0.020,
            half_len: 0.10,
        };
        let grasp = solve_hand_grasp(
            HandSide::Right,
            Vec3::ZERO,
            Quat::IDENTITY,
            GraspStyle::CylindricalPower,
            &cyl,
            1.0,
            0.0,
        );

        apply_hand_grasp_to_skeleton(&skeleton, &mut poses, &grasp);

        // Non-finger and opposite-side joints stay at identity.
        assert_eq!(poses[0].rotation, Quat::IDENTITY);
        assert_eq!(poses[1].rotation, Quat::IDENTITY);
        assert_eq!(poses[8].rotation, Quat::IDENTITY);

        // Right-hand finger joints must be mutated and normalized.
        for idx in 2..=7 {
            let q = poses[idx].rotation;
            assert!(q.is_finite());
            assert!(
                (q.length() - 1.0).abs() < 1e-5,
                "joint {} quaternion not normalized: len={}",
                joint_names[idx],
                q.length()
            );
            assert!(
                q.angle_between(Quat::IDENTITY) > 0.01,
                "joint {} was not rotated by hand grasp",
                joint_names[idx]
            );
        }
    }

    #[test]
    fn non_finite_inputs_are_sanitized() {
        let nan_aff = infer_object_affordance(
            "pistol",
            &[],
            Vec3::new(f32::NAN, f32::INFINITY, f32::NEG_INFINITY),
            Vec3::new(f32::NAN, 0.1, 0.2),
            Some(f32::NAN),
        );
        assert!(nan_aff.feel.mass_kg.is_finite());
        assert!(nan_aff.half_extents.is_finite());

        let mut feel_state = HeldObjectFeelState {
            pos_offset: Vec3::splat(f32::NAN),
            pos_vel: Vec3::splat(f32::INFINITY),
            rot_offset_rad: Vec3::splat(f32::NEG_INFINITY),
            rot_vel_rad: Vec3::splat(f32::NAN),
            recoil_rad: f32::NAN,
            recoil_vel: f32::INFINITY,
        };
        let (off, rot, rec) = feel_state.step(
            &nan_aff.feel,
            Vec3::new(f32::NAN, f32::INFINITY, 1.0),
            f32::NAN,
            f32::INFINITY,
            f32::NAN,
            f32::NAN,
        );
        assert!(off.is_finite());
        assert!(rot.is_finite() && (rot.length() - 1.0).abs() < 1e-5);
        assert!(rec.is_finite());

        let bad_surface = GraspSurface::Cylinder {
            center: Vec3::splat(f32::NAN),
            axis: Vec3::ZERO,
            radius: f32::NAN,
            half_len: f32::INFINITY,
        };
        let grasp = solve_hand_grasp(
            HandSide::Left,
            Vec3::splat(f32::NAN),
            Quat::from_xyzw(f32::NAN, 0.0, 0.0, 0.0),
            GraspStyle::CylindricalPower,
            &bad_surface,
            f32::NAN,
            f32::INFINITY,
        );
        assert!(grasp.palm_world_pos.iter().all(|v| v.is_finite()));
        assert!(grasp.palm_world_rot.iter().all(|v| v.is_finite()));
        for f in &grasp.fingers {
            assert!(f.mcp_curl_rad.is_finite());
            assert!(f.pip_curl_rad.is_finite());
            assert!(f.dip_curl_rad.is_finite());
            assert!(f.splay_rad.is_finite());
            assert!(f.contact_error_m.is_finite());
            for pt in &f.joint_world_positions {
                assert!(pt.iter().all(|v| v.is_finite()));
            }
        }

        let world_pose = solve_held_item_pose(
            &nan_aff,
            Vec3::splat(f32::NAN),
            Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            Vec3::splat(f32::NAN),
            Quat::from_xyzw(f32::NAN, f32::NAN, f32::NAN, f32::NAN),
        );
        assert!(world_pose.world_pos.is_finite());
        assert!(world_pose.world_rot.is_finite());
        assert!(world_pose.primary_hand_target.is_finite());
        assert!(world_pose.primary_hand_rot.is_finite());
        assert!(world_pose.muzzle_world.is_finite());
    }
}
