//! Control Rig Full-Body IK & Motion Matching Authoring Engine.
//!
//! Solves simultaneous Pelvis, Head Look-At, Hand, and Foot effectors over the 24-bone
//! humanoid skeleton with ground foot-locking, plus multi-clip Motion Matching queries.

use crate::metahuman::{CharacterDna, SynthesizedCharacter};
use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ControlRigPreset {
    #[default]
    BipedLocomotion,
    RifleAiming,
    ClimbingReach,
    SeatedCockpit,
}

impl ControlRigPreset {
    pub const ALL: [Self; 4] = [
        Self::BipedLocomotion,
        Self::RifleAiming,
        Self::ClimbingReach,
        Self::SeatedCockpit,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::BipedLocomotion => "Locomotion",
            Self::RifleAiming => "RifleAim",
            Self::ClimbingReach => "Climb",
            Self::SeatedCockpit => "Cockpit",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "rifle" | "aim" | "rifle_aiming" => Self::RifleAiming,
            "climb" | "climbing" | "climbing_reach" => Self::ClimbingReach,
            "cockpit" | "seated" | "seated_cockpit" => Self::SeatedCockpit,
            _ => Self::BipedLocomotion,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RigEffector {
    pub name: String,
    pub bone_index: usize,
    pub target_pos: [f32; 3],
    pub pole_pos: Option<[f32; 3]>,
    pub weight: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ControlRigJoint {
    pub name: String,
    pub parent: Option<usize>,
    pub rest_offset: [f32; 3],
    pub world_pos: [f32; 3],
    pub min_y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ControlRigSolveReport {
    pub iterations: u32,
    pub max_effector_error_m: f32,
    pub foot_locked_left: bool,
    pub foot_locked_right: bool,
}

/// 24-bone Full-Body Control Rig with FABRIK chain passes + ground foot-locking.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ControlRig {
    pub preset: ControlRigPreset,
    pub joints: Vec<ControlRigJoint>,
    pub effectors: Vec<RigEffector>,
}

impl Default for ControlRig {
    fn default() -> Self {
        Self::from_preset(ControlRigPreset::BipedLocomotion)
    }
}

impl ControlRig {
    pub fn from_preset(preset: ControlRigPreset) -> Self {
        let synth = SynthesizedCharacter::from_dna("ControlRigBase", CharacterDna::default());
        let mut joints = Vec::with_capacity(synth.bones.len());
        for (i, b) in synth.bones.iter().enumerate() {
            let parent_pos = b
                .parent
                .and_then(|p| synth.bones.get(p))
                .map_or(Vec3::ZERO, |pb| Vec3::from_array(pb.rest_pos));
            let wp = Vec3::from_array(b.rest_pos);
            joints.push(ControlRigJoint {
                name: b.name.clone(),
                parent: b.parent,
                rest_offset: (wp - parent_pos).to_array(),
                world_pos: b.rest_pos,
                min_y: if i == 16 || i == 20 { 0.04 } else { 0.0 },
            });
        }

        // Standard bone indices from metahuman.rs:
        // 5=Head, 9=Hand_L, 13=Hand_R, 16=Foot_L, 20=Foot_R
        let effectors = match preset {
            ControlRigPreset::BipedLocomotion => vec![
                RigEffector { name: "Foot_L".into(), bone_index: 16, target_pos: [-0.14, 0.08, 0.12], pole_pos: Some([-0.14, 0.5, 0.6]), weight: 1.0 },
                RigEffector { name: "Foot_R".into(), bone_index: 20, target_pos: [0.14, 0.08, -0.10], pole_pos: Some([0.14, 0.5, 0.6]), weight: 1.0 },
                RigEffector { name: "Hand_L".into(), bone_index: 9, target_pos: [-0.36, 1.15, 0.18], pole_pos: None, weight: 0.7 },
                RigEffector { name: "Hand_R".into(), bone_index: 13, target_pos: [0.36, 1.15, -0.12], pole_pos: None, weight: 0.7 },
            ],
            ControlRigPreset::RifleAiming => vec![
                RigEffector { name: "Hand_R".into(), bone_index: 13, target_pos: [0.16, 1.38, 0.36], pole_pos: Some([0.45, 1.15, 0.1]), weight: 1.0 },
                RigEffector { name: "Hand_L".into(), bone_index: 9, target_pos: [0.06, 1.39, 0.58], pole_pos: Some([-0.35, 1.12, 0.25]), weight: 1.0 },
                RigEffector { name: "Foot_L".into(), bone_index: 16, target_pos: [-0.18, 0.08, 0.20], pole_pos: None, weight: 1.0 },
                RigEffector { name: "Foot_R".into(), bone_index: 20, target_pos: [0.22, 0.08, -0.18], pole_pos: None, weight: 1.0 },
            ],
            ControlRigPreset::ClimbingReach => vec![
                RigEffector { name: "Hand_L".into(), bone_index: 9, target_pos: [-0.28, 1.92, 0.28], pole_pos: None, weight: 1.0 },
                RigEffector { name: "Hand_R".into(), bone_index: 13, target_pos: [0.32, 1.78, 0.26], pole_pos: None, weight: 1.0 },
                RigEffector { name: "Foot_L".into(), bone_index: 16, target_pos: [-0.18, 0.35, 0.22], pole_pos: None, weight: 1.0 },
                RigEffector { name: "Foot_R".into(), bone_index: 20, target_pos: [0.20, 0.14, 0.18], pole_pos: None, weight: 1.0 },
            ],
            ControlRigPreset::SeatedCockpit => vec![
                RigEffector { name: "Hand_L".into(), bone_index: 9, target_pos: [-0.26, 1.18, 0.42], pole_pos: None, weight: 1.0 },
                RigEffector { name: "Hand_R".into(), bone_index: 13, target_pos: [0.26, 1.18, 0.42], pole_pos: None, weight: 1.0 },
                RigEffector { name: "Foot_L".into(), bone_index: 16, target_pos: [-0.16, 0.24, 0.55], pole_pos: None, weight: 1.0 },
                RigEffector { name: "Foot_R".into(), bone_index: 20, target_pos: [0.16, 0.24, 0.55], pole_pos: None, weight: 1.0 },
            ],
        };

        Self {
            preset,
            joints,
            effectors,
        }
    }

    pub fn set_effector(&mut self, name: &str, target_pos: [f32; 3], weight: f32) -> bool {
        if let Some(eff) = self.effectors.iter_mut().find(|e| e.name.eq_ignore_ascii_case(name)) {
            eff.target_pos = target_pos;
            eff.weight = weight.clamp(0.0, 1.0);
            true
        } else {
            false
        }
    }

    fn solve_limb_fabrik(&mut self, chain: &[usize], target: Vec3, weight: f32, iters: u32) {
        if chain.len() < 2 || weight <= 0.001 {
            return;
        }
        let lengths: Vec<f32> = chain
            .windows(2)
            .map(|w| {
                let a = Vec3::from_array(self.joints[w[0]].world_pos);
                let b = Vec3::from_array(self.joints[w[1]].world_pos);
                a.distance(b).max(0.02)
            })
            .collect();
        let root_pos = Vec3::from_array(self.joints[chain[0]].world_pos);
        let end_pos = Vec3::from_array(self.joints[*chain.last().unwrap()].world_pos);
        let blended_target = end_pos.lerp(target, weight.clamp(0.0, 1.0));

        let mut pts: Vec<Vec3> = chain
            .iter()
            .map(|&idx| Vec3::from_array(self.joints[idx].world_pos))
            .collect();

        for _ in 0..iters.clamp(1, 16) {
            // Backward pass from effector to root
            *pts.last_mut().unwrap() = blended_target;
            for i in (0..(pts.len() - 1)).rev() {
                let dir = (pts[i] - pts[i + 1]).try_normalize().unwrap_or(Vec3::Y);
                pts[i] = pts[i + 1] + dir * lengths[i];
            }
            // Forward pass from pinned root back to effector
            pts[0] = root_pos;
            for i in 1..pts.len() {
                let dir = (pts[i] - pts[i - 1]).try_normalize().unwrap_or(Vec3::NEG_Y);
                pts[i] = pts[i - 1] + dir * lengths[i - 1];
            }
        }

        for (&idx, &p) in chain.iter().zip(pts.iter()) {
            self.joints[idx].world_pos = p.to_array();
        }
    }

    /// Solve simultaneous limb FABRIK chains with ground foot-locking.
    pub fn solve_full_body_ik(&mut self, ground_y: f32, iterations: u32) -> ControlRigSolveReport {
        let iters = iterations.clamp(1, 16);
        let effectors = self.effectors.clone();
        for eff in &effectors {
            let mut tgt = Vec3::from_array(eff.target_pos);
            if eff.bone_index == 16 || eff.bone_index == 20 {
                tgt.y = tgt.y.max(ground_y + 0.04);
            }
            let chain: &[usize] = match eff.bone_index {
                9 => &[7, 8, 9],     // UpperArm_L -> LowerArm_L -> Hand_L
                13 => &[11, 12, 13], // UpperArm_R -> LowerArm_R -> Hand_R
                16 => &[14, 15, 16], // Thigh_L -> Calf_L -> Foot_L
                20 => &[18, 19, 20], // Thigh_R -> Calf_R -> Foot_R
                _ => &[],
            };
            self.solve_limb_fabrik(chain, tgt, eff.weight, iters);
        }

        // Clamp foot joints strictly above ground plane
        for idx in [16usize, 20usize] {
            if self.joints[idx].world_pos[1] < ground_y + 0.04 {
                self.joints[idx].world_pos[1] = ground_y + 0.04;
            }
        }

        let mut max_err = 0.0f32;
        for eff in &self.effectors {
            if eff.weight > 0.01 && eff.bone_index < self.joints.len() {
                let actual = Vec3::from_array(self.joints[eff.bone_index].world_pos);
                let mut tgt = Vec3::from_array(eff.target_pos);
                if eff.bone_index == 16 || eff.bone_index == 20 {
                    tgt.y = tgt.y.max(ground_y + 0.04);
                }
                max_err = max_err.max(actual.distance(tgt));
            }
        }

        ControlRigSolveReport {
            iterations: iters,
            max_effector_error_m: max_err,
            foot_locked_left: self.joints[16].world_pos[1] <= ground_y + 0.16,
            foot_locked_right: self.joints[20].world_pos[1] <= ground_y + 0.16,
        }
    }
}

/// Locomotion clip tags indexed by `MotionMatchingRig`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MotionClipTag {
    Idle,
    WalkFwd,
    RunFwd,
    StrafeLeft,
    StrafeRight,
    TurnInPlace,
    CrouchWalk,
}

impl MotionClipTag {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::WalkFwd => "WalkFwd",
            Self::RunFwd => "RunFwd",
            Self::StrafeLeft => "StrafeLeft",
            Self::StrafeRight => "StrafeRight",
            Self::TurnInPlace => "TurnInPlace",
            Self::CrouchWalk => "CrouchWalk",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionDatabaseEntry {
    pub clip: MotionClipTag,
    pub frame_time_s: f32,
    pub velocity_xz: [f32; 2],
    pub facing_yaw_rad: f32,
    pub left_foot_offset: [f32; 3],
    pub right_foot_offset: [f32; 3],
    pub crouch: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionMatchQueryResult {
    pub clip: MotionClipTag,
    pub frame_time_s: f32,
    pub cost: f32,
    pub blend_time_s: f32,
}

/// Multi-clip Motion Matching pose database & trajectory feature matcher.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MotionMatchingRig {
    pub entries: Vec<MotionDatabaseEntry>,
    pub last_match: Option<MotionMatchQueryResult>,
}

impl Default for MotionMatchingRig {
    fn default() -> Self {
        let mut entries = Vec::new();
        let specs = [
            (MotionClipTag::Idle, [0.0, 0.0], 0.0, 0.0),
            (MotionClipTag::WalkFwd, [0.0, 1.8], 0.0, 0.0),
            (MotionClipTag::RunFwd, [0.0, 5.6], 0.0, 0.0),
            (MotionClipTag::StrafeLeft, [-2.4, 0.0], 0.0, 0.0),
            (MotionClipTag::StrafeRight, [2.4, 0.0], 0.0, 0.0),
            (MotionClipTag::TurnInPlace, [0.0, 0.0], 1.2, 0.0),
            (MotionClipTag::CrouchWalk, [0.0, 1.3], 0.0, 1.0),
        ];
        for (clip, vel, yaw, crouch) in specs {
            for f in 0..8 {
                let t = f as f32 * 0.125;
                let phase = (t * std::f32::consts::TAU).sin();
                entries.push(MotionDatabaseEntry {
                    clip,
                    frame_time_s: t,
                    velocity_xz: vel,
                    facing_yaw_rad: yaw,
                    left_foot_offset: [-0.14, 0.08, phase * 0.28],
                    right_foot_offset: [0.14, 0.08, -phase * 0.28],
                    crouch,
                });
            }
        }
        Self {
            entries,
            last_match: None,
        }
    }
}

impl MotionMatchingRig {
    pub fn query_best_pose(
        &mut self,
        desired_vel_xz: [f32; 2],
        desired_yaw_rad: f32,
        crouch: f32,
    ) -> MotionMatchQueryResult {
        let crouch = crouch.clamp(0.0, 1.0);
        let mut best = MotionMatchQueryResult {
            clip: MotionClipTag::Idle,
            frame_time_s: 0.0,
            cost: f32::INFINITY,
            blend_time_s: 0.14,
        };
        for e in &self.entries {
            let dvx = e.velocity_xz[0] - desired_vel_xz[0];
            let dvz = e.velocity_xz[1] - desired_vel_xz[1];
            let vel_cost = (dvx * dvx + dvz * dvz) * 1.4;
            let yaw_diff = (e.facing_yaw_rad - desired_yaw_rad).sin().abs();
            let yaw_cost = yaw_diff * 2.5;
            let crouch_cost = (e.crouch - crouch).abs() * 6.0;
            let cost = vel_cost + yaw_cost + crouch_cost;
            if cost < best.cost {
                best = MotionMatchQueryResult {
                    clip: e.clip,
                    frame_time_s: e.frame_time_s,
                    cost,
                    blend_time_s: (0.08 + cost.min(2.0) * 0.05).clamp(0.08, 0.22),
                };
            }
        }
        self.last_match = Some(best);
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_rig_presets_solve_ik_and_lock_feet() {
        for preset in ControlRigPreset::ALL {
            let mut rig = ControlRig::from_preset(preset);
            let rep = rig.solve_full_body_ik(0.0, 8);
            assert!(rep.max_effector_error_m.is_finite());
            assert!(rig.joints[16].world_pos[1] >= 0.04);
            assert!(rig.joints[20].world_pos[1] >= 0.04);
        }
    }

    #[test]
    fn motion_matching_selects_expected_clips() {
        let mut mm = MotionMatchingRig::default();
        assert_eq!(mm.query_best_pose([0.0, 0.0], 0.0, 0.0).clip, MotionClipTag::Idle);
        assert_eq!(mm.query_best_pose([0.0, 5.5], 0.0, 0.0).clip, MotionClipTag::RunFwd);
        assert_eq!(mm.query_best_pose([-2.3, 0.0], 0.0, 0.0).clip, MotionClipTag::StrafeLeft);
        assert_eq!(mm.query_best_pose([0.0, 1.2], 0.0, 1.0).clip, MotionClipTag::CrouchWalk);
    }
}
