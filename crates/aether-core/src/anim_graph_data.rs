//! Data-driven Animation Graph definitions, 2D blend space evaluator, critically-damped
//! post-IK [`InertialPoseBlender`] in exponential-map (axis-angle) space, and [`AnimGraphRuntime`].

use crate::animation::{JointPose, RootMotionDelta, Skeleton};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

// ============================================================================
// Finite Sanitization Helpers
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
fn sanitize_scale(v: Vec3) -> Vec3 {
    Vec3::new(
        sanitize_f32(v.x, 1.0).clamp(0.05, 10.0),
        sanitize_f32(v.y, 1.0).clamp(0.05, 10.0),
        sanitize_f32(v.z, 1.0).clamp(0.05, 10.0),
    )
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
fn clamp_vec3_len(v: Vec3, max_len: f32) -> Vec3 {
    let s = sanitize_vec3(v);
    let len = s.length();
    if len.is_finite() && len > max_len && len > 1.0e-6 {
        s * (max_len / len)
    } else if len.is_finite() {
        s
    } else {
        Vec3::ZERO
    }
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = (edge1 - edge0).max(1.0e-6);
    let t = ((x - edge0) / denom).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ============================================================================
// 1. Data-Driven Animation Graph Definitions
// ============================================================================

/// Definition of a single animation state in a data-driven [`AnimGraphDef`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnimStateDef {
    pub name: String,
    pub clip_name: String,
    pub looping: bool,
    pub playback_speed: f32,
    pub blend_space_2d: Option<String>,
}

/// Single 2D sample point inside a [`BlendSpace2DDef`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlendSpaceSample2D {
    pub x: f32,
    pub y: f32,
    pub clip_name: String,
}

/// 2D parametric blend space (e.g., strafe X vs forward/back speed Y).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlendSpace2DDef {
    pub name: String,
    pub samples: Vec<BlendSpaceSample2D>,
}

impl BlendSpace2DDef {
    /// Evaluate smooth normalized inverse-distance weights `(sample_index, weight)` for `(x, y)`.
    ///
    /// Returns an empty vector if `self.samples` is empty. Otherwise all returned weights are
    /// finite, non-negative, and sum to `1.0`.
    pub fn evaluate_weights(&self, x: f32, y: f32) -> Vec<(usize, f32)> {
        if self.samples.is_empty() {
            return Vec::new();
        }
        if self.samples.len() == 1 {
            return vec![(0, 1.0)];
        }
        let qx = sanitize_f32(x, 0.0);
        let qy = sanitize_f32(y, 0.0);

        let mut raw: Vec<(usize, f32)> = Vec::with_capacity(self.samples.len());
        let mut sum = 0.0f32;
        for (idx, s) in self.samples.iter().enumerate() {
            let sx = sanitize_f32(s.x, 0.0);
            let sy = sanitize_f32(s.y, 0.0);
            let dx = qx - sx;
            let dy = qy - sy;
            let dist_sq = dx * dx + dy * dy;
            if dist_sq <= 1.0e-10 {
                return vec![(idx, 1.0)];
            }
            let w = 1.0 / dist_sq;
            if w.is_finite() && w > 0.0 {
                raw.push((idx, w));
                sum += w;
            }
        }

        if sum <= 1.0e-12 || !sum.is_finite() {
            let uniform = 1.0 / self.samples.len() as f32;
            return (0..self.samples.len()).map(|i| (i, uniform)).collect();
        }

        let inv_sum = 1.0 / sum;
        for (_, w) in &mut raw {
            *w = sanitize_f32(*w * inv_sum, 0.0).clamp(0.0, 1.0);
        }
        raw
    }
}

/// Condition predicate governing an [`AnimTransitionDef`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AnimTransitionCondition {
    SpeedAbove(f32),
    SpeedBelow(f32),
    Grounded(bool),
    Aiming(bool),
    Staggering(bool),
    Always,
}

impl AnimTransitionCondition {
    /// Evaluate this condition against runtime locomotion and combat flags.
    pub fn is_satisfied(&self, speed: f32, grounded: bool, aiming: bool, staggering: bool) -> bool {
        let spd = sanitize_f32(speed, 0.0).max(0.0);
        match *self {
            Self::SpeedAbove(thresh) => spd > sanitize_f32(thresh, 0.0),
            Self::SpeedBelow(thresh) => spd < sanitize_f32(thresh, 0.0),
            Self::Grounded(want) => grounded == want,
            Self::Aiming(want) => aiming == want,
            Self::Staggering(want) => staggering == want,
            Self::Always => true,
        }
    }
}

/// Directed state transition with inertialization blend duration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnimTransitionDef {
    pub from: String,
    pub to: String,
    pub condition: AnimTransitionCondition,
    pub inertial_duration_s: f32,
}

/// Bone-masked animation layer (override or additive).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnimLayerDef {
    pub name: String,
    pub bone_names: Vec<String>,
    pub weight: f32,
    pub additive: bool,
}

/// Additive aim-offset spine/head distribution parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AimOffsetDef {
    pub max_yaw_deg: f32,
    pub max_pitch_deg: f32,
    pub bone_weights: Vec<(String, f32)>,
}

/// Terrain Foot-IK and foot-locking configuration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FootIkDef {
    pub enabled: bool,
    pub foot_locking: bool,
    pub max_pelvis_drop_m: f32,
}

/// Physics ragdoll blend-in and recovery timing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RagdollBlendDef {
    pub blend_in_s: f32,
    pub recover_s: f32,
}

/// Complete serializable, data-driven animation graph definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnimGraphDef {
    pub name: String,
    pub initial_state: String,
    pub states: Vec<AnimStateDef>,
    pub blend_spaces_2d: Vec<BlendSpace2DDef>,
    pub transitions: Vec<AnimTransitionDef>,
    pub layers: Vec<AnimLayerDef>,
    pub aim_offset: AimOffsetDef,
    pub foot_ik: FootIkDef,
    pub ragdoll_blend: RagdollBlendDef,
}

impl Default for AnimGraphDef {
    fn default() -> Self {
        Self::default_locomotion_graph()
    }
}

impl AnimGraphDef {
    /// Construct a default biped locomotion + combat + airborne + hit-reaction graph.
    pub fn default_locomotion_graph() -> Self {
        Self {
            name: "default_locomotion".to_string(),
            initial_state: "Idle".to_string(),
            states: vec![
                AnimStateDef {
                    name: "Idle".to_string(),
                    clip_name: "Idle".to_string(),
                    looping: true,
                    playback_speed: 1.0,
                    blend_space_2d: None,
                },
                AnimStateDef {
                    name: "Locomotion".to_string(),
                    clip_name: "Walk".to_string(),
                    looping: true,
                    playback_speed: 1.0,
                    blend_space_2d: Some("Locomotion2D".to_string()),
                },
                AnimStateDef {
                    name: "Airborne".to_string(),
                    clip_name: "Jump_Air".to_string(),
                    looping: true,
                    playback_speed: 1.0,
                    blend_space_2d: None,
                },
                AnimStateDef {
                    name: "AimIdle".to_string(),
                    clip_name: "Rifle_Aim_Idle".to_string(),
                    looping: true,
                    playback_speed: 1.0,
                    blend_space_2d: None,
                },
                AnimStateDef {
                    name: "Stagger".to_string(),
                    clip_name: "Hit_Reaction".to_string(),
                    looping: false,
                    playback_speed: 1.0,
                    blend_space_2d: None,
                },
            ],
            blend_spaces_2d: vec![BlendSpace2DDef {
                name: "Locomotion2D".to_string(),
                samples: vec![
                    BlendSpaceSample2D {
                        x: 0.0,
                        y: 0.0,
                        clip_name: "Idle".to_string(),
                    },
                    BlendSpaceSample2D {
                        x: 0.0,
                        y: 1.7,
                        clip_name: "Walk".to_string(),
                    },
                    BlendSpaceSample2D {
                        x: 0.0,
                        y: 5.0,
                        clip_name: "Run".to_string(),
                    },
                    BlendSpaceSample2D {
                        x: -2.0,
                        y: 0.0,
                        clip_name: "Strafe_Left".to_string(),
                    },
                    BlendSpaceSample2D {
                        x: 2.0,
                        y: 0.0,
                        clip_name: "Strafe_Right".to_string(),
                    },
                ],
            }],
            transitions: vec![
                AnimTransitionDef {
                    from: "Idle".to_string(),
                    to: "Locomotion".to_string(),
                    condition: AnimTransitionCondition::SpeedAbove(0.2),
                    inertial_duration_s: 0.22,
                },
                AnimTransitionDef {
                    from: "Locomotion".to_string(),
                    to: "Idle".to_string(),
                    condition: AnimTransitionCondition::SpeedBelow(0.15),
                    inertial_duration_s: 0.22,
                },
                AnimTransitionDef {
                    from: "Idle".to_string(),
                    to: "AimIdle".to_string(),
                    condition: AnimTransitionCondition::Aiming(true),
                    inertial_duration_s: 0.20,
                },
                AnimTransitionDef {
                    from: "AimIdle".to_string(),
                    to: "Idle".to_string(),
                    condition: AnimTransitionCondition::Aiming(false),
                    inertial_duration_s: 0.22,
                },
                AnimTransitionDef {
                    from: "*".to_string(),
                    to: "Airborne".to_string(),
                    condition: AnimTransitionCondition::Grounded(false),
                    inertial_duration_s: 0.18,
                },
                AnimTransitionDef {
                    from: "Airborne".to_string(),
                    to: "Idle".to_string(),
                    condition: AnimTransitionCondition::Grounded(true),
                    inertial_duration_s: 0.20,
                },
                AnimTransitionDef {
                    from: "*".to_string(),
                    to: "Stagger".to_string(),
                    condition: AnimTransitionCondition::Staggering(true),
                    inertial_duration_s: 0.16,
                },
                AnimTransitionDef {
                    from: "Stagger".to_string(),
                    to: "Idle".to_string(),
                    condition: AnimTransitionCondition::Staggering(false),
                    inertial_duration_s: 0.22,
                },
            ],
            layers: vec![AnimLayerDef {
                name: "UpperBody".to_string(),
                bone_names: vec![
                    "Spine".to_string(),
                    "Spine1".to_string(),
                    "Spine2".to_string(),
                    "Chest".to_string(),
                    "Neck".to_string(),
                    "Head".to_string(),
                    "LeftShoulder".to_string(),
                    "LeftArm".to_string(),
                    "LeftForeArm".to_string(),
                    "LeftHand".to_string(),
                    "RightShoulder".to_string(),
                    "RightArm".to_string(),
                    "RightForeArm".to_string(),
                    "RightHand".to_string(),
                ],
                weight: 1.0,
                additive: false,
            }],
            aim_offset: AimOffsetDef {
                max_yaw_deg: 50.0,
                max_pitch_deg: 35.0,
                bone_weights: vec![
                    ("Spine".to_string(), 0.20),
                    ("Spine1".to_string(), 0.25),
                    ("Chest".to_string(), 0.35),
                    ("Neck".to_string(), 0.10),
                    ("Head".to_string(), 0.10),
                ],
            },
            foot_ik: FootIkDef {
                enabled: true,
                foot_locking: true,
                max_pelvis_drop_m: 0.38,
            },
            ragdoll_blend: RagdollBlendDef {
                blend_in_s: 0.15,
                recover_s: 0.65,
            },
        }
    }

    /// Deserialize an [`AnimGraphDef`] from a JSON string.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Serialize this [`AnimGraphDef`] to a pretty JSON string.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
}

// ============================================================================
// 2. Critically-Damped Post-IK InertialPoseBlender
// ============================================================================

/// Per-joint inertialization state in translation and exponential-map (scaled axis-angle) space.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct JointInertialState {
    pub pos_offset: Vec3,
    pub pos_vel: Vec3,
    pub rot_offset: Vec3,
    pub rot_vel: Vec3,
    pub duration_s: f32,
    pub elapsed_s: f32,
    pub active: bool,
}

/// Critically-damped post-IK pose inertializer operating in translation + exponential-map space.
///
/// Analytically decays every joint's `(x0, v0)` offset using:
/// `x(t) = (x0 + (v0 + w * x0) * t) * exp(-w * t)` with `w = 4.5 / duration_s`
/// and a C1 smooth tail window over `u in [0.7, 1.0]` so the transition converges cleanly to zero
/// at `t == duration_s` without any single-frame pop.
#[derive(Clone, Debug, Default)]
pub struct InertialPoseBlender {
    joints: Vec<JointInertialState>,
    duration_s: f32,
    elapsed_s: f32,
    active: bool,
}

impl InertialPoseBlender {
    /// Create a new inactive [`InertialPoseBlender`] pre-sized for `joint_count` joints.
    pub fn new(joint_count: usize) -> Self {
        Self {
            joints: vec![JointInertialState::default(); joint_count],
            duration_s: 0.22,
            elapsed_s: 0.0,
            active: false,
        }
    }

    /// Returns `true` while an inertial transition is actively decaying.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Immediately clear all inertial offsets and deactivate blending.
    pub fn reset(&mut self) {
        self.active = false;
        self.elapsed_s = 0.0;
        for j in &mut self.joints {
            j.pos_offset = Vec3::ZERO;
            j.pos_vel = Vec3::ZERO;
            j.rot_offset = Vec3::ZERO;
            j.rot_vel = Vec3::ZERO;
            j.elapsed_s = 0.0;
            j.active = false;
        }
    }

    /// Capture the exact C1 discontinuity `(prev - target)` and clamped initial velocities from
    /// `(prev - prev_prev) / dt`, activating critically-damped decay over `duration_s` seconds.
    pub fn trigger_transition(
        &mut self,
        prev_pose: &[JointPose],
        prev_prev_pose: &[JointPose],
        target_pose: &[JointPose],
        dt: f32,
        duration_s: f32,
    ) {
        let n = target_pose.len();
        if n == 0 {
            self.reset();
            return;
        }
        let safe_dt = sanitize_f32(dt, 1.0 / 60.0).clamp(1.0 / 240.0, 0.1);
        let inv_dt = 1.0 / safe_dt;
        let dur = sanitize_f32(duration_s, 0.22).clamp(0.05, 2.0);

        if self.joints.len() != n {
            self.joints.resize(n, JointInertialState::default());
        }

        const MAX_POS_VEL: f32 = 1.5;
        const MAX_ROT_VEL: f32 = 2.5;

        #[allow(clippy::needless_range_loop)]
        for i in 0..n {
            let dst = target_pose[i];
            let cur = prev_pose.get(i).copied().unwrap_or(dst);
            let old = prev_prev_pose.get(i).copied().unwrap_or(cur);

            let cur_t = sanitize_vec3(cur.translation);
            let old_t = sanitize_vec3(old.translation);
            let dst_t = sanitize_vec3(dst.translation);

            let pos_offset = sanitize_vec3(cur_t - dst_t);
            let mut pos_vel = clamp_vec3_len((cur_t - old_t) * inv_dt, MAX_POS_VEL);
            // Damp outward velocity component to prevent spring overshoot away from target.
            let pos_off_len_sq = pos_offset.length_squared();
            if pos_off_len_sq > 1.0e-8 {
                let outward = pos_vel.dot(pos_offset);
                if outward > 0.0 {
                    pos_vel -= pos_offset * (0.75 * outward / pos_off_len_sq);
                }
            }

            let cur_q = sanitize_quat(cur.rotation);
            let old_q = sanitize_quat(old.rotation);
            let dst_q = sanitize_quat(dst.rotation);

            let mut q_diff = sanitize_quat(cur_q * dst_q.conjugate());
            if q_diff.w < 0.0 {
                q_diff = -q_diff;
            }
            let (axis, angle) = q_diff.to_axis_angle();
            let rot_offset = if axis.is_finite() && angle.is_finite() && angle > 1.0e-6 {
                axis * angle.clamp(-PI, PI)
            } else {
                Vec3::ZERO
            };

            let mut q_vel = sanitize_quat(cur_q * old_q.conjugate());
            if q_vel.w < 0.0 {
                q_vel = -q_vel;
            }
            let (va, vang) = q_vel.to_axis_angle();
            let raw_rot_vel = if va.is_finite() && vang.is_finite() && vang > 1.0e-6 {
                va * (vang.clamp(-PI, PI) * inv_dt)
            } else {
                Vec3::ZERO
            };
            let mut rot_vel = clamp_vec3_len(raw_rot_vel, MAX_ROT_VEL);
            let rot_off_len_sq = rot_offset.length_squared();
            if rot_off_len_sq > 1.0e-8 {
                let outward = rot_vel.dot(rot_offset);
                if outward > 0.0 {
                    rot_vel -= rot_offset * (0.75 * outward / rot_off_len_sq);
                }
            }

            self.joints[i] = JointInertialState {
                pos_offset,
                pos_vel,
                rot_offset,
                rot_vel,
                duration_s: dur,
                elapsed_s: 0.0,
                active: true,
            };
        }

        self.duration_s = dur;
        self.elapsed_s = 0.0;
        self.active = true;
    }

    /// Analytically decay offsets by `dt` seconds and apply them onto `target_pose`.
    pub fn apply(&mut self, target_pose: &[JointPose], dt: f32) -> Vec<JointPose> {
        let n = target_pose.len();
        if !self.active || n == 0 {
            return target_pose
                .iter()
                .map(|p| JointPose {
                    translation: sanitize_vec3(p.translation),
                    rotation: sanitize_quat(p.rotation),
                    scale: sanitize_scale(p.scale),
                })
                .collect();
        }

        let safe_dt = sanitize_f32(dt, 1.0 / 60.0).clamp(0.0, 0.1);
        self.elapsed_s += safe_dt;
        let dur = self.duration_s.max(0.05);

        if self.elapsed_s >= dur {
            self.reset();
            return target_pose
                .iter()
                .map(|p| JointPose {
                    translation: sanitize_vec3(p.translation),
                    rotation: sanitize_quat(p.rotation),
                    scale: sanitize_scale(p.scale),
                })
                .collect();
        }

        let t = self.elapsed_s;
        let w = 4.5 / dur;
        let exp_wt = (-w * t).exp();
        let u = (t / dur).clamp(0.0, 1.0);
        // C1 smooth tail window over [0.7, 1.0] ensures exact zero residual at t == duration_s.
        let tail_win = 1.0 - smoothstep(0.7, 1.0, u);

        let mut out = Vec::with_capacity(n);
        for (i, dst) in target_pose.iter().enumerate() {
            let dst_t = sanitize_vec3(dst.translation);
            let dst_q = sanitize_quat(dst.rotation);
            let dst_s = sanitize_scale(dst.scale);

            if let Some(st) = self.joints.get_mut(i) {
                st.elapsed_s = t;
                let pos_off = sanitize_vec3(
                    (st.pos_offset + (st.pos_vel + st.pos_offset * w) * t) * (exp_wt * tail_win),
                );
                let rot_off = sanitize_vec3(
                    (st.rot_offset + (st.rot_vel + st.rot_offset * w) * t) * (exp_wt * tail_win),
                );
                let q_off = if rot_off.length_squared() > 1.0e-10 {
                    sanitize_quat(Quat::from_scaled_axis(rot_off))
                } else {
                    Quat::IDENTITY
                };
                out.push(JointPose {
                    translation: sanitize_vec3(dst_t + pos_off),
                    rotation: sanitize_quat(q_off * dst_q),
                    scale: dst_s,
                });
            } else {
                out.push(JointPose {
                    translation: dst_t,
                    rotation: dst_q,
                    scale: dst_s,
                });
            }
        }
        out
    }
}

// ============================================================================
// 3. AnimGraphRuntime
// ============================================================================

/// Data-driven runtime evaluator wrapping an [`AnimGraphDef`] and [`InertialPoseBlender`].
#[derive(Clone, Debug)]
pub struct AnimGraphRuntime {
    pub graph: AnimGraphDef,
    pub current_state: String,
    pub state_time_s: f32,
    pub blender: InertialPoseBlender,
    prev_poses: Vec<JointPose>,
    prev_prev_poses: Vec<JointPose>,
    prev_root_translation: Option<Vec3>,
    prev_root_rotation: Option<Quat>,
    last_dt: f32,
}

impl AnimGraphRuntime {
    /// Create a new [`AnimGraphRuntime`] initialized at `graph.initial_state`.
    pub fn new(graph: AnimGraphDef, joint_count: usize) -> Self {
        let initial_state = if graph.initial_state.is_empty() {
            graph
                .states
                .first()
                .map(|s| s.name.clone())
                .unwrap_or_else(|| "Idle".to_string())
        } else {
            graph.initial_state.clone()
        };
        Self {
            graph,
            current_state: initial_state,
            state_time_s: 0.0,
            blender: InertialPoseBlender::new(joint_count),
            prev_poses: Vec::new(),
            prev_prev_poses: Vec::new(),
            prev_root_translation: None,
            prev_root_rotation: None,
            last_dt: 1.0 / 60.0,
        }
    }

    /// Active state name.
    pub fn current_state(&self) -> &str {
        &self.current_state
    }

    /// Look up the [`AnimStateDef`] for the current state.
    pub fn current_state_def(&self) -> Option<&AnimStateDef> {
        self.graph
            .states
            .iter()
            .find(|s| s.name == self.current_state)
    }

    /// Evaluate outgoing transitions from the current state (including wildcard `"*"` transitions).
    ///
    /// If a transition fires, updates `self.current_state`, resets `self.state_time_s`, and
    /// returns `Some(inertial_duration_s)`.
    pub fn evaluate_transitions(
        &mut self,
        speed: f32,
        grounded: bool,
        aiming: bool,
        staggering: bool,
    ) -> Option<f32> {
        for tr in &self.graph.transitions {
            let matches_from = tr.from == self.current_state || tr.from == "*";
            if !matches_from || tr.to == self.current_state {
                continue;
            }
            if tr.condition.is_satisfied(speed, grounded, aiming, staggering) {
                self.current_state = tr.to.clone();
                self.state_time_s = 0.0;
                return Some(sanitize_f32(tr.inertial_duration_s, 0.22).clamp(0.05, 2.0));
            }
        }
        None
    }

    /// Evaluate a named 2D blend space, returning `(clip_name, weight)` pairs whose weights sum to `1.0`.
    pub fn evaluate_blend_space_2d(&self, name: &str, x: f32, y: f32) -> Vec<(String, f32)> {
        let Some(bs) = self.graph.blend_spaces_2d.iter().find(|b| b.name == name) else {
            return Vec::new();
        };
        bs.evaluate_weights(x, y)
            .into_iter()
            .filter_map(|(idx, w)| bs.samples.get(idx).map(|s| (s.clip_name.clone(), w)))
            .collect()
    }

    /// Blend an overlay pose onto a base pose using an [`AnimLayerDef`] bone-name mask.
    pub fn apply_layer_mask(
        base: &[JointPose],
        overlay: &[JointPose],
        skeleton: &Skeleton,
        layer: &AnimLayerDef,
    ) -> Vec<JointPose> {
        let w = sanitize_f32(layer.weight, 0.0).clamp(0.0, 1.0);
        let mut out: Vec<JointPose> = base
            .iter()
            .map(|p| JointPose {
                translation: sanitize_vec3(p.translation),
                rotation: sanitize_quat(p.rotation),
                scale: sanitize_scale(p.scale),
            })
            .collect();
        if w <= 1.0e-5 {
            return out;
        }
        for (i, dst) in out.iter_mut().enumerate() {
            let Some(joint) = skeleton.joints.get(i) else {
                continue;
            };
            let Some(&ov) = overlay.get(i) else {
                continue;
            };
            let matched = layer
                .bone_names
                .iter()
                .any(|bn| joint.name.eq_ignore_ascii_case(bn));
            if !matched {
                continue;
            }
            let ov_t = sanitize_vec3(ov.translation);
            let ov_q = sanitize_quat(ov.rotation);
            let ov_s = sanitize_scale(ov.scale);
            if layer.additive {
                let rest_q = sanitize_quat(joint.rest_rotation);
                let delta_q = sanitize_quat(ov_q * rest_q.conjugate());
                let scaled_q = Quat::IDENTITY.slerp(delta_q, w);
                dst.translation = sanitize_vec3(dst.translation + (ov_t - sanitize_vec3(joint.rest_translation)) * w);
                dst.rotation = sanitize_quat(scaled_q * dst.rotation);
            } else {
                dst.translation = sanitize_vec3(dst.translation.lerp(ov_t, w));
                let mut target_q = ov_q;
                if dst.rotation.dot(target_q) < 0.0 {
                    target_q = -target_q;
                }
                dst.rotation = sanitize_quat(dst.rotation.slerp(target_q, w));
                dst.scale = sanitize_scale(dst.scale.lerp(ov_s, w));
            }
        }
        out
    }

    /// Extract finite root motion translation and shortest-arc rotation delta from consecutive root poses.
    pub fn extract_root_motion_delta(&mut self, root_pose: JointPose) -> RootMotionDelta {
        let cur_t = sanitize_vec3(root_pose.translation);
        let cur_q = sanitize_quat(root_pose.rotation);

        let delta = match (self.prev_root_translation, self.prev_root_rotation) {
            (Some(pt), Some(pq)) => {
                let mut dq = sanitize_quat(cur_q * pq.conjugate());
                if dq.w < 0.0 {
                    dq = -dq;
                }
                RootMotionDelta {
                    delta_translation: sanitize_vec3(cur_t - pt),
                    delta_rotation: dq,
                }
            }
            _ => RootMotionDelta::default(),
        };

        self.prev_root_translation = Some(cur_t);
        self.prev_root_rotation = Some(cur_q);
        delta
    }

    /// Advance `state_time_s`, trigger inertialization when `transitioned_duration_s` is `Some`,
    /// apply the [`InertialPoseBlender`], and record pose history.
    pub fn step_pose(
        &mut self,
        target_pose: &[JointPose],
        transitioned_duration_s: Option<f32>,
        dt: f32,
    ) -> Vec<JointPose> {
        let safe_dt = sanitize_f32(dt, 1.0 / 60.0).clamp(0.0, 0.1);
        self.state_time_s += safe_dt;

        if let Some(dur) = transitioned_duration_s {
            if !self.prev_poses.is_empty() {
                let prev_prev = if self.prev_prev_poses.is_empty() {
                    &self.prev_poses
                } else {
                    &self.prev_prev_poses
                };
                self.blender.trigger_transition(
                    &self.prev_poses,
                    prev_prev,
                    target_pose,
                    self.last_dt.max(1.0 / 60.0),
                    dur,
                );
            }
        }

        let out = self.blender.apply(target_pose, safe_dt);
        self.prev_prev_poses = std::mem::replace(&mut self.prev_poses, out.clone());
        if safe_dt > 1.0e-5 {
            self.last_dt = safe_dt;
        }
        out
    }
}

// ============================================================================
// 4. Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anim_graph_json_roundtrip_and_2d_blendspace_weights_sum_to_one() {
        let graph = AnimGraphDef::default_locomotion_graph();
        let json = graph.to_json().expect("serialize AnimGraphDef to JSON");
        let parsed = AnimGraphDef::from_json(&json).expect("deserialize AnimGraphDef from JSON");
        assert_eq!(graph, parsed);

        let bs = &parsed.blend_spaces_2d[0];
        let query_points = [
            (0.0, 0.0),
            (0.0, 1.7),
            (0.0, 3.2),
            (1.25, 2.4),
            (-1.5, 0.8),
            (f32::NAN, f32::INFINITY),
        ];
        for (qx, qy) in query_points {
            let weights = bs.evaluate_weights(qx, qy);
            assert!(!weights.is_empty(), "weights should be non-empty for ({qx}, {qy})");
            let mut sum = 0.0f32;
            for (idx, w) in &weights {
                assert!(*idx < bs.samples.len());
                assert!(w.is_finite() && *w >= 0.0 && *w <= 1.0, "bad weight {w}");
                sum += *w;
            }
            assert!(
                (sum - 1.0).abs() < 1.0e-4,
                "weights for ({qx}, {qy}) must sum to 1.0, got {sum}"
            );
        }

        // Exact sample query must return 1.0 on that sample
        let exact = bs.evaluate_weights(0.0, 1.7);
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].0, 1);
        assert!((exact[0].1 - 1.0).abs() < 1.0e-6);

        // Runtime state transitions & root motion delta extraction
        let mut runtime = AnimGraphRuntime::new(parsed, 4);
        assert_eq!(runtime.current_state(), "Idle");
        let tr = runtime.evaluate_transitions(2.5, true, false, false);
        assert!(tr.is_some());
        assert_eq!(runtime.current_state(), "Locomotion");

        let d0 = runtime.extract_root_motion_delta(JointPose {
            translation: Vec3::new(0.0, 0.0, 1.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        });
        assert_eq!(d0.delta_translation, Vec3::ZERO);
        let d1 = runtime.extract_root_motion_delta(JointPose {
            translation: Vec3::new(0.0, 0.0, 1.25),
            rotation: Quat::from_rotation_y(0.1),
            scale: Vec3::ONE,
        });
        assert!((d1.delta_translation.z - 0.25).abs() < 1.0e-5);
        assert!(d1.delta_rotation.angle_between(Quat::from_rotation_y(0.1)) < 1.0e-4);
    }

    #[test]
    fn inertial_pose_blender_decays_90deg_and_400mm_step_smoothly_without_pop() {
        let prev = vec![JointPose {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }];
        let target = vec![JointPose {
            translation: Vec3::new(0.40, 0.0, 0.0), // 400 mm discontinuity
            rotation: Quat::from_rotation_y(90.0_f32.to_radians()), // 90 deg discontinuity
            scale: Vec3::ONE,
        }];

        let dt = 1.0 / 60.0;
        let mut blender = InertialPoseBlender::new(1);
        blender.trigger_transition(&prev, &prev, &target, dt, 0.26);
        assert!(blender.is_active());

        let mut last = prev[0];
        let mut max_step_deg = 0.0f32;
        let mut max_step_mm = 0.0f32;

        // Step for 0.30 s (18 ticks at 60 Hz)
        for _ in 0..18 {
            let out = blender.apply(&target, dt);
            assert_eq!(out.len(), 1);
            let cur = out[0];
            assert!(cur.translation.is_finite());
            assert!(cur.rotation.is_finite());
            assert!(cur.scale.is_finite());

            let step_mm = (cur.translation - last.translation).length() * 1000.0;
            let step_deg = last.rotation.angle_between(cur.rotation).to_degrees();
            max_step_mm = max_step_mm.max(step_mm);
            max_step_deg = max_step_deg.max(step_deg);
            last = cur;
        }

        assert!(
            max_step_deg < 18.0,
            "expected smooth rotational decay (< 18 deg/tick), got {max_step_deg:.3} deg"
        );
        assert!(
            max_step_mm < 45.0,
            "expected smooth translational decay (< 45 mm/tick), got {max_step_mm:.3} mm"
        );

        let residual_mm = (last.translation - target[0].translation).length() * 1000.0;
        let residual_deg = last.rotation.angle_between(target[0].rotation).to_degrees();
        assert!(
            residual_deg < 1.0,
            "expected convergence within 0.30s (< 1 deg), got {residual_deg:.3} deg"
        );
        assert!(
            residual_mm < 2.0,
            "expected convergence within 0.30s (< 2 mm), got {residual_mm:.3} mm"
        );
        assert!(!blender.is_active());
    }
}
