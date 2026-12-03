//! AAA High-Fidelity Tactical Shooter Simulation Subsystems.
//!
//! Covers:
//! - Exterior & terminal ballistics (quadratic aerodynamic drag, gravity, 3D turbulent wind
//!   coupled to [`WindField3D`], spin-drift, material penetration/ricochet, NIJ armor plate
//!   degradation & blunt trauma).
//! - Weapon mechanics, modular attachments, 6-DOF spring-damper recoil, ADS & dynamic bloom.
//! - Anatomical 7-zone humanoid [`HitboxRig`] and 64-player server-side lag-compensated
//!   [`HitRegTimeline`] rewind.
//! - Tactical Squad AI ([`TacticalSquadAi`]) with cover scoring, bullet-whiz suppression,
//!   coordinated flanking, and grenade evasion.

use crate::character_ai::{
    Blackboard, Consideration, ResponseCurve, UnifiedAiAgent, UtilityAction, UtilitySelector,
};
use crate::human_ai::{HumanAutonomySystem, HumanBehaviorState};
use crate::nav::recast3d::NavMesh3D;
use crate::weather::WindField3D;
use glam::Vec3;
use std::collections::VecDeque;

const AIR_DENSITY_KG_M3: f32 = 1.225;
const GRAVITY_MPS2: f32 = 9.81;

// ============================================================================
// 1. Exterior & Terminal Ballistics
// ============================================================================

/// Physical surface material properties for penetration and ricochet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceMaterial {
    Drywall,
    Wood,
    SheetMetal,
    Brick,
    Concrete,
    SteelPlate,
    BallisticGlass,
}

impl SurfaceMaterial {
    /// Energy (Joules) required to penetrate 1 cm of this material.
    pub fn penetration_j_per_cm(self) -> f32 {
        match self {
            Self::Drywall => 35.0,
            Self::Wood => 110.0,
            Self::SheetMetal => 190.0,
            Self::BallisticGlass => 320.0,
            Self::Brick => 420.0,
            Self::Concrete => 680.0,
            Self::SteelPlate => 1450.0,
        }
    }

    /// Grazing angle (degrees from surface tangent) below which a round ricochets.
    pub fn ricochet_grazing_deg(self) -> f32 {
        match self {
            Self::Drywall => 4.0,
            Self::Wood => 10.0,
            Self::Brick => 15.0,
            Self::BallisticGlass => 18.0,
            Self::SheetMetal => 22.0,
            Self::Concrete => 24.0,
            Self::SteelPlate => 30.0,
        }
    }

    /// Velocity retention fraction on a grazing ricochet.
    pub fn ricochet_retention(self) -> f32 {
        match self {
            Self::Drywall => 0.35,
            Self::Wood => 0.48,
            Self::Brick => 0.55,
            Self::BallisticGlass => 0.62,
            Self::SheetMetal => 0.68,
            Self::Concrete => 0.64,
            Self::SteelPlate => 0.78,
        }
    }
}

/// Physical cartridge & projectile specification.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectileSpec {
    pub caliber_name: &'static str,
    /// Projectile mass in kilograms (e.g., 4.0 g = 0.004 kg for 5.56 NATO).
    pub mass_kg: f32,
    /// Reference muzzle velocity in m/s.
    pub muzzle_velocity_mps: f32,
    /// Cross-sectional area in m^2 (pi * r^2).
    pub area_m2: f32,
    /// Aerodynamic drag coefficient (G1/G7 effective Cd).
    pub drag_coeff: f32,
    /// Right-hand rifling spin-drift lateral acceleration factor.
    pub spin_drift_factor: f32,
    /// Armor-piercing penetration multiplier (`1.0` = FMJ, `1.35` = AP).
    pub ap_factor: f32,
    /// Base flesh damage at reference muzzle energy.
    pub base_damage: f32,
    /// Whether this round renders a glowing tracer streak.
    pub is_tracer: bool,
}

impl ProjectileSpec {
    pub fn caliber_556_m855a1() -> Self {
        Self {
            caliber_name: "5.56x45mm M855A1",
            mass_kg: 0.00402,
            muzzle_velocity_mps: 915.0,
            area_m2: 2.55e-5,
            drag_coeff: 0.295,
            spin_drift_factor: 0.00045,
            ap_factor: 1.25,
            base_damage: 42.0,
            is_tracer: false,
        }
    }

    pub fn caliber_762_m80() -> Self {
        Self {
            caliber_name: "7.62x51mm M80",
            mass_kg: 0.00953,
            muzzle_velocity_mps: 838.0,
            area_m2: 4.80e-5,
            drag_coeff: 0.285,
            spin_drift_factor: 0.00052,
            ap_factor: 1.35,
            base_damage: 64.0,
            is_tracer: false,
        }
    }

    pub fn caliber_338_lapua() -> Self {
        Self {
            caliber_name: ".338 Lapua Magnum",
            mass_kg: 0.0162,
            muzzle_velocity_mps: 915.0,
            area_m2: 5.78e-5,
            drag_coeff: 0.245,
            spin_drift_factor: 0.00058,
            ap_factor: 1.65,
            base_damage: 110.0,
            is_tracer: true,
        }
    }

    pub fn caliber_9mm_jhp() -> Self {
        Self {
            caliber_name: "9x19mm JHP",
            mass_kg: 0.0080,
            muzzle_velocity_mps: 375.0,
            area_m2: 6.39e-5,
            drag_coeff: 0.36,
            spin_drift_factor: 0.00025,
            ap_factor: 0.72,
            base_damage: 34.0,
            is_tracer: false,
        }
    }

    pub fn kinetic_energy_j(&self, speed_mps: f32) -> f32 {
        0.5 * self.mass_kg * speed_mps * speed_mps
    }
}

/// Axis-aligned solid obstacle for ballistic penetration and ricochet queries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BallisticCollider {
    pub id: u32,
    pub min: Vec3,
    pub max: Vec3,
    pub material: SurfaceMaterial,
}

impl BallisticCollider {
    /// Slab ray-AABB intersection on segment `origin + dir * t` for `t in [0, max_t]`.
    /// Returns `(t_enter, t_exit, enter_normal)`.
    pub fn intersect_segment(
        &self,
        origin: Vec3,
        dir: Vec3,
        max_t: f32,
    ) -> Option<(f32, f32, Vec3)> {
        let mut t_min = 0.0_f32;
        let mut t_max = max_t;
        let mut hit_normal = Vec3::Y;

        for axis in 0..3 {
            let o = origin[axis];
            let d = dir[axis];
            let bmin = self.min[axis];
            let bmax = self.max[axis];
            if d.abs() < 1.0e-7 {
                if o < bmin || o > bmax {
                    return None;
                }
            } else {
                let inv_d = 1.0 / d;
                let mut t1 = (bmin - o) * inv_d;
                let mut t2 = (bmax - o) * inv_d;
                let mut n = Vec3::ZERO;
                n[axis] = -1.0;
                if t1 > t2 {
                    std::mem::swap(&mut t1, &mut t2);
                    n[axis] = 1.0;
                }
                if t1 > t_min {
                    t_min = t1;
                    hit_normal = n;
                }
                t_max = t_max.min(t2);
                if t_min > t_max {
                    return None;
                }
            }
        }
        if t_min >= 0.0 && t_min <= max_t {
            Some((t_min, t_max.min(max_t), hit_normal))
        } else {
            None
        }
    }
}

/// NIJ body armor plate with durability degradation and blunt trauma transfer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArmorPlate {
    pub nij_level: u8,
    pub durability: f32,
    pub max_durability: f32,
    /// Energy (Joules) stopped by an intact plate.
    pub stopping_energy_j: f32,
    /// Fraction of stopped damage transmitted as blunt trauma.
    pub blunt_trauma_ratio: f32,
}

impl ArmorPlate {
    pub fn nij_iiia() -> Self {
        Self {
            nij_level: 2,
            durability: 60.0,
            max_durability: 60.0,
            stopping_energy_j: 850.0,
            blunt_trauma_ratio: 0.25,
        }
    }

    pub fn nij_iii() -> Self {
        Self {
            nij_level: 3,
            durability: 100.0,
            max_durability: 100.0,
            stopping_energy_j: 2600.0,
            blunt_trauma_ratio: 0.18,
        }
    }

    pub fn nij_iv() -> Self {
        Self {
            nij_level: 4,
            durability: 140.0,
            max_durability: 140.0,
            stopping_energy_j: 4600.0,
            blunt_trauma_ratio: 0.14,
        }
    }

    /// Absorb an incoming impact; returns `(penetrated, final_damage_multiplier)`.
    pub fn absorb_impact(&mut self, effective_energy_j: f32) -> (bool, f32) {
        if self.durability <= 0.0 || self.max_durability <= 0.0 {
            return (true, 1.0);
        }
        let integrity = (self.durability / self.max_durability).clamp(0.0, 1.0);
        let effective_stop = self.stopping_energy_j * (0.35 + 0.65 * integrity);
        let wear = (effective_energy_j / self.stopping_energy_j.max(1.0)) * 28.0;
        self.durability = (self.durability - wear).max(0.0);

        if effective_energy_j <= effective_stop {
            (false, self.blunt_trauma_ratio)
        } else {
            let excess = ((effective_energy_j - effective_stop) / effective_energy_j).clamp(0.25, 1.0);
            (true, excess)
        }
    }
}

/// Live in-flight ballistic projectile.
#[derive(Clone, Copy, Debug)]
pub struct ActiveProjectile {
    pub id: u64,
    pub owner_id: u32,
    pub spec: ProjectileSpec,
    pub position: Vec3,
    pub prev_position: Vec3,
    pub velocity: Vec3,
    pub age_s: f32,
    pub max_lifetime_s: f32,
    pub penetrations: u8,
    pub ricochets: u8,
    pub alive: bool,
}

/// Terminal ballistic impact event (world obstacle or ricochet/penetration).
#[derive(Clone, Copy, Debug)]
pub struct BallisticHit {
    pub projectile_id: u64,
    pub owner_id: u32,
    pub collider_id: u32,
    pub position: Vec3,
    pub normal: Vec3,
    pub impact_speed_mps: f32,
    pub impact_energy_j: f32,
    pub material: SurfaceMaterial,
    pub penetrated: bool,
    pub ricocheted: bool,
    pub remaining_energy_j: f32,
}

/// Deterministic exterior & terminal ballistic simulation engine.
#[derive(Clone, Debug, Default)]
pub struct BallisticSim {
    pub projectiles: Vec<ActiveProjectile>,
    pub colliders: Vec<BallisticCollider>,
    pub hits: Vec<BallisticHit>,
    next_id: u64,
}

impl BallisticSim {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_collider(&mut self, collider: BallisticCollider) {
        self.colliders.push(collider);
    }

    pub fn spawn_projectile(
        &mut self,
        owner_id: u32,
        spec: ProjectileSpec,
        origin: Vec3,
        direction: Vec3,
        velocity_scale: f32,
    ) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        let dir = direction.normalize_or_zero();
        let dir = if dir.length_squared() < 1.0e-6 { Vec3::NEG_Z } else { dir };
        let vel = dir * (spec.muzzle_velocity_mps * velocity_scale.max(0.1));
        self.projectiles.push(ActiveProjectile {
            id,
            owner_id,
            spec,
            position: origin,
            prev_position: origin,
            velocity: vel,
            age_s: 0.0,
            max_lifetime_s: 5.0,
            penetrations: 0,
            ricochets: 0,
            alive: true,
        });
        id
    }

    /// Advance all active projectiles by `dt_s` under gravity, aerodynamic drag, 3D wind, and spin-drift.
    pub fn step(&mut self, dt_s: f32, time_s: f32, wind: &WindField3D) -> &[BallisticHit] {
        self.hits.clear();
        if !dt_s.is_finite() || dt_s <= 0.0 {
            return &self.hits;
        }
        let dt = dt_s.min(0.05);

        for proj in &mut self.projectiles {
            if !proj.alive {
                continue;
            }
            proj.prev_position = proj.position;
            proj.age_s += dt;
            if proj.age_s >= proj.max_lifetime_s || proj.velocity.length_squared() < 25.0 {
                proj.alive = false;
                continue;
            }

            // Midpoint (RK2) velocity update with quadratic drag, gravity, 3D wind, and spin-drift.
            let wind_v = wind.sample(proj.position, time_s);
            let accel_fn = |v: Vec3| -> Vec3 {
                let v_rel = v - wind_v;
                let speed = v_rel.length();
                let drag_mag = 0.5
                    * AIR_DENSITY_KG_M3
                    * speed
                    * speed
                    * proj.spec.drag_coeff
                    * proj.spec.area_m2
                    / proj.spec.mass_kg.max(1.0e-5);
                let drag = if speed > 1.0e-4 {
                    -v_rel * (drag_mag / speed)
                } else {
                    Vec3::ZERO
                };
                // Right-hand rifling spin-drift perpendicular to horizontal velocity.
                let horiz = Vec3::new(v.x, 0.0, v.z);
                let right = horiz.cross(Vec3::Y).normalize_or_zero();
                let spin = right * (proj.spec.spin_drift_factor * speed);
                drag + Vec3::new(0.0, -GRAVITY_MPS2, 0.0) + spin
            };

            let a0 = accel_fn(proj.velocity);
            let v_mid = proj.velocity + a0 * (0.5 * dt);
            let a1 = accel_fn(v_mid);
            let new_vel = proj.velocity + a1 * dt;
            let disp = (proj.velocity + new_vel) * (0.5 * dt);
            let seg_len = disp.length();

            if seg_len > 1.0e-5 && !self.colliders.is_empty() {
                let seg_dir = disp / seg_len;
                let mut best: Option<(usize, f32, f32, Vec3)> = None;
                for (idx, col) in self.colliders.iter().enumerate() {
                    if let Some((t_en, t_ex, n)) = col.intersect_segment(proj.position, seg_dir, seg_len) {
                        if best.is_none_or(|b| t_en < b.1) {
                            best = Some((idx, t_en, t_ex, n));
                        }
                    }
                }

                if let Some((idx, t_en, t_ex, normal)) = best {
                    let col = self.colliders[idx];
                    let impact_pos = proj.position + seg_dir * t_en;
                    let impact_speed = new_vel.length();
                    let impact_energy = proj.spec.kinetic_energy_j(impact_speed);
                    let grazing_sin = (-seg_dir.dot(normal)).clamp(0.0, 1.0);
                    let grazing_deg = grazing_sin.asin().to_degrees();

                    let mut penetrated = false;
                    let mut ricocheted = false;
                    let mut remaining_energy = 0.0;

                    if grazing_deg < col.material.ricochet_grazing_deg() && proj.ricochets < 2 {
                        // Grazing ricochet
                        ricocheted = true;
                        proj.ricochets += 1;
                        let refl = (seg_dir - 2.0 * seg_dir.dot(normal) * normal).normalize_or_zero();
                        let retained_speed = impact_speed * col.material.ricochet_retention();
                        proj.position = impact_pos + normal * 0.015;
                        proj.velocity = refl * retained_speed;
                        remaining_energy = proj.spec.kinetic_energy_j(retained_speed);
                    } else {
                        // Compute path thickness through collider (in cm)
                        let thickness_cm = ((t_ex - t_en).max(0.02)) * 100.0;
                        let req_energy = thickness_cm * col.material.penetration_j_per_cm();
                        let eff_energy = impact_energy * proj.spec.ap_factor;
                        if eff_energy > req_energy && proj.penetrations < 3 {
                            penetrated = true;
                            proj.penetrations += 1;
                            remaining_energy = ((eff_energy - req_energy) / proj.spec.ap_factor).max(0.0);
                            let exit_speed = (2.0 * remaining_energy / proj.spec.mass_kg.max(1.0e-5)).sqrt();
                            proj.position += seg_dir * (t_ex + 0.02);
                            proj.velocity = seg_dir * exit_speed;
                            if exit_speed < 45.0 {
                                proj.alive = false;
                            }
                        } else {
                            proj.position = impact_pos;
                            proj.velocity = Vec3::ZERO;
                            proj.alive = false;
                        }
                    }

                    self.hits.push(BallisticHit {
                        projectile_id: proj.id,
                        owner_id: proj.owner_id,
                        collider_id: col.id,
                        position: impact_pos,
                        normal,
                        impact_speed_mps: impact_speed,
                        impact_energy_j: impact_energy,
                        material: col.material,
                        penetrated,
                        ricocheted,
                        remaining_energy_j: remaining_energy,
                    });
                    continue;
                }
            }

            proj.position += disp;
            proj.velocity = new_vel;
            if proj.position.y < -100.0 {
                proj.alive = false;
            }
        }

        self.projectiles.retain(|p| p.alive);
        &self.hits
    }

    pub fn active_count(&self) -> usize {
        self.projectiles.len()
    }
}

// ============================================================================
// 2. Weapon Mechanics, Attachments & 6-DOF Spring-Damper Recoil
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FireMode {
    Semi,
    Burst3,
    Auto,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeaponAttachments {
    pub optic_zoom: f32,
    pub suppressed: bool,
    pub foregrip: bool,
    pub extended_mag: bool,
    pub muzzle_brake: bool,
}

impl Default for WeaponAttachments {
    fn default() -> Self {
        Self {
            optic_zoom: 1.0,
            suppressed: false,
            foregrip: false,
            extended_mag: false,
            muzzle_brake: false,
        }
    }
}

impl WeaponAttachments {
    pub fn recoil_multiplier(&self) -> f32 {
        let mut m = 1.0;
        if self.foregrip {
            m *= 0.82;
        }
        if self.muzzle_brake {
            m *= 0.84;
        }
        if self.suppressed {
            m *= 0.92;
        }
        m
    }

    pub fn velocity_multiplier(&self) -> f32 {
        if self.suppressed { 1.03 } else { 1.0 }
    }

    pub fn acoustic_radius_multiplier(&self) -> f32 {
        if self.suppressed { 0.32 } else { 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeaponSpec {
    pub name: &'static str,
    pub projectile: ProjectileSpec,
    pub rpm: f32,
    pub mag_capacity: u16,
    pub tactical_reload_s: f32,
    pub empty_reload_s: f32,
    pub ads_time_s: f32,
    pub hip_spread_rad: f32,
    pub ads_spread_rad: f32,
    pub bloom_per_shot_rad: f32,
    pub bloom_recovery_rad_s: f32,
    pub recoil_pitch_rad: f32,
    pub recoil_yaw_rad: f32,
    pub recoil_kick_z_m: f32,
}

impl WeaponSpec {
    pub fn m4a1_carbine() -> Self {
        Self {
            name: "M4A1 SOPMOD",
            projectile: ProjectileSpec::caliber_556_m855a1(),
            rpm: 800.0,
            mag_capacity: 30,
            tactical_reload_s: 1.85,
            empty_reload_s: 2.35,
            ads_time_s: 0.22,
            hip_spread_rad: 0.028,
            ads_spread_rad: 0.0014,
            bloom_per_shot_rad: 0.0045,
            bloom_recovery_rad_s: 0.032,
            recoil_pitch_rad: 0.022,
            recoil_yaw_rad: 0.0085,
            recoil_kick_z_m: 0.038,
        }
    }

    pub fn ak74m_rifle() -> Self {
        Self {
            name: "AK-74M",
            projectile: ProjectileSpec::caliber_762_m80(),
            rpm: 650.0,
            mag_capacity: 30,
            tactical_reload_s: 2.1,
            empty_reload_s: 2.65,
            ads_time_s: 0.25,
            hip_spread_rad: 0.032,
            ads_spread_rad: 0.0018,
            bloom_per_shot_rad: 0.0055,
            bloom_recovery_rad_s: 0.028,
            recoil_pitch_rad: 0.029,
            recoil_yaw_rad: 0.011,
            recoil_kick_z_m: 0.048,
        }
    }

    pub fn m24_sniper() -> Self {
        Self {
            name: "M24A3 .338",
            projectile: ProjectileSpec::caliber_338_lapua(),
            rpm: 42.0,
            mag_capacity: 5,
            tactical_reload_s: 2.8,
            empty_reload_s: 3.4,
            ads_time_s: 0.38,
            hip_spread_rad: 0.055,
            ads_spread_rad: 0.00025,
            bloom_per_shot_rad: 0.012,
            bloom_recovery_rad_s: 0.025,
            recoil_pitch_rad: 0.068,
            recoil_yaw_rad: 0.012,
            recoil_kick_z_m: 0.085,
        }
    }
}

/// 6-DOF critically damped spring-damper recoil model for weapon & camera kick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RecoilSpring {
    /// Angular displacement `[pitch, yaw, roll]` in radians.
    pub rot: [f32; 3],
    pub rot_vel: [f32; 3],
    /// Linear weapon kick `[sway_x, sway_y, kick_z]` in meters.
    pub pos: [f32; 3],
    pub pos_vel: [f32; 3],
    pub stiffness: f32,
    pub damping: f32,
}

impl RecoilSpring {
    pub fn new(stiffness: f32, damping: f32) -> Self {
        Self {
            stiffness,
            damping,
            ..Self::default()
        }
    }

    pub fn apply_impulse(&mut self, pitch: f32, yaw: f32, roll: f32, kick_z: f32) {
        self.rot_vel[0] += pitch * 18.0;
        self.rot_vel[1] += yaw * 18.0;
        self.rot_vel[2] += roll * 14.0;
        self.pos_vel[2] += kick_z * 22.0;
    }

    pub fn step(&mut self, dt_s: f32) {
        let dt = dt_s.clamp(0.0, 0.05);
        let k = if self.stiffness > 0.0 { self.stiffness } else { 140.0 };
        let c = if self.damping > 0.0 { self.damping } else { 20.0 };
        for i in 0..3 {
            let acc_r = -k * self.rot[i] - c * self.rot_vel[i];
            self.rot_vel[i] += acc_r * dt;
            self.rot[i] += self.rot_vel[i] * dt;

            let acc_p = -k * self.pos[i] - c * self.pos_vel[i];
            self.pos_vel[i] += acc_p * dt;
            self.pos[i] += self.pos_vel[i] * dt;
        }
    }
}

/// Stateful player weapon instance with ammo, reload, ADS, bloom, and recoil.
#[derive(Clone, Copy, Debug)]
pub struct WeaponInstance {
    pub spec: WeaponSpec,
    pub attachments: WeaponAttachments,
    pub fire_mode: FireMode,
    pub ammo_in_mag: u16,
    pub reserve_ammo: u16,
    pub fire_cooldown_s: f32,
    pub reload_remaining_s: f32,
    pub ads_blend: f32,
    pub bloom_rad: f32,
    pub shots_fired: u32,
    pub recoil: RecoilSpring,
}

impl WeaponInstance {
    pub fn new(spec: WeaponSpec, attachments: WeaponAttachments) -> Self {
        let cap = if attachments.extended_mag {
            ((spec.mag_capacity as f32) * 1.5).round() as u16
        } else {
            spec.mag_capacity
        };
        Self {
            spec,
            attachments,
            fire_mode: FireMode::Auto,
            ammo_in_mag: cap,
            reserve_ammo: cap * 4,
            fire_cooldown_s: 0.0,
            reload_remaining_s: 0.0,
            ads_blend: 0.0,
            bloom_rad: 0.0,
            shots_fired: 0,
            recoil: RecoilSpring::new(150.0, 21.0),
        }
    }

    pub fn effective_mag_capacity(&self) -> u16 {
        if self.attachments.extended_mag {
            ((self.spec.mag_capacity as f32) * 1.5).round() as u16
        } else {
            self.spec.mag_capacity
        }
    }

    pub fn effective_spread_rad(&self) -> f32 {
        let base = self.spec.hip_spread_rad
            + (self.spec.ads_spread_rad - self.spec.hip_spread_rad) * self.ads_blend.clamp(0.0, 1.0);
        base + self.bloom_rad
    }

    pub fn step(&mut self, dt_s: f32, aiming_down_sights: bool) {
        let dt = dt_s.clamp(0.0, 0.1);
        self.fire_cooldown_s = (self.fire_cooldown_s - dt).max(0.0);
        if self.reload_remaining_s > 0.0 {
            self.reload_remaining_s = (self.reload_remaining_s - dt).max(0.0);
            if self.reload_remaining_s == 0.0 {
                let cap = self.effective_mag_capacity();
                let need = cap.saturating_sub(self.ammo_in_mag);
                let load = need.min(self.reserve_ammo);
                self.ammo_in_mag += load;
                self.reserve_ammo -= load;
            }
        }
        let target_ads = if aiming_down_sights && self.reload_remaining_s <= 0.0 { 1.0 } else { 0.0 };
        let ads_rate = 1.0 / self.spec.ads_time_s.max(0.05);
        if self.ads_blend < target_ads {
            self.ads_blend = (self.ads_blend + ads_rate * dt).min(target_ads);
        } else {
            self.ads_blend = (self.ads_blend - ads_rate * dt).max(target_ads);
        }
        self.bloom_rad = (self.bloom_rad - self.spec.bloom_recovery_rad_s * dt).max(0.0);
        self.recoil.step(dt);
    }

    pub fn start_reload(&mut self) -> bool {
        let cap = self.effective_mag_capacity();
        if self.reload_remaining_s > 0.0 || self.ammo_in_mag >= cap || self.reserve_ammo == 0 {
            return false;
        }
        self.reload_remaining_s = if self.ammo_in_mag == 0 {
            self.spec.empty_reload_s
        } else {
            self.spec.tactical_reload_s
        };
        true
    }

    /// Attempt to fire one round into `sim`. Returns spawned projectile ID on success.
    pub fn try_fire(
        &mut self,
        owner_id: u32,
        muzzle_pos: Vec3,
        aim_dir: Vec3,
        sim: &mut BallisticSim,
    ) -> Option<u64> {
        if self.reload_remaining_s > 0.0 || self.fire_cooldown_s > 0.0 || self.ammo_in_mag == 0 {
            return None;
        }
        self.ammo_in_mag -= 1;
        self.shots_fired += 1;
        self.fire_cooldown_s = 60.0 / self.spec.rpm.max(1.0);

        // Apply deterministic recoil kick + bloom.
        let r_mult = self.attachments.recoil_multiplier() * (1.0 - 0.25 * self.ads_blend);
        let yaw_sign = if self.shots_fired.is_multiple_of(2) { 1.0 } else { -1.0 };
        let pitch_kick = self.spec.recoil_pitch_rad * r_mult;
        let yaw_kick = self.spec.recoil_yaw_rad * r_mult * yaw_sign;
        self.recoil.apply_impulse(
            pitch_kick,
            yaw_kick,
            yaw_sign * 0.008 * r_mult,
            self.spec.recoil_kick_z_m * r_mult,
        );

        let spread = self.effective_spread_rad();
        // Deterministic pseudo-random cone perturbation based on shot index.
        let h = self.shots_fired.wrapping_mul(0x9E37_79B9);
        let angle = ((h & 0xFFFF) as f32 / 65535.0) * std::f32::consts::TAU;
        let radius = (((h >> 16) & 0xFFFF) as f32 / 65535.0) * spread;
        let fwd = aim_dir.normalize_or_zero();
        let fwd = if fwd.length_squared() < 1.0e-6 { Vec3::NEG_Z } else { fwd };
        let right = fwd.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(fwd).normalize_or_zero();
        let shot_dir = (fwd
            + right * (angle.cos() * radius + self.recoil.rot[1])
            + up * (angle.sin() * radius + self.recoil.rot[0]))
            .normalize_or_zero();

        self.bloom_rad = (self.bloom_rad + self.spec.bloom_per_shot_rad).min(0.08);
        let id = sim.spawn_projectile(
            owner_id,
            self.spec.projectile,
            muzzle_pos,
            shot_dir,
            self.attachments.velocity_multiplier(),
        );
        Some(id)
    }
}

// ============================================================================
// 3. Anatomical Hitboxes & Server-Side Lag-Compensated Hit Registration
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitZone {
    Head,
    Thorax,
    Abdomen,
    LeftArm,
    RightArm,
    LeftLeg,
    RightLeg,
}

impl HitZone {
    pub fn damage_multiplier(self) -> f32 {
        match self {
            Self::Head => 2.5,
            Self::Thorax => 1.0,
            Self::Abdomen => 0.9,
            Self::LeftArm | Self::RightArm | Self::LeftLeg | Self::RightLeg => 0.65,
        }
    }

    pub fn covered_by_vest(self) -> bool {
        matches!(self, Self::Thorax | Self::Abdomen)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct HitboxCapsule {
    pub a: Vec3,
    pub b: Vec3,
    pub radius: f32,
    pub zone: HitZone,
}

/// 7-zone humanoid anatomical hitbox rig.
#[derive(Clone, Debug)]
pub struct HitboxRig {
    pub capsules: [HitboxCapsule; 7],
}

impl HitboxRig {
    /// Construct a standard 1.80m humanoid rig positioned at `feet_pos`, facing `yaw_rad`, with `crouch` in `[0, 1]`.
    pub fn humanoid(feet_pos: Vec3, yaw_rad: f32, crouch: f32) -> Self {
        let c = crouch.clamp(0.0, 1.0);
        let h_scale = 1.0 - 0.32 * c;
        let (sin_y, cos_y) = yaw_rad.sin_cos();
        let xform = |local: Vec3| -> Vec3 {
            let scaled = Vec3::new(local.x, local.y * h_scale, local.z);
            let rx = scaled.x * cos_y + scaled.z * sin_y;
            let rz = -scaled.x * sin_y + scaled.z * cos_y;
            feet_pos + Vec3::new(rx, scaled.y, rz)
        };
        Self {
            capsules: [
                HitboxCapsule { a: xform(Vec3::new(0.0, 1.56, 0.0)), b: xform(Vec3::new(0.0, 1.72, 0.0)), radius: 0.125, zone: HitZone::Head },
                HitboxCapsule { a: xform(Vec3::new(0.0, 1.15, 0.0)), b: xform(Vec3::new(0.0, 1.48, 0.0)), radius: 0.21, zone: HitZone::Thorax },
                HitboxCapsule { a: xform(Vec3::new(0.0, 0.88, 0.0)), b: xform(Vec3::new(0.0, 1.12, 0.0)), radius: 0.19, zone: HitZone::Abdomen },
                HitboxCapsule { a: xform(Vec3::new(-0.28, 1.02, 0.0)), b: xform(Vec3::new(-0.28, 1.44, 0.0)), radius: 0.09, zone: HitZone::LeftArm },
                HitboxCapsule { a: xform(Vec3::new(0.28, 1.02, 0.0)), b: xform(Vec3::new(0.28, 1.44, 0.0)), radius: 0.09, zone: HitZone::RightArm },
                HitboxCapsule { a: xform(Vec3::new(-0.12, 0.08, 0.0)), b: xform(Vec3::new(-0.12, 0.84, 0.0)), radius: 0.10, zone: HitZone::LeftLeg },
                HitboxCapsule { a: xform(Vec3::new(0.12, 0.08, 0.0)), b: xform(Vec3::new(0.12, 0.84, 0.0)), radius: 0.10, zone: HitZone::RightLeg },
            ],
        }
    }

    /// Ray-capsule intersection across all 7 anatomical zones; returns closest `(t, HitZone)`.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<(f32, HitZone)> {
        let d = dir.normalize_or_zero();
        if d.length_squared() < 1.0e-6 {
            return None;
        }
        let mut best: Option<(f32, HitZone)> = None;
        for cap in &self.capsules {
            if let Some(t) = ray_capsule_hit(origin, d, cap.a, cap.b, cap.radius, max_dist) {
                if best.is_none_or(|b| t < b.0) {
                    best = Some((t, cap.zone));
                }
            }
        }
        best
    }
}

fn ray_capsule_hit(
    ro: Vec3,
    rd: Vec3,
    pa: Vec3,
    pb: Vec3,
    radius: f32,
    max_t: f32,
) -> Option<f32> {
    let ba = pb - pa;
    let oa = ro - pa;
    let baba = ba.dot(ba).max(1.0e-6);
    let bard = ba.dot(rd);
    let baoa = ba.dot(oa);
    let rdoa = rd.dot(oa);
    let oaoa = oa.dot(oa);

    let a = baba - bard * bard;
    let b = baba * rdoa - baoa * bard;
    let c = baba * oaoa - baoa * baoa - radius * radius * baba;
    let h = b * b - a * c;
    if h >= 0.0 && a.abs() > 1.0e-6 {
        let t = (-b - h.sqrt()) / a;
        let y = baoa + t * bard;
        if y > 0.0 && y < baba {
            if t >= 0.0 && t <= max_t {
                return Some(t);
            }
        } else {
            let oc = if y <= 0.0 { oa } else { ro - pb };
            let b2 = rd.dot(oc);
            let c2 = oc.dot(oc) - radius * radius;
            let h2 = b2 * b2 - c2;
            if h2 >= 0.0 {
                let t2 = -b2 - h2.sqrt();
                if t2 >= 0.0 && t2 <= max_t {
                    return Some(t2);
                }
            }
        }
    }
    None
}

/// Snapshot of a single player's pose for lag-compensated hit-reg rewind.
#[derive(Clone, Copy, Debug)]
pub struct PlayerSnapshot {
    pub player_id: u32,
    pub position: Vec3,
    pub yaw_rad: f32,
    pub crouch: f32,
    pub alive: bool,
}

#[derive(Clone, Debug)]
struct TimelineTick {
    time_s: f32,
    players: Vec<PlayerSnapshot>,
}

/// Verified server-side lag-compensated hit result.
#[derive(Clone, Copy, Debug)]
pub struct LagCompHit {
    pub victim_id: u32,
    pub zone: HitZone,
    pub distance_m: f32,
    pub hit_position: Vec3,
    pub rewound_time_s: f32,
}

/// 64-player server-side lag-compensation ring buffer with pose interpolation.
#[derive(Clone, Debug)]
pub struct HitRegTimeline {
    max_ticks: usize,
    ticks: VecDeque<TimelineTick>,
}

impl HitRegTimeline {
    pub fn new(max_ticks: usize) -> Self {
        Self {
            max_ticks: max_ticks.max(4),
            ticks: VecDeque::with_capacity(max_ticks.max(4)),
        }
    }

    pub fn record_tick(&mut self, time_s: f32, players: &[PlayerSnapshot]) {
        if self.ticks.len() >= self.max_ticks {
            self.ticks.pop_front();
        }
        self.ticks.push_back(TimelineTick {
            time_s,
            players: players.to_vec(),
        });
    }

    /// Rewind world poses to `target_time_s` via linear interpolation between bracketing ticks.
    pub fn sample_rewound(&self, target_time_s: f32) -> Vec<PlayerSnapshot> {
        if self.ticks.is_empty() {
            return Vec::new();
        }
        if target_time_s <= self.ticks.front().unwrap().time_s {
            return self.ticks.front().unwrap().players.clone();
        }
        if target_time_s >= self.ticks.back().unwrap().time_s {
            return self.ticks.back().unwrap().players.clone();
        }
        for i in 0..self.ticks.len() - 1 {
            let a = &self.ticks[i];
            let b = &self.ticks[i + 1];
            if target_time_s >= a.time_s && target_time_s <= b.time_s {
                let alpha = ((target_time_s - a.time_s) / (b.time_s - a.time_s).max(1.0e-5)).clamp(0.0, 1.0);
                let mut out = Vec::with_capacity(a.players.len());
                for pa in &a.players {
                    if let Some(pb) = b.players.iter().find(|p| p.player_id == pa.player_id) {
                        out.push(PlayerSnapshot {
                            player_id: pa.player_id,
                            position: pa.position.lerp(pb.position, alpha),
                            yaw_rad: pa.yaw_rad + (pb.yaw_rad - pa.yaw_rad) * alpha,
                            crouch: pa.crouch + (pb.crouch - pa.crouch) * alpha,
                            alive: pa.alive && pb.alive,
                        });
                    } else {
                        out.push(*pa);
                    }
                }
                return out;
            }
        }
        self.ticks.back().unwrap().players.clone()
    }

    /// Rewind all players by half-RTT (`shot_time_s - 0.5 * rtt_s`) and validate a shot ray.
    pub fn validate_shot_rewound(
        &self,
        shooter_id: u32,
        shot_time_s: f32,
        rtt_s: f32,
        ray_origin: Vec3,
        ray_dir: Vec3,
        max_dist: f32,
    ) -> Option<LagCompHit> {
        let rewind_t = (shot_time_s - 0.5 * rtt_s.clamp(0.0, 0.35)).max(0.0);
        let dir = ray_dir.normalize_or_zero();
        let rewound = self.sample_rewound(rewind_t);
        let mut best: Option<LagCompHit> = None;

        for p in &rewound {
            if !p.alive || p.player_id == shooter_id {
                continue;
            }
            let rig = HitboxRig::humanoid(p.position, p.yaw_rad, p.crouch);
            if let Some((dist, zone)) = rig.raycast(ray_origin, dir, max_dist) {
                if best.is_none_or(|b| dist < b.distance_m) {
                    best = Some(LagCompHit {
                        victim_id: p.player_id,
                        zone,
                        distance_m: dist,
                        hit_position: ray_origin + dir * dist,
                        rewound_time_s: rewind_t,
                    });
                }
            }
        }
        best
    }
}

// ============================================================================
// 4. Tactical Squad AI (Cover, Suppression, Flanking, Grenade Evasion)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SquadOrder {
    Advance,
    HoldCover,
    Suppress,
    FlankLeft,
    FlankRight,
    EvadeGrenade,
}

#[derive(Clone, Copy, Debug)]
pub struct CoverNode {
    pub id: u32,
    pub position: Vec3,
    /// Outward normal facing toward incoming fire.
    pub cover_normal: Vec3,
    pub is_high_cover: bool,
    pub occupied_by: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SuppressionState {
    /// Suppression meter in `[0.0, 1.0]`. Above `0.55` agent is pinned.
    pub level: f32,
    pub decay_per_s: f32,
    pub last_threat_dir: Vec3,
}

impl SuppressionState {
    pub fn is_pinned(&self) -> bool {
        self.level >= 0.55
    }

    pub fn add_whiz(&mut self, proximity_m: f32, threat_dir: Vec3) {
        let strength = (1.0 - (proximity_m / 4.0).clamp(0.0, 1.0)) * 0.45;
        self.level = (self.level + strength).clamp(0.0, 1.0);
        self.last_threat_dir = threat_dir.normalize_or_zero();
    }

    pub fn step(&mut self, dt_s: f32) {
        let rate = if self.decay_per_s > 0.0 { self.decay_per_s } else { 0.22 };
        self.level = (self.level - rate * dt_s.max(0.0)).max(0.0);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TacticalAgent {
    pub id: u32,
    pub position: Vec3,
    pub velocity: Vec3,
    pub yaw_rad: f32,
    pub hp: f32,
    pub crouch: f32,
    pub order: SquadOrder,
    pub target_cover_id: Option<u32>,
    pub suppression: SuppressionState,
    pub evade_target: Option<Vec3>,
}

impl UnifiedAiAgent for TacticalAgent {
    fn agent_id(&self) -> u32 {
        self.id
    }

    fn position(&self) -> Vec3 {
        self.position
    }

    fn forward(&self) -> Vec3 {
        Vec3::new(self.yaw_rad.sin(), 0.0, self.yaw_rad.cos())
    }

    fn write_blackboard(&self, bb: &mut Blackboard) {
        bb.floats.insert("hp".into(), self.hp);
        bb.floats.insert("suppression".into(), self.suppression.level);
        bb.bools.insert("pinned".into(), self.suppression.is_pinned());
        bb.bools
            .insert("has_grenade_alert".into(), self.evade_target.is_some());
    }

    fn apply_decision(&mut self, action: &str, _bb: &Blackboard) {
        match action {
            "evade_grenade" => {
                self.order = SquadOrder::EvadeGrenade;
                self.crouch = 0.0;
            }
            "hold_cover" => {
                self.order = SquadOrder::HoldCover;
                self.crouch = 1.0;
            }
            "suppress" => {
                self.order = SquadOrder::Suppress;
                self.crouch = 0.4;
            }
            "flank_left" => {
                self.order = SquadOrder::FlankLeft;
                self.crouch = 0.2;
            }
            "flank_right" => {
                self.order = SquadOrder::FlankRight;
                self.crouch = 0.2;
            }
            _ => {
                self.order = SquadOrder::Advance;
                self.crouch = 0.1;
            }
        }
    }
}

/// Tactical squad coordinator managing cover scoring, suppression, flanking, and grenade evasion.
#[derive(Clone, Debug, Default)]
pub struct TacticalSquadAi {
    pub agents: Vec<TacticalAgent>,
    pub cover_nodes: Vec<CoverNode>,
    pub threat_position: Vec3,
}

impl TacticalSquadAi {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_cover(&mut self, id: u32, position: Vec3, cover_normal: Vec3, is_high_cover: bool) {
        self.cover_nodes.push(CoverNode {
            id,
            position,
            cover_normal: cover_normal.normalize_or_zero(),
            is_high_cover,
            occupied_by: None,
        });
    }

    pub fn spawn_agent(&mut self, id: u32, position: Vec3) {
        self.agents.push(TacticalAgent {
            id,
            position,
            velocity: Vec3::ZERO,
            yaw_rad: 0.0,
            hp: 100.0,
            crouch: 0.0,
            order: SquadOrder::Advance,
            target_cover_id: None,
            suppression: SuppressionState {
                level: 0.0,
                decay_per_s: 0.20,
                last_threat_dir: Vec3::NEG_Z,
            },
            evade_target: None,
        });
    }

    /// Apply bullet-whiz suppression to any squad agent within `4.0 m` of a passing projectile segment.
    pub fn apply_bullet_whiz(&mut self, seg_start: Vec3, seg_end: Vec3) {
        let seg = seg_end - seg_start;
        let len_sq = seg.length_squared();
        if len_sq < 1.0e-6 {
            return;
        }
        let dir = seg / len_sq.sqrt();
        for agent in &mut self.agents {
            let head = agent.position + Vec3::new(0.0, 1.5, 0.0);
            let t = ((head - seg_start).dot(seg) / len_sq).clamp(0.0, 1.0);
            let closest = seg_start + seg * t;
            let dist = head.distance(closest);
            if dist < 4.0 {
                agent.suppression.add_whiz(dist, -dir);
            }
        }
    }

    /// Alert squad to an incoming grenade; agents within `7.5 m` immediately switch to `EvadeGrenade`.
    pub fn notify_grenade(&mut self, grenade_pos: Vec3, danger_radius_m: f32) {
        let r = danger_radius_m.max(2.0);
        for agent in &mut self.agents {
            let delta = agent.position - grenade_pos;
            let dist = delta.length();
            if dist < r {
                let away = if dist > 1.0e-4 {
                    Vec3::new(delta.x, 0.0, delta.z).normalize_or_zero()
                } else {
                    Vec3::X
                };
                agent.order = SquadOrder::EvadeGrenade;
                agent.evade_target = Some(grenade_pos + away * (r + 3.0));
            }
        }
    }

    /// Score cover nodes and advance tactical squad movement & roles.
    pub fn step(&mut self, dt_s: f32, threat_pos: Vec3) {
        let dt = dt_s.clamp(0.0, 0.1);
        self.threat_position = threat_pos;

        for c in &mut self.cover_nodes {
            c.occupied_by = None;
        }

        let agent_count = self.agents.len();
        for i in 0..agent_count {
            self.agents[i].suppression.step(dt);
            let pos = self.agents[i].position;
            let to_threat = threat_pos - pos;
            let threat_dir = Vec3::new(to_threat.x, 0.0, to_threat.z).normalize_or_zero();
            self.agents[i].yaw_rad = threat_dir.x.atan2(threat_dir.z);

            // Grenade evasion overrides all other orders until clear.
            if self.agents[i].order == SquadOrder::EvadeGrenade {
                if let Some(evade_pt) = self.agents[i].evade_target {
                    let delta = evade_pt - pos;
                    if delta.length() > 0.6 {
                        let vel = delta.normalize_or_zero() * 6.2;
                        self.agents[i].velocity = vel;
                        self.agents[i].position += vel * dt;
                        self.agents[i].crouch = 0.0;
                        continue;
                    } else {
                        self.agents[i].evade_target = None;
                        self.agents[i].order = SquadOrder::HoldCover;
                    }
                }
            }

            // Pick highest-scoring unoccupied cover node.
            let mut best_cover: Option<(usize, f32)> = None;
            for (ci, node) in self.cover_nodes.iter().enumerate() {
                if node.occupied_by.is_some() {
                    continue;
                }
                let node_to_threat = (threat_pos - node.position).normalize_or_zero();
                let protection = node.cover_normal.dot(node_to_threat).clamp(-1.0, 1.0);
                if protection < 0.25 {
                    continue;
                }
                let dist = node.position.distance(pos);
                let high_bonus = if node.is_high_cover { 0.35 } else { 0.0 };
                let score = protection * 2.5 + high_bonus - dist * 0.08;
                if best_cover.is_none_or(|b| score > b.1) {
                    best_cover = Some((ci, score));
                }
            }

            if self.agents[i].suppression.is_pinned() {
                self.agents[i].order = SquadOrder::HoldCover;
                self.agents[i].crouch = 1.0;
            } else if i % 3 == 0 {
                self.agents[i].order = SquadOrder::Suppress;
                self.agents[i].crouch = 0.4;
            } else if i % 3 == 1 {
                self.agents[i].order = SquadOrder::FlankLeft;
                self.agents[i].crouch = 0.2;
            } else {
                self.agents[i].order = SquadOrder::FlankRight;
                self.agents[i].crouch = 0.2;
            }

            let target_pos = if let Some((ci, _)) = best_cover {
                self.cover_nodes[ci].occupied_by = Some(self.agents[i].id);
                self.agents[i].target_cover_id = Some(self.cover_nodes[ci].id);
                self.cover_nodes[ci].position
            } else {
                // Flanking vector perpendicular to threat direction.
                let right = Vec3::new(threat_dir.z, 0.0, -threat_dir.x);
                match self.agents[i].order {
                    SquadOrder::FlankLeft => pos - right * 4.0 + threat_dir * 2.0,
                    SquadOrder::FlankRight => pos + right * 4.0 + threat_dir * 2.0,
                    _ => pos,
                }
            };

            let move_delta = target_pos - pos;
            let dist = move_delta.length();
            if dist > 0.25 {
                let speed = if self.agents[i].suppression.is_pinned() { 2.4 } else { 4.6 };
                let vel = (move_delta / dist) * speed;
                self.agents[i].velocity = vel;
                self.agents[i].position += vel * dt;
            } else {
                self.agents[i].velocity = Vec3::ZERO;
            }
        }
    }

    /// Default tactical squad Utility AI selector balancing cover survival, suppression, and flanking.
    pub fn default_utility_brain() -> UtilitySelector {
        UtilitySelector::new(vec![
            UtilityAction::new(
                "evade_grenade",
                3.0,
                vec![Consideration::new("has_grenade_alert", 0.0, 1.0, ResponseCurve::Step(0.5), false)],
            ),
            UtilityAction::new(
                "hold_cover",
                2.2,
                vec![Consideration::new("suppression", 0.35, 0.9, ResponseCurve::Linear, false)],
            ),
            UtilityAction::new(
                "hold_cover",
                3.0,
                vec![Consideration::new("hp", 0.0, 45.0, ResponseCurve::Linear, true)],
            ),
            UtilityAction::new(
                "suppress",
                1.4,
                vec![
                    Consideration::new("has_suppressor", 0.0, 1.0, ResponseCurve::Step(0.5), true),
                    Consideration::new("suppression", 0.0, 0.6, ResponseCurve::Linear, true),
                ],
            ),
            UtilityAction::new(
                "flank_left",
                1.35,
                vec![
                    Consideration::new("flank_left_score", 0.0, 1.0, ResponseCurve::Linear, false),
                    Consideration::new("suppression", 0.0, 0.55, ResponseCurve::Linear, true),
                ],
            ),
            UtilityAction::new(
                "flank_right",
                1.35,
                vec![
                    Consideration::new("flank_right_score", 0.0, 1.0, ResponseCurve::Linear, false),
                    Consideration::new("suppression", 0.0, 0.55, ResponseCurve::Linear, true),
                ],
            ),
            UtilityAction::new("advance", 0.4, vec![]),
        ])
    }

    /// Unified tactical step using dynamic Utility AI role scoring (no rigid `i % 3`)
    /// and optional 3D [`NavMesh3D`] pathing.
    pub fn step_with_nav(
        &mut self,
        dt_s: f32,
        threat_pos: Vec3,
        nav: Option<&NavMesh3D>,
        utility: Option<&UtilitySelector>,
    ) {
        let dt = dt_s.clamp(0.0, 0.1);
        self.threat_position = threat_pos;

        for c in &mut self.cover_nodes {
            c.occupied_by = None;
        }

        let mut brain = utility
            .cloned()
            .unwrap_or_else(Self::default_utility_brain);
        let mut suppressor_assigned = false;
        let mut left_flankers = 0usize;
        let mut right_flankers = 0usize;

        let agent_count = self.agents.len();
        for i in 0..agent_count {
            self.agents[i].suppression.step(dt);
            let pos = self.agents[i].position;
            let to_threat = threat_pos - pos;
            let threat_dir = Vec3::new(to_threat.x, 0.0, to_threat.z).normalize_or_zero();
            self.agents[i].yaw_rad = threat_dir.x.atan2(threat_dir.z);

            if self.agents[i].order == SquadOrder::EvadeGrenade {
                if let Some(evade_pt) = self.agents[i].evade_target {
                    let delta = evade_pt - pos;
                    if delta.length() > 0.6 {
                        let vel = delta.normalize_or_zero() * 6.2;
                        self.agents[i].velocity = vel;
                        self.agents[i].position += vel * dt;
                        self.agents[i].crouch = 0.0;
                        continue;
                    } else {
                        self.agents[i].evade_target = None;
                    }
                }
            }

            let mut best_cover: Option<(usize, f32)> = None;
            for (ci, node) in self.cover_nodes.iter().enumerate() {
                if node.occupied_by.is_some() {
                    continue;
                }
                let node_to_threat = (threat_pos - node.position).normalize_or_zero();
                let protection = node.cover_normal.dot(node_to_threat).clamp(-1.0, 1.0);
                if protection < 0.25 {
                    continue;
                }
                let dist = node.position.distance(pos);
                let high_bonus = if node.is_high_cover { 0.35 } else { 0.0 };
                let score = protection * 2.5 + high_bonus - dist * 0.08;
                if best_cover.is_none_or(|b| score > b.1) {
                    best_cover = Some((ci, score));
                }
            }

            let right = Vec3::new(threat_dir.z, 0.0, -threat_dir.x);
            let left_goal = pos - right * 4.0 + threat_dir * 2.0;
            let right_goal = pos + right * 4.0 + threat_dir * 2.0;
            let left_nav_ok = nav.is_none_or(|n| {
                n.find_path(pos, left_goal, Vec3::new(2.0, 2.5, 2.0)).is_some()
            });
            let right_nav_ok = nav.is_none_or(|n| {
                n.find_path(pos, right_goal, Vec3::new(2.0, 2.5, 2.0)).is_some()
            });

            let mut bb = Blackboard::default();
            self.agents[i].write_blackboard(&mut bb);
            bb.bools.insert("has_suppressor".into(), suppressor_assigned);
            bb.floats.insert(
                "flank_left_score".into(),
                if left_nav_ok {
                    (1.0 - (left_flankers as f32) * 0.35).max(0.2)
                } else {
                    0.0
                },
            );
            bb.floats.insert(
                "flank_right_score".into(),
                if right_nav_ok {
                    (1.0 - (right_flankers as f32) * 0.35).max(0.2)
                } else {
                    0.0
                },
            );

            if let Some(action) = brain.select(&bb) {
                self.agents[i].apply_decision(&action, &bb);
            }
            match self.agents[i].order {
                SquadOrder::Suppress => suppressor_assigned = true,
                SquadOrder::FlankLeft => left_flankers += 1,
                SquadOrder::FlankRight => right_flankers += 1,
                _ => {}
            }

            let goal_pos = if let Some((ci, _)) = best_cover {
                self.cover_nodes[ci].occupied_by = Some(self.agents[i].id);
                self.agents[i].target_cover_id = Some(self.cover_nodes[ci].id);
                self.cover_nodes[ci].position
            } else {
                match self.agents[i].order {
                    SquadOrder::FlankLeft => left_goal,
                    SquadOrder::FlankRight => right_goal,
                    SquadOrder::Advance => threat_pos,
                    _ => pos,
                }
            };

            let steer_target = if let Some(nav3d) = nav {
                if let Some(path) = nav3d.find_path(pos, goal_pos, Vec3::new(2.0, 2.5, 2.0)) {
                    path.waypoints
                        .iter()
                        .copied()
                        .find(|&wp| pos.distance(wp) > 0.35)
                        .unwrap_or(goal_pos)
                } else {
                    goal_pos
                }
            } else {
                goal_pos
            };

            let move_delta = steer_target - pos;
            let dist = move_delta.length();
            if dist > 0.25 {
                let speed = if self.agents[i].suppression.is_pinned() {
                    2.4
                } else {
                    4.6
                };
                let vel = (move_delta / dist) * speed;
                self.agents[i].velocity = vel;
                self.agents[i].position += vel * dt;
            } else {
                self.agents[i].velocity = Vec3::ZERO;
            }
        }
    }

    /// Synchronize tactical squad agent positions, suppression, and orders into
    /// a [`HumanAutonomySystem`] so lifelike physiology/pose drivers match squad AI.
    pub fn bridge_to_human_autonomy(&self, humans: &mut HumanAutonomySystem) {
        for ta in &self.agents {
            if let Some(ha) = humans.agents.iter_mut().find(|h| h.id == ta.id) {
                ha.position = ta.position;
                ha.velocity = ta.velocity;
                ha.facing_yaw_rad = ta.yaw_rad;
                ha.physiology.health = ta.hp;
                ha.physiology.suppression = ha.physiology.suppression.max(ta.suppression.level);
                ha.behavior = match ta.order {
                    SquadOrder::HoldCover => HumanBehaviorState::TakingCover,
                    SquadOrder::Suppress => HumanBehaviorState::EngagingTarget,
                    SquadOrder::FlankLeft | SquadOrder::FlankRight => {
                        HumanBehaviorState::BoundingOverwatch
                    }
                    SquadOrder::EvadeGrenade => HumanBehaviorState::TakingCover,
                    SquadOrder::Advance => HumanBehaviorState::EngagingTarget,
                };
            }
        }
    }
}

// ============================================================================
// 5. Unified Tactical Sandbox (for MCP Tools & AAA Benchmarks)
// ============================================================================

#[derive(Clone, Debug)]
pub struct TacticalSandbox {
    pub ballistics: BallisticSim,
    pub timeline: HitRegTimeline,
    pub squad: TacticalSquadAi,
    pub player_weapon: WeaponInstance,
    pub player_armor: ArmorPlate,
    pub time_s: f32,
}

impl Default for TacticalSandbox {
    fn default() -> Self {
        let mut squad = TacticalSquadAi::new();
        squad.add_cover(1, Vec3::new(-4.0, 0.0, -8.0), Vec3::Z, false);
        squad.add_cover(2, Vec3::new(4.0, 0.0, -8.0), Vec3::Z, true);
        squad.add_cover(3, Vec3::new(0.0, 0.0, -12.0), Vec3::Z, true);
        squad.spawn_agent(101, Vec3::new(-3.5, 0.0, -10.0));
        squad.spawn_agent(102, Vec3::new(3.5, 0.0, -10.0));
        squad.spawn_agent(103, Vec3::new(0.0, 0.0, -14.0));

        let mut ballistics = BallisticSim::new();
        ballistics.add_collider(BallisticCollider {
            id: 1,
            min: Vec3::new(-5.0, 0.0, -7.2),
            max: Vec3::new(-3.0, 1.2, -6.9),
            material: SurfaceMaterial::Concrete,
        });
        ballistics.add_collider(BallisticCollider {
            id: 2,
            min: Vec3::new(3.0, 0.0, -7.2),
            max: Vec3::new(5.0, 2.0, -7.05),
            material: SurfaceMaterial::Wood,
        });

        Self {
            ballistics,
            timeline: HitRegTimeline::new(64),
            squad,
            player_weapon: WeaponInstance::new(
                WeaponSpec::m4a1_carbine(),
                WeaponAttachments {
                    optic_zoom: 2.0,
                    foregrip: true,
                    ..WeaponAttachments::default()
                },
            ),
            player_armor: ArmorPlate::nij_iv(),
            time_s: 0.0,
        }
    }
}

impl TacticalSandbox {
    pub fn step(&mut self, dt_s: f32, wind: &WindField3D, player_pos: Vec3, ads: bool) {
        self.time_s += dt_s.max(0.0);
        self.player_weapon.step(dt_s, ads);
        self.ballistics.step(dt_s, self.time_s, wind);

        // Apply bullet whiz to tactical squad from active projectiles.
        let segs: Vec<(Vec3, Vec3)> = self
            .ballistics
            .projectiles
            .iter()
            .map(|p| (p.prev_position, p.position))
            .collect();
        for (a, b) in segs {
            self.squad.apply_bullet_whiz(a, b);
        }

        self.squad.step(dt_s, player_pos);

        // Record squad poses into lag-comp timeline.
        let snaps: Vec<PlayerSnapshot> = self
            .squad
            .agents
            .iter()
            .map(|a| PlayerSnapshot {
                player_id: a.id,
                position: a.position,
                yaw_rad: a.yaw_rad,
                crouch: a.crouch,
                alive: a.hp > 0.0,
            })
            .collect();
        self.timeline.record_tick(self.time_s, &snaps);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ballistic_drop_drag_and_wind_drift_match_physics() {
        let mut sim = BallisticSim::new();
        let wind = WindField3D {
            direction_xz: [1.0, 0.0],
            speed: 12.0,
            gust_strength: 0.0,
            turbulence_freq: 0.05,
        };
        sim.spawn_projectile(1, ProjectileSpec::caliber_556_m855a1(), Vec3::new(0.0, 2.0, 0.0), Vec3::NEG_Z, 1.0);
        for i in 0..60 {
            sim.step(1.0 / 60.0, i as f32 / 60.0, &wind);
        }
        let p = sim.projectiles[0];
        assert!(p.position.z < -400.0, "5.56 round should travel >400m in 1s: z={}", p.position.z);
        assert!(p.position.y < 0.0, "gravity should drop round below 2.0m start: y={}", p.position.y);
        assert!(p.position.x > 0.5, "12 m/s crosswind + spin drift should push round +X: x={}", p.position.x);
        assert!(p.velocity.length() < ProjectileSpec::caliber_556_m855a1().muzzle_velocity_mps, "aerodynamic drag must slow projectile");
    }

    #[test]
    fn terminal_ballistics_penetrates_wood_and_stops_in_thick_steel() {
        let mut sim = BallisticSim::new();
        // 5cm wood plank at z = -5
        sim.add_collider(BallisticCollider {
            id: 1,
            min: Vec3::new(-2.0, 0.0, -5.05),
            max: Vec3::new(2.0, 3.0, -5.00),
            material: SurfaceMaterial::Wood,
        });
        // 8cm thick steel plate at z = -10
        sim.add_collider(BallisticCollider {
            id: 2,
            min: Vec3::new(-2.0, 0.0, -10.08),
            max: Vec3::new(2.0, 3.0, -10.00),
            material: SurfaceMaterial::SteelPlate,
        });
        let wind = WindField3D::default();
        sim.spawn_projectile(1, ProjectileSpec::caliber_762_m80(), Vec3::new(0.0, 1.5, 0.0), Vec3::NEG_Z, 1.0);

        let mut saw_wood_pen = false;
        let mut saw_steel_stop = false;
        for i in 0..30 {
            for hit in sim.step(0.005, i as f32 * 0.005, &wind) {
                if hit.collider_id == 1 && hit.penetrated {
                    saw_wood_pen = true;
                }
                if hit.collider_id == 2 && !hit.penetrated {
                    saw_steel_stop = true;
                }
            }
        }
        assert!(saw_wood_pen, "7.62 NATO must penetrate 5cm wood plank");
        assert!(saw_steel_stop, "8cm steel plate must stop remaining 7.62 NATO energy");
    }

    #[test]
    fn grazing_angle_causes_ricochet_on_steel() {
        let mut sim = BallisticSim::new();
        sim.add_collider(BallisticCollider {
            id: 7,
            min: Vec3::new(-10.0, -1.0, -10.0),
            max: Vec3::new(10.0, 0.0, 10.0),
            material: SurfaceMaterial::SteelPlate,
        });
        let wind = WindField3D::default();
        // Shoot at a 10-degree grazing downward angle onto horizontal steel floor.
        let dir = Vec3::new(0.0, -(10.0_f32.to_radians().sin()), -(10.0_f32.to_radians().cos()));
        sim.spawn_projectile(1, ProjectileSpec::caliber_556_m855a1(), Vec3::new(0.0, 0.3, 0.0), dir, 1.0);
        let mut ricocheted = false;
        for i in 0..20 {
            for hit in sim.step(0.004, i as f32 * 0.004, &wind) {
                if hit.ricocheted {
                    ricocheted = true;
                }
            }
        }
        assert!(ricocheted, "10-degree grazing hit on steel must ricochet");
        assert_eq!(sim.active_count(), 1);
        assert!(sim.projectiles[0].velocity.y > 0.0, "ricocheted round must deflect upward");
    }

    #[test]
    fn armor_plate_stops_first_hit_and_degrades_under_repeated_fire() {
        let mut plate = ArmorPlate::nij_iii();
        let e = ProjectileSpec::caliber_556_m855a1().kinetic_energy_j(915.0);
        let (pen1, dmg1) = plate.absorb_impact(e);
        assert!(!pen1, "intact NIJ III plate should stop 5.56 M855A1");
        assert!(dmg1 < 0.25, "stopped hit should only transfer blunt trauma");
        assert!(plate.durability < plate.max_durability);

        // Hammer the plate until compromised.
        let mut eventually_penetrated = false;
        for _ in 0..8 {
            let (pen, _) = plate.absorb_impact(e);
            if pen {
                eventually_penetrated = true;
                break;
            }
        }
        assert!(eventually_penetrated, "degraded plate must eventually fail under sustained rifle fire");
    }

    #[test]
    fn weapon_recoil_spring_and_reload_cycle() {
        let mut sim = BallisticSim::new();
        let mut w = WeaponInstance::new(WeaponSpec::m4a1_carbine(), WeaponAttachments { foregrip: true, ..Default::default() });
        let id = w.try_fire(1, Vec3::ZERO, Vec3::NEG_Z, &mut sim);
        assert!(id.is_some());
        assert_eq!(w.ammo_in_mag, 29);
        w.step(0.02, true);
        assert!(w.recoil.rot[0] > 0.0, "recoil spring must kick pitch upward");
        assert!(w.ads_blend > 0.0);

        assert!(w.start_reload());
        assert!(w.try_fire(1, Vec3::ZERO, Vec3::NEG_Z, &mut sim).is_none(), "cannot fire while reloading");
        for _ in 0..40 {
            w.step(0.05, false);
        }
        assert_eq!(w.ammo_in_mag, 30, "reload must refill magazine");
    }

    #[test]
    fn lag_compensated_hitreg_rewinds_moving_target_for_headshot() {
        let mut timeline = HitRegTimeline::new(64);
        // Target sprints +X at 10 m/s from x=0 to x=2 over 0.2s.
        for i in 0..=20 {
            let t = i as f32 * 0.01;
            timeline.record_tick(
                t,
                &[PlayerSnapshot {
                    player_id: 42,
                    position: Vec3::new(t * 10.0, 0.0, -10.0),
                    yaw_rad: 0.0,
                    crouch: 0.0,
                    alive: true,
                }],
            );
        }
        // At t=0.20s, target is at x=2.0, but shooter with 200ms RTT saw target at t=0.10s (x=1.0).
        let hit = timeline.validate_shot_rewound(
            1,
            0.20,
            0.20,
            Vec3::new(1.0, 1.65, 0.0),
            Vec3::NEG_Z,
            50.0,
        );
        let hit = hit.expect("lag-comp rewind must register shot at rewound position x=1.0");
        assert_eq!(hit.victim_id, 42);
        assert_eq!(hit.zone, HitZone::Head);
    }

    #[test]
    fn tactical_squad_pins_under_suppression_and_evades_grenades() {
        let mut squad = TacticalSquadAi::new();
        squad.add_cover(1, Vec3::new(0.0, 0.0, -5.0), Vec3::Z, true);
        squad.spawn_agent(1, Vec3::new(0.0, 0.0, -5.0));

        // 3 close bullet whizzes pin the agent.
        for _ in 0..3 {
            squad.apply_bullet_whiz(Vec3::new(0.5, 1.5, 0.0), Vec3::new(0.5, 1.5, -10.0));
        }
        squad.step(0.05, Vec3::ZERO);
        assert!(squad.agents[0].suppression.is_pinned());
        assert_eq!(squad.agents[0].order, SquadOrder::HoldCover);

        // Grenade lands right next to agent -> immediate EvadeGrenade + movement away.
        let start = squad.agents[0].position;
        squad.notify_grenade(start + Vec3::new(0.0, 0.0, 0.5), 6.0);
        assert_eq!(squad.agents[0].order, SquadOrder::EvadeGrenade);
        for _ in 0..20 {
            squad.step(0.05, Vec3::ZERO);
        }
        assert!(squad.agents[0].position.distance(start) > 3.0, "agent must sprint out of grenade blast radius");
    }

    #[test]
    fn tactical_squad_step_with_nav_and_human_autonomy_bridge() {
        use crate::human_ai::HumanAgent;
        use crate::nav::recast3d::RecastConfig;

        let floor = [
            [Vec3::new(-16.0, 0.0, -16.0), Vec3::new(16.0, 0.0, 16.0), Vec3::new(16.0, 0.0, -16.0)],
            [Vec3::new(-16.0, 0.0, -16.0), Vec3::new(-16.0, 0.0, 16.0), Vec3::new(16.0, 0.0, 16.0)],
        ];
        let nav = NavMesh3D::build(
            RecastConfig {
                bounds_min: Vec3::new(-16.0, -1.0, -16.0),
                bounds_max: Vec3::new(16.0, 4.0, 16.0),
                cell_size: 0.5,
                cell_height: 0.2,
                tile_size: 16,
                ..RecastConfig::default()
            },
            &floor,
        );

        let mut squad = TacticalSquadAi::new();
        squad.spawn_agent(1, Vec3::new(-2.0, 0.0, -6.0));
        squad.spawn_agent(2, Vec3::new(0.0, 0.0, -6.0));
        squad.spawn_agent(3, Vec3::new(2.0, 0.0, -6.0));
        // Low HP on agent 1 should force HoldCover via Utility AI regardless of index!
        squad.agents[0].hp = 20.0;

        squad.step_with_nav(0.05, Vec3::new(0.0, 0.0, 6.0), Some(&nav), None);
        assert_eq!(squad.agents[0].order, SquadOrder::HoldCover);
        assert_eq!(squad.agents[1].order, SquadOrder::Suppress);
        assert!(matches!(
            squad.agents[2].order,
            SquadOrder::FlankLeft | SquadOrder::FlankRight
        ));

        let mut humans = HumanAutonomySystem::new();
        humans.add_agent(HumanAgent::new(1, "A1", 0, Vec3::ZERO, 0.0));
        humans.add_agent(HumanAgent::new(2, "A2", 0, Vec3::ZERO, 0.0));
        squad.bridge_to_human_autonomy(&mut humans);
        assert_eq!(humans.agents[0].behavior, HumanBehaviorState::TakingCover);
        assert_eq!(humans.agents[1].behavior, HumanBehaviorState::EngagingTarget);
    }
}
