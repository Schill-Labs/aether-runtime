//! AAA Animation Editor Core Engine for AetherEngine.
//!
//! Pure-Rust (`glam`-only) skeletal animation authoring, procedural rig & clip presets,
//! 2D locomotion blend spaces, state machine transitions with inertialization, layered &
//! additive bone masks, analytical Two-Bone / FABRIK / FootLock / LookAt IK constraints,
//! cross-rig auto-retargeting (Mixamo, UE5 Mannequin, Unity Humanoid, glTF), 52-channel
//! ARKit/FACS facial rig controls, and frame-accurate `AnimNotify` timelines.

use crate::animation::{
    AnimChannel, AnimationClip, ChannelValues, GpuPoseOutput, Interpolation, Joint, JointPose,
    RootMotionDelta, Skeleton,
};
use crate::character_ai::{MorphTargetRig, FACS_CHANNELS};
use crate::motion::{
    solve_fabrik, solve_two_bone_ik, Inertializer, MotionDatabase, MotionFeature, MotionMatcher,
    PhysicalHitReaction,
};
use crate::scene::CompareOp;
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use std::f32::consts::TAU;

/// All built-in AAA character & weapon rig presets supported by [`AnimEditorState::load_preset`].
pub const VALID_PRESETS: [&str; 6] = [
    "biped_shooter",
    "action_rpg_hero",
    "open_world_survival",
    "quadruped_creature",
    "mech_biped",
    "fps_arms_weapon",
];

/// Convenience alias for [`LayerMask`] when importing from the crate root alongside `character_ai::LayerMask`.
pub type AnimLayerMask = LayerMask;

// ============================================================================
// Public Data Model
// ============================================================================

/// Frame-accurate animation event marker attached to a clip timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimNotify {
    pub id: u32,
    pub time: f32,
    pub event: String,
    pub payload: String,
}

/// Single clip sample point in a 2D locomotion or stance blend space.
#[derive(Clone, Debug, PartialEq)]
pub struct BlendSample2D {
    pub clip_name: String,
    pub x: f32,
    pub y: f32,
}

/// 2D parameter-driven blend space using smooth normalized inverse-distance weighting.
#[derive(Clone, Debug, PartialEq)]
pub struct BlendSpace2D {
    pub name: String,
    pub param_x: String,
    pub param_y: String,
    pub samples: Vec<BlendSample2D>,
}

impl BlendSpace2D {
    /// Evaluate smooth inverse-distance weights at `(x, y)`, normalized to sum to `1.0`.
    /// Duplicate clip names in `samples` are accumulated into a single entry while preserving order.
    pub fn evaluate_weights(&self, x: f32, y: f32) -> Vec<(String, f32)> {
        if self.samples.is_empty() {
            return Vec::new();
        }
        let mut raw: Vec<(&str, f32)> = Vec::with_capacity(self.samples.len());
        let mut exact_indices: Vec<usize> = Vec::new();
        for (idx, s) in self.samples.iter().enumerate() {
            let dx = x - s.x;
            let dy = y - s.y;
            let d2 = dx * dx + dy * dy;
            if d2 < 1.0e-8 {
                exact_indices.push(idx);
            }
            raw.push((&s.clip_name, d2));
        }

        let mut merged: Vec<(String, f32)> = Vec::with_capacity(self.samples.len());
        let mut push_weight = |clip: &str, w: f32| {
            if let Some(entry) = merged.iter_mut().find(|(n, _)| n == clip) {
                entry.1 += w;
            } else {
                merged.push((clip.to_string(), w));
            }
        };

        if !exact_indices.is_empty() {
            let w_exact = 1.0 / exact_indices.len() as f32;
            for (idx, s) in self.samples.iter().enumerate() {
                let w = if exact_indices.contains(&idx) {
                    w_exact
                } else {
                    0.0
                };
                push_weight(&s.clip_name, w);
            }
            return merged;
        }

        let mut sum = 0.0f32;
        let weights: Vec<f32> = raw
            .iter()
            .map(|&(_, d2)| {
                let w = 1.0 / d2.max(1.0e-8);
                sum += w;
                w
            })
            .collect();
        let inv_sum = if sum > 1.0e-12 { 1.0 / sum } else { 0.0 };
        for (s, w) in self.samples.iter().zip(weights) {
            push_weight(&s.clip_name, w * inv_sum);
        }
        merged
    }
}

/// State node inside the animation state machine graph.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimStateNode {
    pub name: String,
    pub clip_name: String,
    pub blend_space: Option<String>,
    pub looping: bool,
    pub speed: f32,
    pub editor_pos: [f32; 2],
}

/// Directed conditional transition edge between two animation states.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimEdge {
    pub from: String,
    pub to: String,
    pub param: String,
    pub op: CompareOp,
    pub threshold: f32,
    pub duration_s: f32,
    pub exit_time: Option<f32>,
    pub inertialize: bool,
}

/// Per-bone masked override or additive animation layer.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerMask {
    pub name: String,
    pub additive: bool,
    pub weight: f32,
    pub clip_name: String,
    pub bone_weights: Vec<f32>,
}

impl LayerMask {
    /// Construct a hierarchical bone mask selecting `root_bone` and all its descendants.
    pub fn from_bone_branch(
        name: impl Into<String>,
        clip_name: impl Into<String>,
        skeleton: &Skeleton,
        root_bone: usize,
        weight: f32,
    ) -> Self {
        let n = skeleton.joints.len();
        let mut bone_weights = vec![0.0f32; n];
        if root_bone < n {
            bone_weights[root_bone] = 1.0;
            for _ in 0..n {
                let mut changed = false;
                for i in 0..n {
                    if bone_weights[i] == 0.0 {
                        if let Some(p) = skeleton.joints[i].parent {
                            if p < n && bone_weights[p] > 0.0 {
                                bone_weights[i] = 1.0;
                                changed = true;
                            }
                        }
                    }
                }
                if !changed {
                    break;
                }
            }
        }
        Self {
            name: name.into(),
            additive: false,
            weight: weight.clamp(0.0, 1.0),
            clip_name: clip_name.into(),
            bone_weights,
        }
    }
}

/// Solver configuration for a procedural Inverse Kinematics constraint.
#[derive(Clone, Debug, PartialEq)]
pub enum IkConstraintKind {
    TwoBone {
        root_bone: usize,
        mid_bone: usize,
        end_bone: usize,
        pole: [f32; 3],
    },
    Fabrik {
        chain: Vec<usize>,
        iterations: u32,
    },
    FootLock {
        hip_bone: usize,
        knee_bone: usize,
        foot_bone: usize,
        ground_y: f32,
    },
    LookAt {
        head_bone: usize,
        max_yaw_deg: f32,
        max_pitch_deg: f32,
    },
}

/// Named IK constraint slot in the animation rig.
#[derive(Clone, Debug, PartialEq)]
pub struct IkConstraintSpec {
    pub name: String,
    pub enabled: bool,
    pub weight: f32,
    pub target: [f32; 3],
    pub kind: IkConstraintKind,
}

/// Result of auto-mapping an external rig's bone list onto the active skeleton.
#[derive(Clone, Debug, PartialEq)]
pub struct RetargetMapping {
    pub source_rig_detected: String,
    /// `(source_bone_name, target_bone_name, target_bone_index)`.
    pub mapped_bones: Vec<(String, String, usize)>,
    pub unmapped_bones: Vec<String>,
    pub confidence: f32,
}

/// Evaluated joint transform ready for 3D viewport rendering and inspector display.
#[derive(Clone, Debug, PartialEq)]
pub struct EvaluatedJoint {
    pub index: usize,
    pub name: String,
    pub parent: Option<usize>,
    pub world_pos: [f32; 3],
    pub local_pos: [f32; 3],
    pub local_rot_deg: [f32; 3],
    pub local_scale: [f32; 3],
}

/// Complete evaluated snapshot of the animation editor at a given timestamp.
#[derive(Clone, Debug, PartialEq)]
pub struct EvaluatedAnimFrame {
    pub preset: String,
    pub active_state: String,
    pub active_clip: String,
    pub time_s: f32,
    pub duration_s: f32,
    pub blend_weights: Vec<(String, f32)>,
    pub fired_notifies: Vec<AnimNotify>,
    pub joints: Vec<EvaluatedJoint>,
    pub ik_targets: Vec<(String, [f32; 3], bool)>,
    pub active_facs: Vec<(String, f32)>,
}

// ============================================================================
// 52-FACS Lip-Sync Curve Ingestion & Sampling (P10)
// ============================================================================

mod serde_weights_52 {
    use super::*;
    use serde::de::{Error as DeError, SeqAccess, Visitor};
    use serde::ser::SerializeSeq;
    use std::fmt;

    pub fn serialize<S>(weights: &[f32; 52], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut seq = serializer.serialize_seq(Some(52))?;
        for w in weights.iter() {
            seq.serialize_element(w)?;
        }
        seq.end()
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<[f32; 52], D::Error>
    where
        D: Deserializer<'de>,
    {
        struct WeightsVisitor;
        impl<'de> Visitor<'de> for WeightsVisitor {
            type Value = [f32; 52];

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an array of 52 f32 FACS weights")
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<[f32; 52], A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut out = [0.0f32; 52];
                for (idx, slot) in out.iter_mut().enumerate() {
                    *slot = seq
                        .next_element()?
                        .ok_or_else(|| DeError::invalid_length(idx, &self))?;
                }
                if seq.next_element::<f32>()?.is_some() {
                    return Err(DeError::custom("expected 52 FACS weights, got > 52"));
                }
                Ok(out)
            }
        }
        deserializer.deserialize_seq(WeightsVisitor)
    }
}

/// Word timing entry emitted by `vo_facs_worker.py` (`faster-whisper`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct FacsWordTiming {
    pub word: String,
    pub start_s: f32,
    pub end_s: f32,
}

/// Single 52-channel ARKit/FACS morph keyframe at timestamp `time_s`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FacsCurveFrame {
    pub time_s: f32,
    #[serde(with = "serde_weights_52")]
    pub weights: [f32; 52],
}

impl Default for FacsCurveFrame {
    fn default() -> Self {
        Self {
            time_s: 0.0,
            weights: [0.0; 52],
        }
    }
}

/// Timed 52-FACS lip-sync curve track with integrated loudness and word alignment metadata.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct FacsCurveTrack {
    pub duration_s: f32,
    pub integrated_lufs: f32,
    pub words: Vec<FacsWordTiming>,
    pub frames: Vec<FacsCurveFrame>,
}

fn parse_finite_f32(val: &serde_json::Value, label: &str) -> Result<f32, String> {
    let f = val
        .as_f64()
        .ok_or_else(|| format!("{label} must be a finite number"))?;
    if !f.is_finite() {
        return Err(format!("{label} must be finite, got {f}"));
    }
    let f32_val = f as f32;
    if !f32_val.is_finite() {
        return Err(format!("{label} overflows f32"));
    }
    Ok(f32_val)
}

impl FacsCurveTrack {
    /// Parse and validate a `vo_facs_worker.py` JSON payload.
    /// Supports both 52-element array weights and `{channel: weight}` object weights,
    /// rejects malformed weight counts (`!= 52`) or non-finite values, and clamps weights to `[0.0, 1.0]`.
    pub fn from_worker_json(json_str: &str) -> Result<Self, String> {
        let root: serde_json::Value = serde_json::from_str(json_str)
            .map_err(|e| format!("failed to parse VO/FACS JSON: {e}"))?;
        let obj = root
            .as_object()
            .ok_or_else(|| "VO/FACS JSON root must be an object".to_string())?;

        let integrated_lufs = match obj.get("integrated_lufs").or_else(|| obj.get("lufs")) {
            Some(v) => parse_finite_f32(v, "integrated_lufs")?,
            None => 0.0,
        };

        let mut words = Vec::new();
        if let Some(words_val) = obj.get("words").or_else(|| obj.get("word_timestamps")) {
            let arr = words_val
                .as_array()
                .ok_or_else(|| "words must be a JSON array".to_string())?;
            for (idx, item) in arr.iter().enumerate() {
                let wobj = item
                    .as_object()
                    .ok_or_else(|| format!("words[{idx}] must be an object"))?;
                let word = wobj
                    .get("word")
                    .or_else(|| wobj.get("text"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| format!("words[{idx}] missing non-empty word text"))?
                    .to_string();
                let start_s = wobj
                    .get("start")
                    .or_else(|| wobj.get("start_s"))
                    .ok_or_else(|| format!("words[{idx}] missing start timestamp"))
                    .and_then(|v| parse_finite_f32(v, &format!("words[{idx}].start")))?;
                let end_s = wobj
                    .get("end")
                    .or_else(|| wobj.get("end_s"))
                    .ok_or_else(|| format!("words[{idx}] missing end timestamp"))
                    .and_then(|v| parse_finite_f32(v, &format!("words[{idx}].end")))?;
                if start_s < 0.0 || end_s < start_s {
                    return Err(format!(
                        "words[{idx}] has invalid timestamp range [{start_s}, {end_s}]"
                    ));
                }
                words.push(FacsWordTiming {
                    word,
                    start_s,
                    end_s,
                });
            }
        }

        let frames_val = obj
            .get("facs_frames")
            .or_else(|| obj.get("frames"))
            .or_else(|| obj.get("keyframes"))
            .ok_or_else(|| "missing facs_frames/frames/keyframes array".to_string())?;
        let frames_arr = frames_val
            .as_array()
            .ok_or_else(|| "facs_frames must be a JSON array".to_string())?;

        let mut frames = Vec::with_capacity(frames_arr.len());
        for (idx, item) in frames_arr.iter().enumerate() {
            let fobj = item
                .as_object()
                .ok_or_else(|| format!("facs_frames[{idx}] must be an object"))?;
            let time_s = fobj
                .get("time")
                .or_else(|| fobj.get("time_s"))
                .ok_or_else(|| format!("facs_frames[{idx}] missing time/time_s"))
                .and_then(|v| parse_finite_f32(v, &format!("facs_frames[{idx}].time")))?;
            if time_s < 0.0 {
                return Err(format!("facs_frames[{idx}].time must be >= 0, got {time_s}"));
            }

            let raw_weights = fobj
                .get("weights")
                .or_else(|| fobj.get("morphs"))
                .ok_or_else(|| format!("facs_frames[{idx}] missing weights/morphs"))?;

            let mut weights = [0.0f32; 52];
            match raw_weights {
                serde_json::Value::Array(arr) => {
                    if arr.len() != 52 {
                        return Err(format!(
                            "facs_frames[{idx}] expected 52 FACS weights, got {}",
                            arr.len()
                        ));
                    }
                    for (w_idx, w_val) in arr.iter().enumerate() {
                        let f = parse_finite_f32(
                            w_val,
                            &format!("facs_frames[{idx}].weights[{w_idx}]"),
                        )?;
                        weights[w_idx] = f.clamp(0.0, 1.0);
                    }
                }
                serde_json::Value::Object(map) => {
                    for (ch_name, w_val) in map {
                        let ch_idx = MorphTargetRig::channel_index(ch_name)
                            .or_else(|| {
                                FACS_CHANNELS
                                    .iter()
                                    .position(|&c| c.eq_ignore_ascii_case(ch_name))
                            })
                            .ok_or_else(|| {
                                format!("facs_frames[{idx}] unknown FACS channel '{ch_name}'")
                            })?;
                        let f = parse_finite_f32(
                            w_val,
                            &format!("facs_frames[{idx}].weights.{ch_name}"),
                        )?;
                        weights[ch_idx] = f.clamp(0.0, 1.0);
                    }
                }
                _ => {
                    return Err(format!(
                        "facs_frames[{idx}].weights must be an array of 52 floats or a channel map"
                    ));
                }
            }

            frames.push(FacsCurveFrame { time_s, weights });
        }

        frames.sort_by(|a, b| a.time_s.total_cmp(&b.time_s));

        let duration_s = match obj.get("duration_s").or_else(|| obj.get("duration")) {
            Some(v) => {
                let d = parse_finite_f32(v, "duration_s")?;
                if d < 0.0 {
                    return Err(format!("duration_s must be >= 0, got {d}"));
                }
                d
            }
            None => {
                let max_frame_t = frames.last().map_or(0.0, |f| f.time_s);
                let max_word_t = words.iter().map(|w| w.end_s).fold(0.0f32, f32::max);
                max_frame_t.max(max_word_t)
            }
        };

        Ok(Self {
            duration_s,
            integrated_lufs,
            words,
            frames,
        })
    }

    /// Sample the 52 FACS weights at `time_s` using linear interpolation between adjacent frames.
    pub fn sample_at(&self, time_s: f32) -> [f32; 52] {
        if self.frames.is_empty() || !time_s.is_finite() {
            return [0.0; 52];
        }
        if self.frames.len() == 1 || time_s <= self.frames[0].time_s {
            return self.frames[0].weights;
        }
        let last = &self.frames[self.frames.len() - 1];
        if time_s >= last.time_s {
            return last.weights;
        }
        let idx = self.frames.partition_point(|f| f.time_s <= time_s);
        let f0 = &self.frames[idx - 1];
        let f1 = &self.frames[idx];
        let dt = f1.time_s - f0.time_s;
        let alpha = if dt > 1.0e-6 {
            ((time_s - f0.time_s) / dt).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut out = [0.0f32; 52];
        for (slot, (&w0, &w1)) in out
            .iter_mut()
            .zip(f0.weights.iter().zip(f1.weights.iter()))
        {
            let v = w0 + (w1 - w0) * alpha;
            *slot = v.clamp(0.0, 1.0);
        }
        out
    }
}

// ============================================================================
// AnimEditorState
// ============================================================================

/// Complete authoring and real-time evaluation state for the AAA Animation Editor.
#[derive(Clone, Debug)]
pub struct AnimEditorState {
    pub preset_name: String,
    pub skeleton: Skeleton,
    pub clips: Vec<AnimationClip>,
    pub clip_notifies: HashMap<String, Vec<AnimNotify>>,
    pub blend_spaces: Vec<BlendSpace2D>,
    pub states: Vec<AnimStateNode>,
    pub transitions: Vec<AnimEdge>,
    pub active_state: String,
    pub active_clip: String,
    pub parameters: HashMap<String, f32>,
    pub layers: Vec<LayerMask>,
    pub ik_constraints: Vec<IkConstraintSpec>,
    pub morph_rig: MorphTargetRig,
    pub imported_morph_names: Vec<String>,
    pub facs_track: Option<FacsCurveTrack>,
    pub playback_time: f32,
    pub playback_speed: f32,
    pub playing: bool,
    pub looping: bool,
    pub selected_bone: usize,

    // Internal playback & transition continuity state
    next_notify_id: u32,
    prev_state: Option<String>,
    prev_state_time: f32,
    transition_elapsed: f32,
    transition_duration: f32,
    inertializer: Inertializer,
    inertializing: bool,
    last_poses: Vec<JointPose>,
    prev_last_poses: Vec<JointPose>,
    last_dt: f32,
    pub motion_matcher: Option<MotionMatcher>,
    pub hit_reaction: PhysicalHitReaction,
}

impl Default for AnimEditorState {
    fn default() -> Self {
        Self::new()
    }
}

impl AnimEditorState {
    /// Create a new AAA animation editor pre-loaded with the `biped_shooter` preset.
    pub fn new() -> Self {
        let mut state = Self {
            preset_name: String::new(),
            skeleton: Skeleton {
                joints: Vec::new(),
                inverse_bind_matrices: Vec::new(),
            },
            clips: Vec::new(),
            clip_notifies: HashMap::new(),
            blend_spaces: Vec::new(),
            states: Vec::new(),
            transitions: Vec::new(),
            active_state: String::new(),
            active_clip: String::new(),
            parameters: HashMap::new(),
            layers: Vec::new(),
            ik_constraints: Vec::new(),
            morph_rig: MorphTargetRig::new(),
            imported_morph_names: Vec::new(),
            facs_track: None,
            playback_time: 0.0,
            playback_speed: 1.0,
            playing: true,
            looping: true,
            selected_bone: 0,
            next_notify_id: 1,
            prev_state: None,
            prev_state_time: 0.0,
            transition_elapsed: 0.0,
            transition_duration: 0.0,
            inertializer: Inertializer::new(1, 0.12),
            inertializing: false,
            last_poses: Vec::new(),
            prev_last_poses: Vec::new(),
            last_dt: 1.0 / 60.0,
            motion_matcher: None,
            hit_reaction: PhysicalHitReaction::new(1),
        };
        let _ = state.load_preset("biped_shooter");
        state
    }

    /// Load one of the 6 built-in AAA rig & animation presets (`VALID_PRESETS`).
    pub fn load_preset(&mut self, preset: &str) -> Result<(), String> {
        let key = preset.trim().to_ascii_lowercase();
        if !VALID_PRESETS.contains(&key.as_str()) {
            return Err(format!(
                "unknown preset '{preset}'; valid presets: {}",
                VALID_PRESETS.join(", ")
            ));
        }

        self.preset_name = key.clone();
        self.clips.clear();
        self.clip_notifies.clear();
        self.blend_spaces.clear();
        self.states.clear();
        self.transitions.clear();
        self.parameters.clear();
        self.layers.clear();
        self.ik_constraints.clear();
        self.morph_rig = MorphTargetRig::new();
        self.imported_morph_names.clear();
        self.facs_track = None;
        self.playback_time = 0.0;
        self.playback_speed = 1.0;
        self.playing = true;
        self.looping = true;
        self.selected_bone = 0;
        self.next_notify_id = 1;
        self.prev_state = None;
        self.prev_state_time = 0.0;
        self.transition_elapsed = 0.0;
        self.transition_duration = 0.0;
        self.inertializing = false;
        self.last_poses.clear();
        self.prev_last_poses.clear();
        self.last_dt = 1.0 / 60.0;

        match key.as_str() {
            "biped_shooter" => self.build_preset_biped_shooter(),
            "action_rpg_hero" => self.build_preset_action_rpg_hero(),
            "open_world_survival" => self.build_preset_open_world_survival(),
            "quadruped_creature" => self.build_preset_quadruped_creature(),
            "mech_biped" => self.build_preset_mech_biped(),
            "fps_arms_weapon" => self.build_preset_fps_arms_weapon(),
            _ => unreachable!(),
        }

        let joint_count = self.skeleton.joints.len().max(1);
        self.inertializer = Inertializer::new(joint_count, 0.12);
        self.hit_reaction = PhysicalHitReaction::new(joint_count);
        self.motion_matcher = None;
        Ok(())
    }

    /// Replace the active rig with an imported skeleton, animation clips (e.g. glTF/Blender NLA),
    /// and morph target channel names.
    pub fn load_imported_rig(
        &mut self,
        name: &str,
        skeleton: Skeleton,
        clips: Vec<AnimationClip>,
        morph_names: Vec<String>,
    ) {
        let trimmed = name.trim();
        self.preset_name = if trimmed.is_empty() {
            "imported_rig".to_string()
        } else {
            trimmed.to_string()
        };
        self.skeleton = skeleton;
        self.clips = clips;
        self.clip_notifies.clear();
        self.blend_spaces.clear();
        self.states.clear();
        self.transitions.clear();
        self.parameters.clear();
        self.layers.clear();
        self.ik_constraints.clear();
        self.morph_rig = MorphTargetRig::new();
        self.imported_morph_names = morph_names;
        self.facs_track = None;
        self.playback_time = 0.0;
        self.playback_speed = 1.0;
        self.playing = true;
        self.looping = true;
        self.selected_bone = 0;
        self.next_notify_id = 1;
        self.prev_state = None;
        self.prev_state_time = 0.0;
        self.transition_elapsed = 0.0;
        self.transition_duration = 0.0;
        self.inertializing = false;
        self.last_poses.clear();
        self.prev_last_poses.clear();
        self.last_dt = 1.0 / 60.0;

        for (idx, clip) in self.clips.iter().enumerate() {
            self.states.push(AnimStateNode {
                name: clip.name.clone(),
                clip_name: clip.name.clone(),
                blend_space: None,
                looping: true,
                speed: 1.0,
                editor_pos: [(idx as f32) * 220.0, 0.0],
            });
        }
        if let Some(first) = self.clips.first() {
            self.active_state = first.name.clone();
            self.active_clip = first.name.clone();
        } else {
            self.active_state.clear();
            self.active_clip.clear();
        }

        let joint_count = self.skeleton.joints.len().max(1);
        self.inertializer = Inertializer::new(joint_count, 0.12);
        self.hit_reaction = PhysicalHitReaction::new(joint_count);
        self.motion_matcher = None;
    }

    // ------------------------------------------------------------------------
    // Authoring API
    // ------------------------------------------------------------------------

    /// Resolve a bone by case-insensitive name or numeric index string.
    pub fn find_bone(&self, name_or_idx: &str) -> Option<usize> {
        let q = name_or_idx.trim();
        if q.is_empty() {
            return None;
        }
        if let Ok(idx) = q.parse::<usize>() {
            if idx < self.skeleton.joints.len() {
                return Some(idx);
            }
        }
        self.skeleton
            .joints
            .iter()
            .position(|j| j.name.eq_ignore_ascii_case(q))
    }

    /// Create a new empty animation clip.
    pub fn create_clip(&mut self, name: &str, duration: f32) -> Result<(), String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("clip name cannot be empty".to_string());
        }
        if !duration.is_finite() || duration <= 0.0 {
            return Err(format!("clip duration must be > 0, got {duration}"));
        }
        if self
            .clips
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(trimmed))
        {
            return Err(format!("clip '{trimmed}' already exists"));
        }
        self.clips.push(AnimationClip {
            name: trimmed.to_string(),
            duration,
            channels: Vec::new(),
            morph_tracks: Vec::new(),
        });
        Ok(())
    }

    /// Insert (sorted by time) or update an existing keyframe within `1e-4`s on a clip channel.
    /// Automatically extends `clip.duration` if `time > clip.duration`.
    #[allow(clippy::too_many_arguments)]
    pub fn set_keyframe(
        &mut self,
        clip_name: &str,
        bone_idx: usize,
        time: f32,
        pos: Option<[f32; 3]>,
        rot_deg: Option<[f32; 3]>,
        scale: Option<[f32; 3]>,
        interp: Interpolation,
    ) -> Result<(), String> {
        if bone_idx >= self.skeleton.joints.len() {
            return Err(format!(
                "bone index {bone_idx} out of bounds (skeleton has {} joints)",
                self.skeleton.joints.len()
            ));
        }
        if !time.is_finite() || time < 0.0 {
            return Err(format!("keyframe time must be finite and >= 0, got {time}"));
        }
        let clip = self
            .clips
            .iter_mut()
            .find(|c| c.name == clip_name)
            .ok_or_else(|| format!("clip '{clip_name}' not found"))?;

        if time > clip.duration {
            clip.duration = time;
        }
        if let Some(p) = pos {
            upsert_translation_key(clip, bone_idx, time, Vec3::from_array(p), interp);
        }
        if let Some(r) = rot_deg {
            upsert_rotation_key(clip, bone_idx, time, euler_deg_to_quat(r), interp);
        }
        if let Some(s) = scale {
            upsert_scale_key(clip, bone_idx, time, Vec3::from_array(s), interp);
        }
        Ok(())
    }

    /// Delete any keyframe(s) on `bone_idx` within `1e-4`s of `time`.
    pub fn delete_keyframe(
        &mut self,
        clip_name: &str,
        bone_idx: usize,
        time: f32,
    ) -> Result<bool, String> {
        if bone_idx >= self.skeleton.joints.len() {
            return Err(format!(
                "bone index {bone_idx} out of bounds (skeleton has {} joints)",
                self.skeleton.joints.len()
            ));
        }
        let clip = self
            .clips
            .iter_mut()
            .find(|c| c.name == clip_name)
            .ok_or_else(|| format!("clip '{clip_name}' not found"))?;

        let mut removed = false;
        for ch in &mut clip.channels {
            if ch.joint_index != bone_idx {
                continue;
            }
            if let Some(pos) = ch.times.iter().position(|&t| (t - time).abs() <= 1.0e-4) {
                ch.times.remove(pos);
                match &mut ch.values {
                    ChannelValues::Translation(v) => {
                        if pos < v.len() {
                            v.remove(pos);
                        }
                    }
                    ChannelValues::Rotation(v) => {
                        if pos < v.len() {
                            v.remove(pos);
                        }
                    }
                    ChannelValues::Scale(v) => {
                        if pos < v.len() {
                            v.remove(pos);
                        }
                    }
                }
                removed = true;
            }
        }
        clip.channels.retain(|ch| !ch.times.is_empty());
        Ok(removed)
    }

    /// Mirror `Left*` <-> `Right*` keyframes across the sagittal X=0 plane at `time`.
    /// Returns the number of bones updated.
    pub fn mirror_pose_lr(&mut self, clip_name: &str, time: f32) -> Result<usize, String> {
        if !time.is_finite() || time < 0.0 {
            return Err(format!("mirror time must be finite and >= 0, got {time}"));
        }
        let clip_idx = self
            .clips
            .iter()
            .position(|c| c.name == clip_name)
            .ok_or_else(|| format!("clip '{clip_name}' not found"))?;

        // Build unique (left_idx, right_idx) pairs from the active skeleton.
        let mut pairs: Vec<(usize, usize)> = Vec::new();
        for (i, j) in self.skeleton.joints.iter().enumerate() {
            if let Some(mirror_name) = mirror_lr_name(&j.name) {
                if let Some(partner) = self
                    .skeleton
                    .joints
                    .iter()
                    .position(|other| other.name == mirror_name)
                {
                    let pair = if i < partner { (i, partner) } else { (partner, i) };
                    if pair.0 != pair.1 && !pairs.contains(&pair) {
                        pairs.push(pair);
                    }
                }
            }
        }
        if pairs.is_empty() {
            return Ok(0);
        }

        let sampled = sample_clip_clamped(&self.clips[clip_idx], &self.skeleton, time);
        let rest = self.skeleton.rest_poses();

        // Snapshot which channel types each pair animates (or needs mirrored).
        type MirroredChannelWrite = (
            usize,
            Option<Vec3>,
            Option<Quat>,
            Option<Vec3>,
            Interpolation,
        );
        let mut writes: Vec<MirroredChannelWrite> = Vec::new();

        for &(a, b) in &pairs {
            let clip = &self.clips[clip_idx];
            let has_t = clip_has_channel(clip, a, 0) || clip_has_channel(clip, b, 0);
            let has_r = clip_has_channel(clip, a, 1) || clip_has_channel(clip, b, 1);
            let has_s = clip_has_channel(clip, a, 2) || clip_has_channel(clip, b, 2);
            if !has_t && !has_r && !has_s {
                continue;
            }
            let interp = clip
                .channels
                .iter()
                .find(|c| c.joint_index == a || c.joint_index == b)
                .map_or(Interpolation::Linear, |c| c.interpolation);

            let pa = sampled[a];
            let pb = sampled[b];
            // Mirror translation relative to rest pose so rest offsets stay anatomically exact.
            let mirror_pos = |src: JointPose, src_rest: JointPose, dst_rest: JointPose| {
                let d = src.translation - src_rest.translation;
                dst_rest.translation + Vec3::new(-d.x, d.y, d.z)
            };
            let mirror_rot = |q: Quat| {
                let qn = q.normalize();
                Quat::from_xyzw(qn.x, -qn.y, -qn.z, qn.w).normalize()
            };

            writes.push((
                a,
                if has_t {
                    Some(mirror_pos(pb, rest[b], rest[a]))
                } else {
                    None
                },
                if has_r { Some(mirror_rot(pb.rotation)) } else { None },
                if has_s { Some(pb.scale) } else { None },
                interp,
            ));
            writes.push((
                b,
                if has_t {
                    Some(mirror_pos(pa, rest[a], rest[b]))
                } else {
                    None
                },
                if has_r { Some(mirror_rot(pa.rotation)) } else { None },
                if has_s { Some(pa.scale) } else { None },
                interp,
            ));
        }

        let clip = &mut self.clips[clip_idx];
        if time > clip.duration {
            clip.duration = time;
        }
        let updated = writes.len();
        for (bone_idx, pos, rot, scale, interp) in writes {
            if let Some(p) = pos {
                upsert_translation_key(clip, bone_idx, time, p, interp);
            }
            if let Some(q) = rot {
                upsert_rotation_key(clip, bone_idx, time, q, interp);
            }
            if let Some(s) = scale {
                upsert_scale_key(clip, bone_idx, time, s, interp);
            }
        }
        Ok(updated)
    }

    /// Add an `AnimNotify` to a clip's timeline. Returns its unique notify ID.
    pub fn add_notify(
        &mut self,
        clip_name: &str,
        time: f32,
        event: &str,
        payload: &str,
    ) -> Result<u32, String> {
        if !self.clips.iter().any(|c| c.name == clip_name) {
            return Err(format!("clip '{clip_name}' not found"));
        }
        if !time.is_finite() || time < 0.0 {
            return Err(format!("notify time must be finite and >= 0, got {time}"));
        }
        if event.trim().is_empty() {
            return Err("notify event name cannot be empty".to_string());
        }
        let id = self.next_notify_id;
        self.next_notify_id += 1;
        let list = self.clip_notifies.entry(clip_name.to_string()).or_default();
        list.push(AnimNotify {
            id,
            time,
            event: event.trim().to_string(),
            payload: payload.to_string(),
        });
        list.sort_by(|a, b| a.time.total_cmp(&b.time));
        Ok(id)
    }

    /// Remove an `AnimNotify` by ID from a clip. Returns `true` if removed.
    pub fn remove_notify(&mut self, clip_name: &str, id: u32) -> bool {
        let Some(list) = self.clip_notifies.get_mut(clip_name) else {
            return false;
        };
        let before = list.len();
        list.retain(|n| n.id != id);
        list.len() < before
    }

    /// Insert or replace a state node in the state machine.
    pub fn add_state(&mut self, node: AnimStateNode) {
        if let Some(existing) = self.states.iter_mut().find(|s| s.name == node.name) {
            *existing = node;
        } else {
            self.states.push(node);
        }
    }

    /// Add a conditional transition edge to the state machine.
    pub fn add_transition(&mut self, edge: AnimEdge) {
        self.transitions.push(edge);
    }

    /// Set a float parameter used by state transitions and 2D blend spaces.
    pub fn set_param(&mut self, name: &str, value: f32) {
        self.parameters.insert(name.to_string(), value);
    }

    /// Insert or replace a 2D blend space by name.
    pub fn set_blend_space(&mut self, bs: BlendSpace2D) {
        if let Some(existing) = self.blend_spaces.iter_mut().find(|b| b.name == bs.name) {
            *existing = bs;
        } else {
            self.blend_spaces.push(bs);
        }
    }

    /// Update an IK constraint's enabled state, world-space target, and/or blend weight.
    pub fn set_ik_target(
        &mut self,
        name: &str,
        enabled: Option<bool>,
        target: Option<[f32; 3]>,
        weight: Option<f32>,
    ) -> Result<(), String> {
        let ik = self
            .ik_constraints
            .iter_mut()
            .find(|c| c.name == name || c.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("IK constraint '{name}' not found"))?;
        if let Some(e) = enabled {
            ik.enabled = e;
        }
        if let Some(t) = target {
            ik.target = t;
            if let IkConstraintKind::FootLock { ground_y, .. } = &mut ik.kind {
                *ground_y = t[1];
            }
        }
        if let Some(w) = weight {
            ik.weight = w.clamp(0.0, 1.0);
        }
        Ok(())
    }

    /// Set one of the 52 ARKit/FACS facial blendshape weights by channel name.
    pub fn set_facs(&mut self, channel: &str, weight: f32) -> Result<(), String> {
        if !weight.is_finite() {
            return Err(format!("FACS weight for '{channel}' must be finite"));
        }
        let idx = MorphTargetRig::channel_index(channel).or_else(|| {
            FACS_CHANNELS
                .iter()
                .position(|&c| c.eq_ignore_ascii_case(channel))
        });
        let Some(ch_idx) = idx else {
            return Err(format!("unknown FACS channel '{channel}'"));
        };
        self.morph_rig.set_weight(ch_idx, weight.clamp(0.0, 1.0));
        Ok(())
    }

    /// Set all 52 ARKit/FACS facial blendshape weights from a dense slice aligned to `FACS_CHANNELS`.
    /// Rejects slices whose length is not 52 or containing non-finite weights.
    pub fn set_facs_array(&mut self, weights: &[f32]) -> Result<(), String> {
        if weights.len() != 52 {
            return Err(format!("expected 52 FACS weights, got {}", weights.len()));
        }
        for (idx, &w) in weights.iter().enumerate() {
            if !w.is_finite() {
                return Err(format!(
                    "FACS weight at channel {idx} ('{}') must be finite",
                    FACS_CHANNELS[idx]
                ));
            }
        }
        for (idx, &w) in weights.iter().enumerate() {
            self.morph_rig.set_weight(idx, w.clamp(0.0, 1.0));
        }
        Ok(())
    }

    /// Attach a timed 52-FACS lip-sync track (e.g. from `vo_facs_worker.py`).
    pub fn load_facs_track(&mut self, track: FacsCurveTrack) {
        self.facs_track = Some(track);
    }

    /// Sample the attached `FacsCurveTrack` (if any) at `time_s` and apply the 52 weights to `morph_rig`.
    pub fn apply_facs_at(&mut self, time_s: f32) {
        if let Some(track) = &self.facs_track {
            let sampled = track.sample_at(time_s);
            for (idx, &w) in sampled.iter().enumerate() {
                self.morph_rig.set_weight(idx, w.clamp(0.0, 1.0));
            }
        }
    }

    /// Sample morph target weights for `target_set` from the active clip's morph tracks
    /// (falling back to `morph_rig`'s FACS mapping when the active clip has no morph tracks).
    pub fn sample_active_morph_weights(
        &self,
        target_set: &crate::morph::MorphTargetSet,
        time_s: f32,
    ) -> Vec<f32> {
        if let Some(clip) = self.clips.iter().find(|c| c.name == self.active_clip) {
            if !clip.morph_tracks.is_empty() {
                return if self.looping {
                    clip.sample_morph_weights_for_set(target_set, time_s)
                } else {
                    clip.sample_morph_weights_for_set_clamped(target_set, time_s)
                };
            }
        }
        self.morph_rig.weights_for_target_set(target_set)
    }

    /// Auto-detect external rig convention (Mixamo, UE5 Mannequin, Unity Humanoid, glTF) and map
    /// its bone names onto the active skeleton.
    pub fn retarget_from_bone_names(&self, source_bones: &[String]) -> RetargetMapping {
        let source_rig_detected = detect_source_rig(source_bones);
        let mut target_by_role: HashMap<&'static str, (String, usize)> = HashMap::new();
        let mut target_by_norm: HashMap<String, (String, usize)> = HashMap::new();
        for (idx, j) in self.skeleton.joints.iter().enumerate() {
            let norm = normalize_bone_token(&j.name);
            target_by_norm.insert(norm.clone(), (j.name.clone(), idx));
            if let Some(role) = canonical_humanoid_role(&norm) {
                target_by_role.entry(role).or_insert((j.name.clone(), idx));
            }
        }

        let mut used_targets = vec![false; self.skeleton.joints.len()];
        let mut mapped_bones: Vec<(String, String, usize)> = Vec::new();
        let mut unmapped_bones: Vec<String> = Vec::new();

        for src in source_bones {
            let norm = normalize_bone_token(src);
            let candidate = canonical_humanoid_role(&norm)
                .and_then(|role| target_by_role.get(role))
                .or_else(|| target_by_norm.get(&norm));

            if let Some((tgt_name, tgt_idx)) = candidate {
                if !used_targets[*tgt_idx] {
                    used_targets[*tgt_idx] = true;
                    mapped_bones.push((src.clone(), tgt_name.clone(), *tgt_idx));
                    continue;
                }
            }
            unmapped_bones.push(src.clone());
        }

        let confidence = if source_bones.is_empty() {
            0.0
        } else {
            (mapped_bones.len() as f32 / source_bones.len() as f32).clamp(0.0, 1.0)
        };

        RetargetMapping {
            source_rig_detected,
            mapped_bones,
            unmapped_bones,
            confidence,
        }
    }

    /// Return Dope Sheet keyframe summary for a clip: `(bone_index, bone_name, sorted_times, interp_str)`.
    pub fn clip_keyframe_summary(
        &self,
        clip_name: &str,
    ) -> Vec<(usize, String, Vec<f32>, String)> {
        let Some(clip) = self.clips.iter().find(|c| c.name == clip_name) else {
            return Vec::new();
        };
        let mut per_bone: HashMap<usize, (Vec<f32>, Interpolation)> = HashMap::new();
        for ch in &clip.channels {
            let entry = per_bone
                .entry(ch.joint_index)
                .or_insert_with(|| (Vec::new(), ch.interpolation));
            for &t in &ch.times {
                if !entry.0.iter().any(|&existing| (existing - t).abs() <= 1.0e-4) {
                    entry.0.push(t);
                }
            }
        }
        let mut rows: Vec<(usize, String, Vec<f32>, String)> = per_bone
            .into_iter()
            .map(|(bone_idx, (mut times, interp))| {
                times.sort_by(|a, b| a.total_cmp(b));
                let bone_name = self
                    .skeleton
                    .joints
                    .get(bone_idx)
                    .map_or_else(|| format!("Bone_{bone_idx}"), |j| j.name.clone());
                let interp_str = match interp {
                    Interpolation::Step => "Step",
                    Interpolation::Linear => "Linear",
                    Interpolation::CubicSpline => "CubicSpline",
                }
                .to_string();
                (bone_idx, bone_name, times, interp_str)
            })
            .collect();
        rows.sort_by_key(|(idx, _, _, _)| *idx);
        rows
    }

    // ------------------------------------------------------------------------
    // Real-Time Evaluation Pipeline
    // ------------------------------------------------------------------------

    /// Evaluate the state machine, 2D blend space or clip, crossfade/inertialization,
    /// masked/additive layers, IK constraints, forward kinematics, notifies, and FACS weights.
    pub fn evaluate(&mut self, time_s: f32, dt_s: f32) -> EvaluatedAnimFrame {
        let (frame, _poses, _rm) = self.evaluate_internal(time_s, dt_s, None);
        frame
    }

    /// Evaluate the state machine and return both the editor frame and GPU-ready
    /// `[[[f32; 4]; 4]]` skinning palette + 52 ARKit FACS morph weights + `RootMotionDelta`.
    pub fn evaluate_gpu_pose(
        &mut self,
        time_s: f32,
        dt_s: f32,
    ) -> (EvaluatedAnimFrame, GpuPoseOutput) {
        let (frame, poses, root_motion) = self.evaluate_internal(time_s, dt_s, None);
        let gpu = GpuPoseOutput {
            bone_matrices: self.skeleton.compute_skin_matrices_gpu(&poses),
            morph_weights: self.morph_rig.weights,
            root_motion,
        };
        (frame, gpu)
    }

    /// Index all clips into a [`MotionMatcher`] for responsive trajectory-driven pose matching.
    pub fn enable_motion_matching(&mut self, sample_dt: f32) {
        let mut db = MotionDatabase::default();
        let left_foot = self.find_bone("LeftFoot").unwrap_or(0);
        let right_foot = self.find_bone("RightFoot").unwrap_or(0);
        for (cid, clip) in self.clips.iter().enumerate() {
            db.build_from_clip(cid, clip, &self.skeleton, 0, left_foot, right_foot, sample_dt);
        }
        let jc = self.skeleton.joints.len().max(1);
        self.motion_matcher = Some(MotionMatcher::new(jc, 0.12, db));
    }

    /// Evaluate using the active [`MotionMatcher`] if enabled (falls back to normal state evaluation).
    pub fn evaluate_motion_matched(
        &mut self,
        query: &MotionFeature,
        dt_s: f32,
    ) -> (EvaluatedAnimFrame, GpuPoseOutput) {
        let dt = dt_s.max(0.0);
        let next_t = self.playback_time + dt;
        let override_poses = if let Some(mm) = &mut self.motion_matcher {
            let poses = mm.step(query, &self.skeleton, &self.clips, dt);
            if let Some(clip) = self.clips.get(mm.current_clip) {
                self.active_clip = clip.name.clone();
            }
            Some(poses)
        } else {
            None
        };
        let (frame, poses, root_motion) =
            self.evaluate_internal(next_t, dt, override_poses);
        let gpu = GpuPoseOutput {
            bone_matrices: self.skeleton.compute_skin_matrices_gpu(&poses),
            morph_weights: self.morph_rig.weights,
            root_motion,
        };
        (frame, gpu)
    }

    fn evaluate_internal(
        &mut self,
        time_s: f32,
        dt_s: f32,
        motion_matched_poses: Option<Vec<JointPose>>,
    ) -> (EvaluatedAnimFrame, Vec<JointPose>, RootMotionDelta) {
        let prev_t = self.playback_time;
        let dt = dt_s.max(0.0);
        let t_in = time_s.max(0.0);
        self.playback_time = t_in;

        // 1. Resolve active state & check conditional state transitions.
        let mut triggered_inertialize = false;
        let current_duration = self.resolve_state_duration(&self.active_state);
        let norm_progress = if current_duration > 1.0e-5 {
            (t_in / current_duration).fract()
        } else {
            1.0
        };
        let mut next_transition: Option<(String, f32, bool)> = None;
        for edge in &self.transitions {
            if edge.from != self.active_state {
                continue;
            }
            if let Some(et) = edge.exit_time {
                if norm_progress < et && t_in < current_duration * et {
                    continue;
                }
            }
            let val = self.parameters.get(&edge.param).copied().unwrap_or(0.0);
            if eval_compare(val, edge.op, edge.threshold)
                && self.states.iter().any(|s| s.name == edge.to)
            {
                next_transition = Some((edge.to.clone(), edge.duration_s.max(0.0), edge.inertialize));
                break;
            }
        }
        if let Some((to_state, dur_s, use_inertialize)) = next_transition {
            self.prev_state = Some(self.active_state.clone());
            self.prev_state_time = t_in;
            self.active_state = to_state;
            self.transition_elapsed = 0.0;
            self.transition_duration = dur_s;
            if let Some(node) = self.states.iter().find(|s| s.name == self.active_state) {
                self.active_clip = node.clip_name.clone();
            }
            triggered_inertialize = use_inertialize;
        }

        // 2. Sample active state (2D blend space or direct clip) or use MotionMatcher poses.
        let (mut poses, blend_weights, dominant_clip, duration_s, state_looping) =
            if let Some(mm_poses) = motion_matched_poses {
                let dur = self
                    .clips
                    .iter()
                    .find(|c| c.name == self.active_clip)
                    .map_or(1.0, |c| c.duration.max(1.0e-4));
                (mm_poses, vec![(self.active_clip.clone(), 1.0)], String::new(), dur, true)
            } else {
                self.sample_state(&self.active_state, t_in)
            };
        if !dominant_clip.is_empty() {
            self.active_clip = dominant_clip;
        }
        let is_looping = self.looping && state_looping;
        let eval_t = if is_looping && duration_s > 1.0e-5 {
            t_in.rem_euclid(duration_s)
        } else {
            t_in.clamp(0.0, duration_s)
        };
        let root_motion = self
            .clips
            .iter()
            .find(|c| c.name == self.active_clip)
            .map(|c| c.extract_root_motion(&self.skeleton, 0, prev_t, t_in, is_looping))
            .unwrap_or_default();

        // 3. Apply state transition crossfade or critically-damped inertialization.
        if triggered_inertialize && !self.last_poses.is_empty() {
            let hl = (self.transition_duration * 0.5).clamp(0.03, 0.5);
            self.inertializer.half_life = hl;
            self.inertializer.trigger_transition(
                &self.last_poses,
                if self.prev_last_poses.is_empty() {
                    &self.last_poses
                } else {
                    &self.prev_last_poses
                },
                &poses,
                self.last_dt.max(1.0 / 60.0),
            );
            self.inertializing = true;
            self.prev_state = None;
        } else if let Some(prev_name) = self.prev_state.clone() {
            self.transition_elapsed += dt;
            if self.transition_duration <= 1.0e-5
                || self.transition_elapsed >= self.transition_duration
            {
                self.prev_state = None;
            } else {
                let alpha = (self.transition_elapsed / self.transition_duration).clamp(0.0, 1.0);
                let (prev_poses, _, _, _, _) =
                    self.sample_state(&prev_name, self.prev_state_time + self.transition_elapsed);
                for (dst, prev) in poses.iter_mut().zip(prev_poses.iter()) {
                    *dst = JointPose::blend(*prev, *dst, alpha);
                }
            }
        }
        if self.inertializing {
            poses = self.inertializer.apply(&poses, dt);
            if self.inertializer.max_position_residual() < 1.0e-4 && dt > 0.0 {
                self.inertializing = false;
            }
        }

        // 4. Apply masked override / additive layers.
        let rest_poses = self.skeleton.rest_poses();
        for layer in &self.layers {
            let lw = layer.weight.clamp(0.0, 1.0);
            if lw <= 1.0e-5 {
                continue;
            }
            let Some(layer_clip) = self.clips.iter().find(|c| c.name == layer.clip_name) else {
                continue;
            };
            let layer_poses = layer_clip.sample(&self.skeleton, t_in);
            for i in 0..poses.len().min(layer_poses.len()) {
                let bw = layer
                    .bone_weights
                    .get(i)
                    .copied()
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0)
                    * lw;
                if bw <= 1.0e-5 {
                    continue;
                }
                if layer.additive {
                    let dp = (layer_poses[i].translation - rest_poses[i].translation) * bw;
                    let delta_q = (layer_poses[i].rotation.normalize()
                        * rest_poses[i].rotation.normalize().conjugate())
                    .normalize();
                    let weighted_q = Quat::IDENTITY.slerp(delta_q, bw);
                    poses[i].translation += dp;
                    poses[i].rotation = (weighted_q * poses[i].rotation.normalize()).normalize();
                    let ds = (layer_poses[i].scale - rest_poses[i].scale) * bw;
                    poses[i].scale += ds;
                } else {
                    poses[i] = JointPose::blend(poses[i], layer_poses[i], bw);
                }
            }
        }

        // Apply physical hit reaction spring overlay before IK.
        self.hit_reaction.step_and_apply(dt, &mut poses);

        // Record pre-IK pose continuity for future inertialized transitions.
        self.prev_last_poses = std::mem::replace(&mut self.last_poses, poses.clone());
        if dt > 1.0e-5 {
            self.last_dt = dt;
        }

        // 5. Solve enabled IK constraints on top of FK world transforms.
        let mut world_mats = compute_world_matrices(&self.skeleton, &poses);
        for spec in &self.ik_constraints {
            if !spec.enabled || spec.weight <= 1.0e-5 {
                continue;
            }
            apply_ik_constraint(&self.skeleton, &mut poses, &mut world_mats, spec);
        }

        // 6. Collect evaluated joints for 3D rendering & inspector.
        let joints: Vec<EvaluatedJoint> = self
            .skeleton
            .joints
            .iter()
            .enumerate()
            .map(|(idx, j)| {
                let lp = poses[idx];
                let wp = world_mats[idx].transform_point3(Vec3::ZERO);
                EvaluatedJoint {
                    index: idx,
                    name: j.name.clone(),
                    parent: j.parent,
                    world_pos: wp.to_array(),
                    local_pos: lp.translation.to_array(),
                    local_rot_deg: quat_to_euler_deg(lp.rotation),
                    local_scale: lp.scale.to_array(),
                }
            })
            .collect();

        // 7. Collect fired AnimNotifies in [prev_t, cur_t].
        let fired_notifies =
            self.collect_fired_notifies(&self.active_clip, t_in, dt, duration_s, is_looping);

        // 8. Collect IK target gizmos & active FACS weights.
        let ik_targets = self
            .ik_constraints
            .iter()
            .map(|c| (c.name.clone(), c.target, c.enabled))
            .collect();
        let active_facs = self
            .morph_rig
            .weights
            .iter()
            .enumerate()
            .filter_map(|(i, &w)| {
                if w > 1.0e-4 {
                    Some((FACS_CHANNELS[i].to_string(), w))
                } else {
                    None
                }
            })
            .collect();

        let frame = EvaluatedAnimFrame {
            preset: self.preset_name.clone(),
            active_state: self.active_state.clone(),
            active_clip: self.active_clip.clone(),
            time_s: eval_t,
            duration_s,
            blend_weights,
            fired_notifies,
            joints,
            ik_targets,
            active_facs,
        };
        (frame, poses, root_motion)
    }

    // ------------------------------------------------------------------------
    // Internal Sampling & Notify Helpers
    // ------------------------------------------------------------------------

    fn resolve_state_duration(&self, state_name: &str) -> f32 {
        if let Some(node) = self.states.iter().find(|s| s.name == state_name) {
            if let Some(clip) = self.clips.iter().find(|c| c.name == node.clip_name) {
                return clip.duration.max(1.0e-4);
            }
        }
        self.clips
            .iter()
            .find(|c| c.name == self.active_clip)
            .map_or(1.0, |c| c.duration.max(1.0e-4))
    }

    fn sample_state(
        &self,
        state_name: &str,
        time_s: f32,
    ) -> (Vec<JointPose>, Vec<(String, f32)>, String, f32, bool) {
        let node = self.states.iter().find(|s| s.name == state_name);
        let speed = node.map_or(1.0, |n| n.speed) * self.playback_speed;
        let looping = node.is_none_or(|n| n.looping);
        let scaled_t = (time_s * speed).max(0.0);

        // BlendSpace2D path
        if let Some(bs_name) = node.and_then(|n| n.blend_space.as_deref()) {
            if let Some(bs) = self.blend_spaces.iter().find(|b| b.name == bs_name) {
                let px = self.parameters.get(&bs.param_x).copied().unwrap_or(0.0);
                let py = self.parameters.get(&bs.param_y).copied().unwrap_or(0.0);
                let weights = bs.evaluate_weights(px, py);
                if !weights.is_empty() {
                    let dominant = weights
                        .iter()
                        .max_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|(n, _)| n.clone())
                        .unwrap_or_default();
                    let dom_dur = self
                        .clips
                        .iter()
                        .find(|c| c.name == dominant)
                        .map_or(1.0, |c| c.duration.max(1.0e-4));
                    let phase = if dom_dur > 1.0e-5 {
                        (scaled_t / dom_dur).rem_euclid(1.0)
                    } else {
                        0.0
                    };
                    let mut accum = self.skeleton.rest_poses();
                    let mut started = false;
                    let mut accum_w = 0.0f32;
                    for (clip_name, w) in &weights {
                        if *w <= 1.0e-5 {
                            continue;
                        }
                        if let Some(clip) = self.clips.iter().find(|c| c.name == *clip_name) {
                            let sample_t = phase * clip.duration;
                            let sampled = clip.sample(&self.skeleton, sample_t);
                            if !started {
                                accum = sampled;
                                accum_w = *w;
                                started = true;
                            } else {
                                accum_w += *w;
                                let alpha = (*w / accum_w).clamp(0.0, 1.0);
                                for (a, b) in accum.iter_mut().zip(sampled.iter()) {
                                    *a = JointPose::blend(*a, *b, alpha);
                                }
                            }
                        }
                    }
                    return (accum, weights, dominant, dom_dur, looping);
                }
            }
        }

        // Single clip path
        let clip_name = node
            .map(|n| n.clip_name.clone())
            .unwrap_or_else(|| self.active_clip.clone());
        if let Some(clip) = self.clips.iter().find(|c| c.name == clip_name) {
            let poses = if looping && self.looping {
                clip.sample(&self.skeleton, scaled_t)
            } else {
                sample_clip_clamped(clip, &self.skeleton, scaled_t)
            };
            return (
                poses,
                vec![(clip.name.clone(), 1.0)],
                clip.name.clone(),
                clip.duration.max(1.0e-4),
                looping,
            );
        }

        (self.skeleton.rest_poses(), Vec::new(), clip_name, 1.0, looping)
    }

    fn collect_fired_notifies(
        &self,
        clip_name: &str,
        time_s: f32,
        dt_s: f32,
        duration_s: f32,
        looping: bool,
    ) -> Vec<AnimNotify> {
        let Some(notifies) = self.clip_notifies.get(clip_name) else {
            return Vec::new();
        };
        if notifies.is_empty() || duration_s <= 1.0e-5 {
            return Vec::new();
        }
        let mut fired = Vec::new();
        if dt_s <= 1.0e-7 {
            let cur = if looping {
                time_s.rem_euclid(duration_s)
            } else {
                time_s.clamp(0.0, duration_s)
            };
            for n in notifies {
                if (n.time - cur).abs() <= 1.0e-4 {
                    fired.push(n.clone());
                }
            }
            return fired;
        }

        if looping {
            if dt_s >= duration_s {
                return notifies.clone();
            }
            let start_raw = time_s - dt_s;
            let a = start_raw.rem_euclid(duration_s);
            let b = time_s.rem_euclid(duration_s);
            let include_zero = start_raw <= 1.0e-6;
            for n in notifies {
                let nt = n.time.clamp(0.0, duration_s);
                let hit = if a <= b {
                    (nt > a && nt <= b) || (include_zero && nt <= 1.0e-6 && b >= 0.0)
                } else {
                    nt > a || nt <= b
                };
                if hit {
                    fired.push(n.clone());
                }
            }
        } else {
            let prev = (time_s - dt_s).max(0.0);
            let cur = time_s.clamp(0.0, duration_s);
            let include_zero = time_s - dt_s <= 1.0e-6;
            for n in notifies {
                if (n.time > prev && n.time <= cur) || (include_zero && n.time <= 1.0e-6 && cur >= 0.0)
                {
                    fired.push(n.clone());
                }
            }
        }
        fired
    }

    // ------------------------------------------------------------------------
    // Preset Builders (6 Complete AAA Rigs)
    // ------------------------------------------------------------------------

    fn build_preset_biped_shooter(&mut self) {
        self.skeleton = build_humanoid_22_skeleton();

        self.clips = vec![
            clip_humanoid_idle("Idle", 2.0, true),
            clip_humanoid_locomotion("Walk", 1.0, 26.0, 32.0, 4.0, 0.03, 18.0),
            clip_humanoid_locomotion("Run", 0.68, 44.0, 58.0, 10.0, 0.055, 32.0),
            clip_humanoid_locomotion("Sprint", 0.52, 58.0, 74.0, 18.0, 0.075, 42.0),
            clip_humanoid_crouch_idle("CrouchIdle", 1.8),
            clip_shooter_ads("AimDownSights", 1.4),
            clip_shooter_fire_recoil("FireRecoil", 0.30),
            clip_shooter_reload("Reload", 1.6),
        ];

        self.blend_spaces.push(BlendSpace2D {
            name: "Locomotion2D".into(),
            param_x: "strafe".into(),
            param_y: "speed".into(),
            samples: vec![
                BlendSample2D { clip_name: "Idle".into(), x: 0.0, y: 0.0 },
                BlendSample2D { clip_name: "Walk".into(), x: 0.0, y: 1.8 },
                BlendSample2D { clip_name: "Run".into(), x: 0.0, y: 4.2 },
                BlendSample2D { clip_name: "Sprint".into(), x: 0.0, y: 7.0 },
                BlendSample2D { clip_name: "Walk".into(), x: -1.8, y: 0.0 },
                BlendSample2D { clip_name: "Walk".into(), x: 1.8, y: 0.0 },
            ],
        });

        self.states = vec![
            AnimStateNode {
                name: "Locomotion".into(),
                clip_name: "Idle".into(),
                blend_space: Some("Locomotion2D".into()),
                looping: true,
                speed: 1.0,
                editor_pos: [120.0, 180.0],
            },
            AnimStateNode {
                name: "Crouch".into(),
                clip_name: "CrouchIdle".into(),
                blend_space: None,
                looping: true,
                speed: 1.0,
                editor_pos: [120.0, 350.0],
            },
            AnimStateNode {
                name: "Aim".into(),
                clip_name: "AimDownSights".into(),
                blend_space: None,
                looping: true,
                speed: 1.0,
                editor_pos: [380.0, 120.0],
            },
            AnimStateNode {
                name: "Fire".into(),
                clip_name: "FireRecoil".into(),
                blend_space: None,
                looping: false,
                speed: 1.0,
                editor_pos: [640.0, 120.0],
            },
            AnimStateNode {
                name: "Reload".into(),
                clip_name: "Reload".into(),
                blend_space: None,
                looping: false,
                speed: 1.0,
                editor_pos: [380.0, 340.0],
            },
        ];

        self.transitions = vec![
            edge("Locomotion", "Crouch", "crouching", CompareOp::Gt, 0.5, 0.18, None, true),
            edge("Crouch", "Locomotion", "crouching", CompareOp::Lt, 0.5, 0.18, None, true),
            edge("Locomotion", "Aim", "aiming", CompareOp::Gt, 0.5, 0.15, None, true),
            edge("Aim", "Locomotion", "aiming", CompareOp::Lt, 0.5, 0.15, None, true),
            edge("Aim", "Fire", "firing", CompareOp::Gt, 0.5, 0.05, None, false),
            edge("Locomotion", "Fire", "firing", CompareOp::Gt, 0.5, 0.05, None, false),
            edge("Fire", "Aim", "firing", CompareOp::Lt, 0.5, 0.12, Some(0.85), true),
            edge("Locomotion", "Reload", "reloading", CompareOp::Gt, 0.5, 0.16, None, true),
            edge("Aim", "Reload", "reloading", CompareOp::Gt, 0.5, 0.16, None, true),
            edge("Reload", "Locomotion", "reloading", CompareOp::Lt, 0.5, 0.18, Some(0.95), true),
        ];

        self.active_state = "Locomotion".into();
        self.active_clip = "Idle".into();
        for &(k, v) in &[
            ("speed", 0.0),
            ("strafe", 0.0),
            ("crouching", 0.0),
            ("aiming", 0.0),
            ("firing", 0.0),
            ("reloading", 0.0),
        ] {
            self.parameters.insert(k.into(), v);
        }

        // Upper-body Aim layer mask (Spine..WeaponSocket active, legs 0.0)
        let mut upper_weights = vec![0.0f32; 22];
        upper_weights[1] = 0.5;
        upper_weights[2] = 0.85;
        for w in &mut upper_weights[3..=13] {
            *w = 1.0;
        }
        self.layers.push(LayerMask {
            name: "UpperBodyAim".into(),
            additive: false,
            weight: 0.0,
            clip_name: "AimDownSights".into(),
            bone_weights: upper_weights,
        });

        self.ik_constraints = vec![
            IkConstraintSpec {
                name: "LeftFootLock".into(),
                enabled: true,
                weight: 1.0,
                target: [-0.11, 0.04, 0.0],
                kind: IkConstraintKind::FootLock {
                    hip_bone: 14,
                    knee_bone: 15,
                    foot_bone: 16,
                    ground_y: 0.04,
                },
            },
            IkConstraintSpec {
                name: "RightFootLock".into(),
                enabled: true,
                weight: 1.0,
                target: [0.11, 0.04, 0.0],
                kind: IkConstraintKind::FootLock {
                    hip_bone: 18,
                    knee_bone: 19,
                    foot_bone: 20,
                    ground_y: 0.04,
                },
            },
            IkConstraintSpec {
                name: "RightHandWeaponIK".into(),
                enabled: false,
                weight: 0.85,
                target: [0.16, 1.24, 0.34],
                kind: IkConstraintKind::TwoBone {
                    root_bone: 10,
                    mid_bone: 11,
                    end_bone: 12,
                    pole: [0.45, 1.05, -0.20],
                },
            },
            IkConstraintSpec {
                name: "HeadLookAt".into(),
                enabled: true,
                weight: 0.65,
                target: [0.0, 1.62, 4.0],
                kind: IkConstraintKind::LookAt {
                    head_bone: 4,
                    max_yaw_deg: 60.0,
                    max_pitch_deg: 35.0,
                },
            },
        ];

        let _ = self.add_notify("Walk", 0.25, "footstep", "left");
        let _ = self.add_notify("Walk", 0.75, "footstep", "right");
        let _ = self.add_notify("Run", 0.17, "footstep", "left_heavy");
        let _ = self.add_notify("Run", 0.51, "footstep", "right_heavy");
        let _ = self.add_notify("Sprint", 0.13, "footstep", "left_sprint");
        let _ = self.add_notify("Sprint", 0.39, "footstep", "right_sprint");
        let _ = self.add_notify("FireRecoil", 0.02, "muzzle_flash", "rifle_556");
        let _ = self.add_notify("FireRecoil", 0.08, "shell_eject", "brass");
        let _ = self.add_notify("Reload", 0.35, "mag_out", "empty_mag");
        let _ = self.add_notify("Reload", 0.95, "mag_in", "fresh_mag");
        let _ = self.add_notify("Reload", 1.30, "bolt_release", "chamber_round");
    }

    fn build_preset_action_rpg_hero(&mut self) {
        self.skeleton = build_humanoid_22_skeleton();

        self.clips = vec![
            clip_humanoid_idle("Idle", 2.2, false),
            clip_humanoid_locomotion("Jog", 0.78, 36.0, 48.0, 8.0, 0.045, 28.0),
            clip_humanoid_locomotion("Sprint", 0.54, 56.0, 72.0, 16.0, 0.07, 44.0),
            clip_rpg_light_attack("LightAttack", 0.65),
            clip_rpg_heavy_slash("HeavySlash", 1.05),
            clip_rpg_dodge_roll("DodgeRoll", 0.75),
            clip_rpg_block_parry("BlockParry", 0.80),
            clip_rpg_jump("Jump", 0.90),
        ];

        self.blend_spaces.push(BlendSpace2D {
            name: "HeroLocomotion".into(),
            param_x: "strafe".into(),
            param_y: "speed".into(),
            samples: vec![
                BlendSample2D { clip_name: "Idle".into(), x: 0.0, y: 0.0 },
                BlendSample2D { clip_name: "Jog".into(), x: 0.0, y: 3.0 },
                BlendSample2D { clip_name: "Sprint".into(), x: 0.0, y: 6.5 },
                BlendSample2D { clip_name: "Jog".into(), x: -2.2, y: 0.0 },
                BlendSample2D { clip_name: "Jog".into(), x: 2.2, y: 0.0 },
            ],
        });

        self.states = vec![
            AnimStateNode {
                name: "Locomotion".into(),
                clip_name: "Idle".into(),
                blend_space: Some("HeroLocomotion".into()),
                looping: true,
                speed: 1.0,
                editor_pos: [120.0, 200.0],
            },
            AnimStateNode {
                name: "LightAttack".into(),
                clip_name: "LightAttack".into(),
                blend_space: None,
                looping: false,
                speed: 1.0,
                editor_pos: [380.0, 80.0],
            },
            AnimStateNode {
                name: "HeavySlash".into(),
                clip_name: "HeavySlash".into(),
                blend_space: None,
                looping: false,
                speed: 1.0,
                editor_pos: [640.0, 80.0],
            },
            AnimStateNode {
                name: "DodgeRoll".into(),
                clip_name: "DodgeRoll".into(),
                blend_space: None,
                looping: false,
                speed: 1.0,
                editor_pos: [380.0, 240.0],
            },
            AnimStateNode {
                name: "BlockParry".into(),
                clip_name: "BlockParry".into(),
                blend_space: None,
                looping: true,
                speed: 1.0,
                editor_pos: [380.0, 380.0],
            },
            AnimStateNode {
                name: "Jump".into(),
                clip_name: "Jump".into(),
                blend_space: None,
                looping: false,
                speed: 1.0,
                editor_pos: [120.0, 380.0],
            },
        ];

        self.transitions = vec![
            edge("Locomotion", "LightAttack", "attack", CompareOp::Gt, 0.5, 0.08, None, true),
            edge("LightAttack", "HeavySlash", "combo", CompareOp::Gt, 0.5, 0.10, Some(0.55), true),
            edge("LightAttack", "Locomotion", "attack", CompareOp::Lt, 0.5, 0.14, Some(0.90), true),
            edge("HeavySlash", "Locomotion", "combo", CompareOp::Lt, 0.5, 0.16, Some(0.92), true),
            edge("Locomotion", "DodgeRoll", "dodge", CompareOp::Gt, 0.5, 0.08, None, true),
            edge("DodgeRoll", "Locomotion", "dodge", CompareOp::Lt, 0.5, 0.14, Some(0.88), true),
            edge("Locomotion", "BlockParry", "blocking", CompareOp::Gt, 0.5, 0.10, None, true),
            edge("BlockParry", "Locomotion", "blocking", CompareOp::Lt, 0.5, 0.12, None, true),
            edge("Locomotion", "Jump", "jumping", CompareOp::Gt, 0.5, 0.08, None, false),
            edge("Jump", "Locomotion", "jumping", CompareOp::Lt, 0.5, 0.12, Some(0.90), true),
        ];

        self.active_state = "Locomotion".into();
        self.active_clip = "Idle".into();
        for &(k, v) in &[
            ("speed", 0.0),
            ("strafe", 0.0),
            ("attack", 0.0),
            ("combo", 0.0),
            ("dodge", 0.0),
            ("blocking", 0.0),
            ("jumping", 0.0),
        ] {
            self.parameters.insert(k.into(), v);
        }

        self.ik_constraints = vec![
            IkConstraintSpec {
                name: "LeftFootLock".into(),
                enabled: true,
                weight: 1.0,
                target: [-0.11, 0.04, 0.0],
                kind: IkConstraintKind::FootLock {
                    hip_bone: 14,
                    knee_bone: 15,
                    foot_bone: 16,
                    ground_y: 0.04,
                },
            },
            IkConstraintSpec {
                name: "RightFootLock".into(),
                enabled: true,
                weight: 1.0,
                target: [0.11, 0.04, 0.0],
                kind: IkConstraintKind::FootLock {
                    hip_bone: 18,
                    knee_bone: 19,
                    foot_bone: 20,
                    ground_y: 0.04,
                },
            },
            IkConstraintSpec {
                name: "HeadLookAt".into(),
                enabled: true,
                weight: 0.6,
                target: [0.0, 1.62, 4.0],
                kind: IkConstraintKind::LookAt {
                    head_bone: 4,
                    max_yaw_deg: 55.0,
                    max_pitch_deg: 30.0,
                },
            },
        ];

        let _ = self.add_notify("Jog", 0.20, "footstep", "left");
        let _ = self.add_notify("Jog", 0.59, "footstep", "right");
        let _ = self.add_notify("Sprint", 0.14, "footstep", "left_sprint");
        let _ = self.add_notify("Sprint", 0.41, "footstep", "right_sprint");
        let _ = self.add_notify("LightAttack", 0.18, "hit_window_start", "sword_arc_light");
        let _ = self.add_notify("LightAttack", 0.40, "hit_window_end", "sword_arc_light");
        let _ = self.add_notify("HeavySlash", 0.34, "hit_window_start", "sword_cleave_heavy");
        let _ = self.add_notify("HeavySlash", 0.68, "hit_window_end", "sword_cleave_heavy");
        let _ = self.add_notify("BlockParry", 0.12, "parry_window", "shield_guard");
    }

    fn build_preset_open_world_survival(&mut self) {
        self.skeleton = build_humanoid_22_skeleton();

        self.clips = vec![
            clip_humanoid_idle("Idle", 2.2, false),
            clip_humanoid_locomotion("Walk", 1.05, 24.0, 30.0, 4.0, 0.03, 18.0),
            clip_humanoid_locomotion("Run", 0.70, 42.0, 56.0, 10.0, 0.055, 34.0),
            clip_survival_climb("Climb", 1.2),
            clip_survival_chop("ChopGather", 1.1),
            clip_survival_swim("Swim", 1.3),
            clip_survival_shiver("ShiverCold", 0.8),
            clip_survival_warm_campfire("WarmCampfire", 2.0),
        ];

        self.blend_spaces.push(BlendSpace2D {
            name: "SurvivalLocomotion".into(),
            param_x: "strafe".into(),
            param_y: "speed".into(),
            samples: vec![
                BlendSample2D { clip_name: "Idle".into(), x: 0.0, y: 0.0 },
                BlendSample2D { clip_name: "Walk".into(), x: 0.0, y: 1.6 },
                BlendSample2D { clip_name: "Run".into(), x: 0.0, y: 4.5 },
            ],
        });

        self.states = vec![
            AnimStateNode {
                name: "Locomotion".into(),
                clip_name: "Idle".into(),
                blend_space: Some("SurvivalLocomotion".into()),
                looping: true,
                speed: 1.0,
                editor_pos: [120.0, 180.0],
            },
            AnimStateNode {
                name: "Swim".into(),
                clip_name: "Swim".into(),
                blend_space: None,
                looping: true,
                speed: 1.0,
                editor_pos: [380.0, 80.0],
            },
            AnimStateNode {
                name: "Climb".into(),
                clip_name: "Climb".into(),
                blend_space: None,
                looping: true,
                speed: 1.0,
                editor_pos: [380.0, 200.0],
            },
            AnimStateNode {
                name: "ChopGather".into(),
                clip_name: "ChopGather".into(),
                blend_space: None,
                looping: true,
                speed: 1.0,
                editor_pos: [380.0, 320.0],
            },
            AnimStateNode {
                name: "ShiverCold".into(),
                clip_name: "ShiverCold".into(),
                blend_space: None,
                looping: true,
                speed: 1.0,
                editor_pos: [120.0, 360.0],
            },
            AnimStateNode {
                name: "WarmCampfire".into(),
                clip_name: "WarmCampfire".into(),
                blend_space: None,
                looping: true,
                speed: 1.0,
                editor_pos: [620.0, 240.0],
            },
        ];

        self.transitions = vec![
            edge("Locomotion", "Swim", "in_water", CompareOp::Gt, 0.5, 0.25, None, true),
            edge("Swim", "Locomotion", "in_water", CompareOp::Lt, 0.5, 0.25, None, true),
            edge("Locomotion", "Climb", "climbing", CompareOp::Gt, 0.5, 0.20, None, true),
            edge("Climb", "Locomotion", "climbing", CompareOp::Lt, 0.5, 0.20, None, true),
            edge("Locomotion", "ChopGather", "chopping", CompareOp::Gt, 0.5, 0.14, None, true),
            edge("ChopGather", "Locomotion", "chopping", CompareOp::Lt, 0.5, 0.16, None, true),
            edge("Locomotion", "ShiverCold", "cold", CompareOp::Gt, 0.7, 0.30, None, true),
            edge("ShiverCold", "Locomotion", "cold", CompareOp::Lt, 0.5, 0.30, None, true),
            edge("ShiverCold", "WarmCampfire", "near_fire", CompareOp::Gt, 0.5, 0.30, None, true),
            edge("Locomotion", "WarmCampfire", "near_fire", CompareOp::Gt, 0.5, 0.30, None, true),
            edge("WarmCampfire", "Locomotion", "near_fire", CompareOp::Lt, 0.5, 0.30, None, true),
        ];

        self.active_state = "Locomotion".into();
        self.active_clip = "Idle".into();
        for &(k, v) in &[
            ("speed", 0.0),
            ("strafe", 0.0),
            ("cold", 0.0),
            ("in_water", 0.0),
            ("climbing", 0.0),
            ("chopping", 0.0),
            ("near_fire", 0.0),
        ] {
            self.parameters.insert(k.into(), v);
        }

        let mut shiver_mask = vec![0.0f32; 22];
        for w in &mut shiver_mask[1..=12] {
            *w = 1.0;
        }
        self.layers.push(LayerMask {
            name: "ColdShiverAdditive".into(),
            additive: true,
            weight: 0.0,
            clip_name: "ShiverCold".into(),
            bone_weights: shiver_mask,
        });

        self.ik_constraints = vec![
            IkConstraintSpec {
                name: "LeftFootLock".into(),
                enabled: true,
                weight: 1.0,
                target: [-0.11, 0.04, 0.0],
                kind: IkConstraintKind::FootLock {
                    hip_bone: 14,
                    knee_bone: 15,
                    foot_bone: 16,
                    ground_y: 0.04,
                },
            },
            IkConstraintSpec {
                name: "RightFootLock".into(),
                enabled: true,
                weight: 1.0,
                target: [0.11, 0.04, 0.0],
                kind: IkConstraintKind::FootLock {
                    hip_bone: 18,
                    knee_bone: 19,
                    foot_bone: 20,
                    ground_y: 0.04,
                },
            },
            IkConstraintSpec {
                name: "HeadLookAt".into(),
                enabled: true,
                weight: 0.5,
                target: [0.0, 1.62, 4.0],
                kind: IkConstraintKind::LookAt {
                    head_bone: 4,
                    max_yaw_deg: 65.0,
                    max_pitch_deg: 35.0,
                },
            },
        ];

        let _ = self.add_notify("Walk", 0.26, "footstep", "snow_boot_l");
        let _ = self.add_notify("Walk", 0.78, "footstep", "snow_boot_r");
        let _ = self.add_notify("ChopGather", 0.52, "axe_impact", "timber");
        let _ = self.add_notify("Swim", 0.40, "water_splash", "stroke");
    }

    fn build_preset_quadruped_creature(&mut self) {
        self.skeleton = build_quadruped_18_skeleton();

        self.clips = vec![
            clip_quadruped_idle("Idle", 2.0),
            clip_quadruped_gait("Trot", 0.85, 28.0, 22.0, 0.04),
            clip_quadruped_gait("Gallop", 0.52, 48.0, 38.0, 0.09),
            clip_quadruped_pounce("Pounce", 0.90),
        ];

        self.blend_spaces.push(BlendSpace2D {
            name: "QuadrupedGait".into(),
            param_x: "turn".into(),
            param_y: "speed".into(),
            samples: vec![
                BlendSample2D { clip_name: "Idle".into(), x: 0.0, y: 0.0 },
                BlendSample2D { clip_name: "Trot".into(), x: 0.0, y: 3.0 },
                BlendSample2D { clip_name: "Gallop".into(), x: 0.0, y: 7.5 },
            ],
        });

        self.states = vec![
            AnimStateNode {
                name: "Locomotion".into(),
                clip_name: "Idle".into(),
                blend_space: Some("QuadrupedGait".into()),
                looping: true,
                speed: 1.0,
                editor_pos: [140.0, 180.0],
            },
            AnimStateNode {
                name: "Pounce".into(),
                clip_name: "Pounce".into(),
                blend_space: None,
                looping: false,
                speed: 1.0,
                editor_pos: [420.0, 180.0],
            },
        ];

        self.transitions = vec![
            edge("Locomotion", "Pounce", "pouncing", CompareOp::Gt, 0.5, 0.10, None, true),
            edge("Pounce", "Locomotion", "pouncing", CompareOp::Lt, 0.5, 0.16, Some(0.90), true),
        ];

        self.active_state = "Locomotion".into();
        self.active_clip = "Idle".into();
        self.parameters.insert("speed".into(), 0.0);
        self.parameters.insert("turn".into(), 0.0);
        self.parameters.insert("pouncing".into(), 0.0);

        self.ik_constraints = vec![
            IkConstraintSpec {
                name: "TailFabrik".into(),
                enabled: false,
                weight: 0.8,
                target: [0.25, 0.82, -0.92],
                kind: IkConstraintKind::Fabrik {
                    chain: vec![7, 8, 9],
                    iterations: 8,
                },
            },
            IkConstraintSpec {
                name: "HeadLookAt".into(),
                enabled: true,
                weight: 0.6,
                target: [0.0, 1.05, 3.0],
                kind: IkConstraintKind::LookAt {
                    head_bone: 5,
                    max_yaw_deg: 50.0,
                    max_pitch_deg: 30.0,
                },
            },
        ];

        let _ = self.add_notify("Trot", 0.21, "footstep", "paw_fl_br");
        let _ = self.add_notify("Trot", 0.64, "footstep", "paw_fr_bl");
        let _ = self.add_notify("Pounce", 0.42, "bite_strike", "jaw_snap");
    }

    fn build_preset_mech_biped(&mut self) {
        self.skeleton = build_mech_14_skeleton();

        self.clips = vec![
            clip_mech_idle("Idle", 2.4),
            clip_mech_stomp_walk("StompWalk", 1.2),
            clip_mech_boost_dash("BoostDash", 0.70),
            clip_mech_salvo_fire("SalvoFire", 0.90),
        ];

        self.blend_spaces.push(BlendSpace2D {
            name: "MechDrive".into(),
            param_x: "turn".into(),
            param_y: "speed".into(),
            samples: vec![
                BlendSample2D { clip_name: "Idle".into(), x: 0.0, y: 0.0 },
                BlendSample2D { clip_name: "StompWalk".into(), x: 0.0, y: 2.5 },
                BlendSample2D { clip_name: "BoostDash".into(), x: 0.0, y: 8.0 },
            ],
        });

        self.states = vec![
            AnimStateNode {
                name: "Locomotion".into(),
                clip_name: "Idle".into(),
                blend_space: Some("MechDrive".into()),
                looping: true,
                speed: 1.0,
                editor_pos: [120.0, 180.0],
            },
            AnimStateNode {
                name: "BoostDash".into(),
                clip_name: "BoostDash".into(),
                blend_space: None,
                looping: true,
                speed: 1.0,
                editor_pos: [380.0, 100.0],
            },
            AnimStateNode {
                name: "SalvoFire".into(),
                clip_name: "SalvoFire".into(),
                blend_space: None,
                looping: false,
                speed: 1.0,
                editor_pos: [380.0, 280.0],
            },
        ];

        self.transitions = vec![
            edge("Locomotion", "BoostDash", "boosting", CompareOp::Gt, 0.5, 0.14, None, true),
            edge("BoostDash", "Locomotion", "boosting", CompareOp::Lt, 0.5, 0.20, None, true),
            edge("Locomotion", "SalvoFire", "firing", CompareOp::Gt, 0.5, 0.08, None, false),
            edge("SalvoFire", "Locomotion", "firing", CompareOp::Lt, 0.5, 0.18, Some(0.90), true),
        ];

        self.active_state = "Locomotion".into();
        self.active_clip = "Idle".into();
        self.parameters.insert("speed".into(), 0.0);
        self.parameters.insert("turn".into(), 0.0);
        self.parameters.insert("boosting".into(), 0.0);
        self.parameters.insert("firing".into(), 0.0);

        self.ik_constraints = vec![
            IkConstraintSpec {
                name: "LeftFootLock".into(),
                enabled: true,
                weight: 1.0,
                target: [-0.51, 0.34, 0.0],
                kind: IkConstraintKind::FootLock {
                    hip_bone: 5,
                    knee_bone: 6,
                    foot_bone: 7,
                    ground_y: 0.34,
                },
            },
            IkConstraintSpec {
                name: "RightFootLock".into(),
                enabled: true,
                weight: 1.0,
                target: [0.51, 0.34, 0.0],
                kind: IkConstraintKind::FootLock {
                    hip_bone: 9,
                    knee_bone: 10,
                    foot_bone: 11,
                    ground_y: 0.34,
                },
            },
            IkConstraintSpec {
                name: "TurretLookAt".into(),
                enabled: true,
                weight: 0.8,
                target: [0.0, 2.85, 8.0],
                kind: IkConstraintKind::LookAt {
                    head_bone: 2,
                    max_yaw_deg: 85.0,
                    max_pitch_deg: 25.0,
                },
            },
        ];

        let _ = self.add_notify("StompWalk", 0.30, "heavy_stomp", "left_hydraulic");
        let _ = self.add_notify("StompWalk", 0.90, "heavy_stomp", "right_hydraulic");
        let _ = self.add_notify("BoostDash", 0.05, "thruster_ignite", "afterburner");
        let _ = self.add_notify("SalvoFire", 0.15, "cannon_fire", "left_autocannon");
        let _ = self.add_notify("SalvoFire", 0.45, "cannon_fire", "right_autocannon");
    }

    fn build_preset_fps_arms_weapon(&mut self) {
        self.skeleton = build_fps_12_skeleton();

        self.clips = vec![
            clip_fps_idle_sway("IdleSway", 2.0),
            clip_fps_ads_in("AdsIn", 0.35),
            clip_fps_fire_kick("FireKick", 0.24),
            clip_fps_tactical_reload("TacticalReload", 1.8),
            clip_fps_inspect("Inspect", 2.4),
        ];

        self.blend_spaces.push(BlendSpace2D {
            name: "FpsStance".into(),
            param_x: "ads".into(),
            param_y: "move_bob".into(),
            samples: vec![
                BlendSample2D { clip_name: "IdleSway".into(), x: 0.0, y: 0.0 },
                BlendSample2D { clip_name: "AdsIn".into(), x: 1.0, y: 0.0 },
            ],
        });

        self.states = vec![
            AnimStateNode {
                name: "IdleSway".into(),
                clip_name: "IdleSway".into(),
                blend_space: Some("FpsStance".into()),
                looping: true,
                speed: 1.0,
                editor_pos: [120.0, 180.0],
            },
            AnimStateNode {
                name: "FireKick".into(),
                clip_name: "FireKick".into(),
                blend_space: None,
                looping: false,
                speed: 1.0,
                editor_pos: [400.0, 80.0],
            },
            AnimStateNode {
                name: "TacticalReload".into(),
                clip_name: "TacticalReload".into(),
                blend_space: None,
                looping: false,
                speed: 1.0,
                editor_pos: [400.0, 220.0],
            },
            AnimStateNode {
                name: "Inspect".into(),
                clip_name: "Inspect".into(),
                blend_space: None,
                looping: false,
                speed: 1.0,
                editor_pos: [400.0, 360.0],
            },
        ];

        self.transitions = vec![
            edge("IdleSway", "FireKick", "firing", CompareOp::Gt, 0.5, 0.03, None, false),
            edge("FireKick", "IdleSway", "firing", CompareOp::Lt, 0.5, 0.08, Some(0.85), true),
            edge("IdleSway", "TacticalReload", "reloading", CompareOp::Gt, 0.5, 0.12, None, true),
            edge("TacticalReload", "IdleSway", "reloading", CompareOp::Lt, 0.5, 0.14, Some(0.95), true),
            edge("IdleSway", "Inspect", "inspecting", CompareOp::Gt, 0.5, 0.16, None, true),
            edge("Inspect", "IdleSway", "inspecting", CompareOp::Lt, 0.5, 0.18, Some(0.95), true),
        ];

        self.active_state = "IdleSway".into();
        self.active_clip = "IdleSway".into();
        for &(k, v) in &[
            ("ads", 0.0),
            ("move_bob", 0.0),
            ("firing", 0.0),
            ("reloading", 0.0),
            ("inspecting", 0.0),
        ] {
            self.parameters.insert(k.into(), v);
        }

        self.ik_constraints = vec![
            IkConstraintSpec {
                name: "LeftHandForegripIK".into(),
                enabled: false,
                weight: 1.0,
                target: [-0.04, 1.34, 0.54],
                kind: IkConstraintKind::TwoBone {
                    root_bone: 1,
                    mid_bone: 2,
                    end_bone: 3,
                    pole: [-0.36, 1.16, 0.18],
                },
            },
            IkConstraintSpec {
                name: "RightHandGripIK".into(),
                enabled: false,
                weight: 1.0,
                target: [0.14, 1.32, 0.44],
                kind: IkConstraintKind::TwoBone {
                    root_bone: 4,
                    mid_bone: 5,
                    end_bone: 6,
                    pole: [0.36, 1.16, 0.18],
                },
            },
        ];

        let _ = self.add_notify("FireKick", 0.02, "muzzle_flash", "fps_rifle");
        let _ = self.add_notify("FireKick", 0.05, "bolt_cycle", "blowback");
        let _ = self.add_notify("TacticalReload", 0.35, "mag_out", "tactical_drop");
        let _ = self.add_notify("TacticalReload", 1.05, "mag_in", "click_lock");
        let _ = self.add_notify("TacticalReload", 1.45, "bolt_release", "slap");
    }
}

// ============================================================================
// Math, FK & IK Solver Helpers
// ============================================================================

fn euler_deg_to_quat(deg: [f32; 3]) -> Quat {
    Quat::from_euler(
        EulerRot::XYZ,
        deg[0].to_radians(),
        deg[1].to_radians(),
        deg[2].to_radians(),
    )
    .normalize()
}

fn quat_to_euler_deg(q: Quat) -> [f32; 3] {
    let (x, y, z) = q.normalize().to_euler(EulerRot::XYZ);
    [x.to_degrees(), y.to_degrees(), z.to_degrees()]
}

fn eval_compare(lhs: f32, op: CompareOp, rhs: f32) -> bool {
    match op {
        CompareOp::Eq => (lhs - rhs).abs() <= 1.0e-4,
        CompareOp::Ne => (lhs - rhs).abs() > 1.0e-4,
        CompareOp::Lt => lhs < rhs,
        CompareOp::Le => lhs <= rhs,
        CompareOp::Gt => lhs > rhs,
        CompareOp::Ge => lhs >= rhs,
    }
}

/// Sample a clip at `time` clamped to `[0, clip.duration]` without wrapping `duration` back to `0`.
fn sample_clip_clamped(clip: &AnimationClip, skeleton: &Skeleton, time: f32) -> Vec<JointPose> {
    let mut poses = skeleton.rest_poses();
    let t = time.clamp(0.0, clip.duration.max(0.0));
    for ch in &clip.channels {
        if ch.joint_index >= poses.len() || ch.times.is_empty() {
            continue;
        }
        let (i0, i1, alpha) = if ch.times.len() == 1 || t <= ch.times[0] {
            (0, 0, 0.0)
        } else {
            let last = ch.times.len() - 1;
            if t >= ch.times[last] {
                (last, last, 0.0)
            } else {
                let mut hi = 1;
                while hi < last && ch.times[hi] < t {
                    hi += 1;
                }
                let lo = hi - 1;
                if ch.interpolation == Interpolation::Step {
                    (lo, lo, 0.0)
                } else {
                    let span = (ch.times[hi] - ch.times[lo]).max(1.0e-6);
                    let u = ((t - ch.times[lo]) / span).clamp(0.0, 1.0);
                    let a = match ch.interpolation {
                        Interpolation::Step => 0.0,
                        Interpolation::Linear => u,
                        Interpolation::CubicSpline => u * u * (3.0 - 2.0 * u),
                    };
                    (lo, hi, a)
                }
            }
        };
        let pose = &mut poses[ch.joint_index];
        match &ch.values {
            ChannelValues::Translation(vals) if !vals.is_empty() => {
                let a = vals[i0.min(vals.len() - 1)];
                let b = vals[i1.min(vals.len() - 1)];
                pose.translation = a.lerp(b, alpha);
            }
            ChannelValues::Rotation(vals) if !vals.is_empty() => {
                let a = vals[i0.min(vals.len() - 1)].normalize();
                let b = vals[i1.min(vals.len() - 1)].normalize();
                pose.rotation = a.slerp(b, alpha);
            }
            ChannelValues::Scale(vals) if !vals.is_empty() => {
                let a = vals[i0.min(vals.len() - 1)];
                let b = vals[i1.min(vals.len() - 1)];
                pose.scale = a.lerp(b, alpha);
            }
            _ => {}
        }
    }
    poses
}

fn compute_world_matrices(skeleton: &Skeleton, local_poses: &[JointPose]) -> Vec<Mat4> {
    skeleton.compute_world_matrices(local_poses)
}

fn align_bone_world_dir(
    skeleton: &Skeleton,
    poses: &mut [JointPose],
    world_mats: &mut Vec<Mat4>,
    parent_idx: usize,
    child_idx: usize,
    desired_child_world: Vec3,
) {
    let p_world = world_mats[parent_idx].transform_point3(Vec3::ZERO);
    let c_world = world_mats[child_idx].transform_point3(Vec3::ZERO);
    let old_dir = (c_world - p_world).normalize_or_zero();
    let new_dir = (desired_child_world - p_world).normalize_or_zero();
    if old_dir.length_squared() < 0.5 || new_dir.length_squared() < 0.5 {
        return;
    }
    let dq_world = Quat::from_rotation_arc(old_dir, new_dir);
    let gp_rot = match skeleton.joints[parent_idx].parent {
        Some(gp) if gp < world_mats.len() => {
            let (_, r, _) = world_mats[gp].to_scale_rotation_translation();
            r.normalize()
        }
        _ => Quat::IDENTITY,
    };
    let dq_local = (gp_rot.conjugate() * dq_world * gp_rot).normalize();
    poses[parent_idx].rotation = (dq_local * poses[parent_idx].rotation.normalize()).normalize();
    *world_mats = compute_world_matrices(skeleton, poses);
}

fn apply_ik_constraint(
    skeleton: &Skeleton,
    poses: &mut [JointPose],
    world_mats: &mut Vec<Mat4>,
    spec: &IkConstraintSpec,
) {
    let n = skeleton.joints.len();
    let w = spec.weight.clamp(0.0, 1.0);
    match &spec.kind {
        IkConstraintKind::TwoBone {
            root_bone,
            mid_bone,
            end_bone,
            pole,
        } => {
            if *root_bone >= n || *mid_bone >= n || *end_bone >= n {
                return;
            }
            let root_p = world_mats[*root_bone].transform_point3(Vec3::ZERO);
            let mid_p = world_mats[*mid_bone].transform_point3(Vec3::ZERO);
            let end_p = world_mats[*end_bone].transform_point3(Vec3::ZERO);
            let l1 = (mid_p - root_p).length().max(1.0e-4);
            let l2 = (end_p - mid_p).length().max(1.0e-4);
            let res = solve_two_bone_ik(
                root_p,
                l1,
                l2,
                Vec3::from_array(spec.target),
                Vec3::from_array(*pole),
            );
            let desired_mid = mid_p.lerp(res.mid_pos, w);
            let desired_end = end_p.lerp(res.end_pos, w);
            align_bone_world_dir(skeleton, poses, world_mats, *root_bone, *mid_bone, desired_mid);
            align_bone_world_dir(skeleton, poses, world_mats, *mid_bone, *end_bone, desired_end);
        }
        IkConstraintKind::FootLock {
            hip_bone,
            knee_bone,
            foot_bone,
            ground_y,
        } => {
            if *hip_bone >= n || *knee_bone >= n || *foot_bone >= n {
                return;
            }
            let hip_p = world_mats[*hip_bone].transform_point3(Vec3::ZERO);
            let knee_p = world_mats[*knee_bone].transform_point3(Vec3::ZERO);
            let foot_p = world_mats[*foot_bone].transform_point3(Vec3::ZERO);
            let l1 = (knee_p - hip_p).length().max(1.0e-4);
            let l2 = (foot_p - knee_p).length().max(1.0e-4);
            // Snap planted or slightly elevated feet onto terrain (upward or downward within leg reach).
            let within_down_reach = (hip_p.y - *ground_y) <= (l1 + l2 + 0.05) && foot_p.y <= *ground_y + 0.35;
            if foot_p.y > *ground_y + 0.08 && !within_down_reach {
                return;
            }
            // Infer forward vs reverse-joint pole direction from rest knee offset.
            let pole_z = if skeleton.joints[*knee_bone].rest_translation.z < -0.05 {
                -0.8
            } else {
                0.8
            };
            let pole = knee_p + Vec3::new(0.0, 0.0, pole_z);
            let target = Vec3::new(foot_p.x, *ground_y, foot_p.z);
            let res = solve_two_bone_ik(hip_p, l1, l2, target, pole);
            let desired_mid = knee_p.lerp(res.mid_pos, w);
            let desired_end = foot_p.lerp(res.end_pos, w);
            align_bone_world_dir(skeleton, poses, world_mats, *hip_bone, *knee_bone, desired_mid);
            align_bone_world_dir(skeleton, poses, world_mats, *knee_bone, *foot_bone, desired_end);
        }
        IkConstraintKind::Fabrik { chain, iterations } => {
            if chain.len() < 2 || chain.iter().any(|&b| b >= n) {
                return;
            }
            let orig: Vec<Vec3> = chain
                .iter()
                .map(|&b| world_mats[b].transform_point3(Vec3::ZERO))
                .collect();
            let mut solved = orig.clone();
            let _ = solve_fabrik(&mut solved, Vec3::from_array(spec.target), (*iterations).max(1), 1.0e-4);
            for seg in 0..chain.len() - 1 {
                let desired_next = orig[seg + 1].lerp(solved[seg + 1], w);
                align_bone_world_dir(
                    skeleton,
                    poses,
                    world_mats,
                    chain[seg],
                    chain[seg + 1],
                    desired_next,
                );
            }
        }
        IkConstraintKind::LookAt {
            head_bone,
            max_yaw_deg,
            max_pitch_deg,
        } => {
            if *head_bone >= n {
                return;
            }
            let head_p = world_mats[*head_bone].transform_point3(Vec3::ZERO);
            let delta = Vec3::from_array(spec.target) - head_p;
            if delta.length_squared() < 1.0e-6 {
                return;
            }
            let horiz = (delta.x * delta.x + delta.z * delta.z).sqrt().max(1.0e-5);
            let yaw = delta
                .x
                .atan2(delta.z)
                .clamp(-max_yaw_deg.to_radians(), max_yaw_deg.to_radians());
            let pitch = (-delta.y)
                .atan2(horiz)
                .clamp(-max_pitch_deg.to_radians(), max_pitch_deg.to_radians());
            let target_local = Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0).normalize();
            poses[*head_bone].rotation = poses[*head_bone]
                .rotation
                .normalize()
                .slerp(target_local, w);
            *world_mats = compute_world_matrices(skeleton, poses);
        }
    }
}

// ============================================================================
// Keyframe & Channel Manipulation Helpers
// ============================================================================

fn clip_has_channel(clip: &AnimationClip, bone_idx: usize, kind: u8) -> bool {
    clip.channels.iter().any(|ch| {
        ch.joint_index == bone_idx
            && matches!(
                (&ch.values, kind),
                (ChannelValues::Translation(_), 0)
                    | (ChannelValues::Rotation(_), 1)
                    | (ChannelValues::Scale(_), 2)
            )
    })
}

fn upsert_translation_key(
    clip: &mut AnimationClip,
    bone_idx: usize,
    time: f32,
    val: Vec3,
    interp: Interpolation,
) {
    if let Some(ch) = clip.channels.iter_mut().find(|c| {
        c.joint_index == bone_idx && matches!(c.values, ChannelValues::Translation(_))
    }) {
        ch.interpolation = interp;
        if let ChannelValues::Translation(vals) = &mut ch.values {
            insert_or_update_key(&mut ch.times, vals, time, val);
        }
    } else {
        clip.channels.push(AnimChannel {
            joint_index: bone_idx,
            interpolation: interp,
            times: vec![time],
            values: ChannelValues::Translation(vec![val]),
        });
    }
}

fn upsert_rotation_key(
    clip: &mut AnimationClip,
    bone_idx: usize,
    time: f32,
    val: Quat,
    interp: Interpolation,
) {
    let q = val.normalize();
    if let Some(ch) = clip.channels.iter_mut().find(|c| {
        c.joint_index == bone_idx && matches!(c.values, ChannelValues::Rotation(_))
    }) {
        ch.interpolation = interp;
        if let ChannelValues::Rotation(vals) = &mut ch.values {
            insert_or_update_key(&mut ch.times, vals, time, q);
        }
    } else {
        clip.channels.push(AnimChannel {
            joint_index: bone_idx,
            interpolation: interp,
            times: vec![time],
            values: ChannelValues::Rotation(vec![q]),
        });
    }
}

fn upsert_scale_key(
    clip: &mut AnimationClip,
    bone_idx: usize,
    time: f32,
    val: Vec3,
    interp: Interpolation,
) {
    if let Some(ch) = clip.channels.iter_mut().find(|c| {
        c.joint_index == bone_idx && matches!(c.values, ChannelValues::Scale(_))
    }) {
        ch.interpolation = interp;
        if let ChannelValues::Scale(vals) = &mut ch.values {
            insert_or_update_key(&mut ch.times, vals, time, val);
        }
    } else {
        clip.channels.push(AnimChannel {
            joint_index: bone_idx,
            interpolation: interp,
            times: vec![time],
            values: ChannelValues::Scale(vec![val]),
        });
    }
}

fn insert_or_update_key<T>(times: &mut Vec<f32>, vals: &mut Vec<T>, time: f32, val: T) {
    if let Some(idx) = times.iter().position(|&t| (t - time).abs() <= 1.0e-4) {
        times[idx] = time;
        vals[idx] = val;
        return;
    }
    let idx = times.partition_point(|&t| t < time);
    times.insert(idx, time);
    vals.insert(idx, val);
}

fn mirror_lr_name(name: &str) -> Option<String> {
    if name.contains("Left") {
        Some(name.replacen("Left", "Right", 1))
    } else if name.contains("Right") {
        Some(name.replacen("Right", "Left", 1))
    } else {
        None
    }
}

// ============================================================================
// Retargeting Helpers (Mixamo, UE5 Mannequin, Unity Humanoid, glTF)
// ============================================================================

fn detect_source_rig(bones: &[String]) -> String {
    if bones
        .iter()
        .any(|b| b.to_ascii_lowercase().starts_with("mixamorig"))
    {
        return "Mixamo".to_string();
    }
    let lower: Vec<String> = bones.iter().map(|b| b.to_ascii_lowercase()).collect();
    if lower.iter().any(|b| {
        b == "spine_01"
            || b == "clavicle_l"
            || b == "upperarm_l"
            || b == "thigh_l"
            || b == "lowerarm_l"
    }) {
        return "UE5_Mannequin".to_string();
    }
    if bones.iter().any(|b| {
        b == "LeftUpperLeg"
            || b == "RightUpperLeg"
            || b == "LeftLowerArm"
            || b == "RightLowerArm"
    }) {
        return "Unity_Humanoid".to_string();
    }
    "glTF_Generic".to_string()
}

fn normalize_bone_token(raw: &str) -> String {
    let mut s = raw.trim().to_ascii_lowercase();
    for prefix in [
        "mixamorig:",
        "mixamorig_",
        "mixamorig",
        "valvebiped.bip01_",
        "bip01_",
        "armature_",
        "def-",
        "org-",
        "jnt_",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.to_string();
            break;
        }
    }
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn canonical_humanoid_role(norm: &str) -> Option<&'static str> {
    match norm {
        "hips" | "pelvis" | "hip" | "root" | "cog" => Some("hips"),
        "spine" | "spine01" | "spine1" | "abdomen" | "waist" => Some("spine"),
        "chest" | "upperchest" | "spine02" | "spine03" | "spine2" | "torso" | "ribcage" => {
            Some("chest")
        }
        "neck" | "neck01" | "neck1" => Some("neck"),
        "head" | "headtop" | "cranium" => Some("head"),

        "leftshoulder" | "claviclel" | "lclavicle" | "shoulderl" | "lshoulder" => {
            Some("left_shoulder")
        }
        "leftarm" | "leftupperarm" | "upperarml" | "lupperarm" | "arml" | "larm" => {
            Some("left_upper_arm")
        }
        "leftforearm" | "leftlowerarm" | "lowerarml" | "llowerarm" | "forearml" | "lforearm" => {
            Some("left_forearm")
        }
        "lefthand" | "handl" | "lhand" | "wristl" | "lwrist" => Some("left_hand"),

        "rightshoulder" | "clavicler" | "rclavicle" | "shoulderr" | "rshoulder" => {
            Some("right_shoulder")
        }
        "rightarm" | "rightupperarm" | "upperarmr" | "rupperarm" | "armr" | "rarm" => {
            Some("right_upper_arm")
        }
        "rightforearm" | "rightlowerarm" | "lowerarmr" | "rlowerarm" | "forearmr" | "rforearm" => {
            Some("right_forearm")
        }
        "righthand" | "handr" | "rhand" | "wristr" | "rwrist" => Some("right_hand"),

        "weaponsocket" | "weaponr" | "ikhandgun" | "weaponroot" => Some("weapon_socket"),

        "leftupleg" | "leftupperleg" | "leftthigh" | "thighl" | "lthigh" | "uplegl" => {
            Some("left_thigh")
        }
        "leftleg" | "leftlowerleg" | "leftshin" | "calfl" | "lcalf" | "shinl" | "lowerlegl" => {
            Some("left_shin")
        }
        "leftfoot" | "footl" | "lfoot" | "anklel" => Some("left_foot"),
        "lefttoebase" | "lefttoe" | "lefttoes" | "balll" | "toel" | "toesl" => Some("left_toe"),

        "rightupleg" | "rightupperleg" | "rightthigh" | "thighr" | "rthigh" | "uplegr" => {
            Some("right_thigh")
        }
        "rightleg" | "rightlowerleg" | "rightshin" | "calfr" | "rcalf" | "shinr" | "lowerlegr" => {
            Some("right_shin")
        }
        "rightfoot" | "footr" | "rfoot" | "ankler" => Some("right_foot"),
        "righttoebase" | "righttoe" | "righttoes" | "ballr" | "toer" | "toesr" => Some("right_toe"),

        _ => None,
    }
}

// ============================================================================
// Skeleton & Procedural Clip Builders
// ============================================================================

fn build_skeleton_from_specs(specs: &[(&str, Option<usize>, [f32; 3])]) -> Skeleton {
    let joints: Vec<Joint> = specs
        .iter()
        .map(|&(name, parent, t)| Joint {
            name: name.to_string(),
            parent,
            rest_translation: Vec3::from_array(t),
            rest_rotation: Quat::IDENTITY,
            rest_scale: Vec3::ONE,
        })
        .collect();
    let temp = Skeleton {
        joints,
        inverse_bind_matrices: vec![Mat4::IDENTITY; specs.len()],
    };
    let rest_world = compute_world_matrices(&temp, &temp.rest_poses());
    let ibms = rest_world.into_iter().map(|m| m.inverse()).collect();
    Skeleton {
        joints: temp.joints,
        inverse_bind_matrices: ibms,
    }
}

fn build_humanoid_22_skeleton() -> Skeleton {
    build_skeleton_from_specs(&[
        ("Hips", None, [0.0, 0.96, 0.0]),            // 0
        ("Spine", Some(0), [0.0, 0.14, 0.0]),        // 1
        ("Chest", Some(1), [0.0, 0.22, 0.0]),        // 2
        ("Neck", Some(2), [0.0, 0.18, 0.0]),         // 3
        ("Head", Some(3), [0.0, 0.14, 0.0]),         // 4
        ("LeftShoulder", Some(2), [-0.08, 0.12, 0.0]),  // 5
        ("LeftUpperArm", Some(5), [-0.12, -0.02, 0.0]), // 6
        ("LeftForearm", Some(6), [-0.02, -0.28, 0.02]), // 7
        ("LeftHand", Some(7), [0.0, -0.26, 0.04]),      // 8
        ("RightShoulder", Some(2), [0.08, 0.12, 0.0]),  // 9
        ("RightUpperArm", Some(9), [0.12, -0.02, 0.0]), // 10
        ("RightForearm", Some(10), [0.02, -0.28, 0.02]),// 11
        ("RightHand", Some(11), [0.0, -0.26, 0.04]),    // 12
        ("WeaponSocket", Some(12), [0.0, -0.04, 0.14]), // 13
        ("LeftThigh", Some(0), [-0.11, -0.04, 0.0]),    // 14
        ("LeftShin", Some(14), [0.0, -0.44, 0.0]),      // 15
        ("LeftFoot", Some(15), [0.0, -0.44, 0.0]),      // 16
        ("LeftToe", Some(16), [0.0, -0.04, 0.14]),      // 17
        ("RightThigh", Some(0), [0.11, -0.04, 0.0]),    // 18
        ("RightShin", Some(18), [0.0, -0.44, 0.0]),     // 19
        ("RightFoot", Some(19), [0.0, -0.44, 0.0]),     // 20
        ("RightToe", Some(20), [0.0, -0.04, 0.14]),     // 21
    ])
}

fn build_quadruped_18_skeleton() -> Skeleton {
    build_skeleton_from_specs(&[
        ("Pelvis", None, [0.0, 0.78, -0.35]),           // 0
        ("Spine1", Some(0), [0.0, 0.03, 0.24]),         // 1
        ("Spine2", Some(1), [0.0, 0.02, 0.24]),         // 2
        ("Spine3", Some(2), [0.0, 0.02, 0.24]),         // 3
        ("Neck", Some(3), [0.0, 0.16, 0.18]),           // 4
        ("Head", Some(4), [0.0, 0.10, 0.20]),           // 5
        ("Jaw", Some(5), [0.0, -0.06, 0.12]),           // 6
        ("Tail1", Some(0), [0.0, 0.02, -0.18]),         // 7
        ("Tail2", Some(7), [0.0, -0.03, -0.20]),        // 8
        ("Tail3", Some(8), [0.0, -0.02, -0.20]),        // 9
        ("FrontLeftUpper", Some(3), [-0.16, -0.12, 0.02]),  // 10
        ("FrontLeftLower", Some(10), [0.0, -0.36, 0.0]),    // 11
        ("FrontRightUpper", Some(3), [0.16, -0.12, 0.02]),  // 12
        ("FrontRightLower", Some(12), [0.0, -0.36, 0.0]),   // 13
        ("BackLeftUpper", Some(0), [-0.16, -0.10, -0.02]),  // 14
        ("BackLeftLower", Some(14), [0.0, -0.34, -0.04]),   // 15
        ("BackRightUpper", Some(0), [0.16, -0.10, -0.02]),  // 16
        ("BackRightLower", Some(16), [0.0, -0.34, -0.04]),  // 17
    ])
}

fn build_mech_14_skeleton() -> Skeleton {
    build_skeleton_from_specs(&[
        ("Pelvis", None, [0.0, 1.85, 0.0]),             // 0
        ("Torso", Some(0), [0.0, 0.45, 0.0]),           // 1
        ("Turret", Some(1), [0.0, 0.55, 0.05]),         // 2
        ("LeftCannon", Some(2), [-0.68, 0.05, 0.35]),   // 3
        ("RightCannon", Some(2), [0.68, 0.05, 0.35]),   // 4
        ("LeftHip", Some(0), [-0.45, -0.15, 0.0]),      // 5
        ("LeftKnee", Some(5), [-0.06, -0.68, -0.25]),   // 6
        ("LeftAnkle", Some(6), [0.0, -0.68, 0.25]),     // 7
        ("LeftFoot", Some(7), [0.0, -0.34, 0.12]),      // 8
        ("RightHip", Some(0), [0.45, -0.15, 0.0]),      // 9
        ("RightKnee", Some(9), [0.06, -0.68, -0.25]),   // 10
        ("RightAnkle", Some(10), [0.0, -0.68, 0.25]),   // 11
        ("RightFoot", Some(11), [0.0, -0.34, 0.12]),    // 12
        ("ThrusterPack", Some(1), [0.0, 0.20, -0.45]),  // 13
    ])
}

fn build_fps_12_skeleton() -> Skeleton {
    build_skeleton_from_specs(&[
        ("CameraRoot", None, [0.0, 1.62, 0.0]),             // 0
        ("LeftUpperArm", Some(0), [-0.24, -0.20, 0.08]),    // 1
        ("LeftForearm", Some(1), [0.06, -0.14, 0.24]),      // 2
        ("LeftHand", Some(2), [0.10, 0.04, 0.22]),          // 3
        ("RightUpperArm", Some(0), [0.24, -0.20, 0.08]),    // 4
        ("RightForearm", Some(4), [-0.06, -0.14, 0.22]),    // 5
        ("RightHand", Some(5), [-0.04, 0.04, 0.20]),        // 6
        ("WeaponRoot", Some(6), [0.0, 0.04, 0.10]),         // 7
        ("WeaponBolt", Some(7), [0.0, 0.05, 0.04]),         // 8
        ("WeaponMag", Some(7), [0.0, -0.12, 0.08]),         // 9
        ("WeaponTrigger", Some(7), [0.0, -0.02, -0.02]),    // 10
        ("Muzzle", Some(7), [0.0, 0.04, 0.46]),             // 11
    ])
}

#[allow(clippy::too_many_arguments)]
fn edge(
    from: &str,
    to: &str,
    param: &str,
    op: CompareOp,
    threshold: f32,
    duration_s: f32,
    exit_time: Option<f32>,
    inertialize: bool,
) -> AnimEdge {
    AnimEdge {
        from: from.to_string(),
        to: to.to_string(),
        param: param.to_string(),
        op,
        threshold,
        duration_s,
        exit_time,
        inertialize,
    }
}

fn rot_ch(joint_index: usize, times: Vec<f32>, degs: &[[f32; 3]], interp: Interpolation) -> AnimChannel {
    AnimChannel {
        joint_index,
        interpolation: interp,
        times,
        values: ChannelValues::Rotation(degs.iter().map(|&d| euler_deg_to_quat(d)).collect()),
    }
}

fn pos_ch(joint_index: usize, times: Vec<f32>, pts: &[[f32; 3]], interp: Interpolation) -> AnimChannel {
    AnimChannel {
        joint_index,
        interpolation: interp,
        times,
        values: ChannelValues::Translation(pts.iter().map(|&p| Vec3::from_array(p)).collect()),
    }
}

fn clip_humanoid_idle(name: &str, dur: f32, rifle_ready: bool) -> AnimationClip {
    let t = vec![0.0, dur * 0.5, dur];
    let mut channels = vec![
        pos_ch(0, t.clone(), &[[0.0, 0.96, 0.0], [0.0, 0.975, 0.0], [0.0, 0.96, 0.0]], Interpolation::CubicSpline),
        rot_ch(1, t.clone(), &[[1.5, 0.0, 0.0], [-1.0, 0.0, 0.0], [1.5, 0.0, 0.0]], Interpolation::CubicSpline),
        rot_ch(2, t.clone(), &[[1.0, 0.0, 0.0], [-2.0, 1.5, 0.0], [1.0, 0.0, 0.0]], Interpolation::CubicSpline),
        rot_ch(4, t.clone(), &[[0.0, -3.0, 0.0], [-1.5, 3.5, 0.0], [0.0, -3.0, 0.0]], Interpolation::CubicSpline),
    ];
    if rifle_ready {
        channels.push(rot_ch(6, t.clone(), &[[-38.0, 22.0, 10.0], [-40.0, 22.0, 10.0], [-38.0, 22.0, 10.0]], Interpolation::CubicSpline));
        channels.push(rot_ch(7, t.clone(), &[[-52.0, 0.0, 0.0], [-54.0, 0.0, 0.0], [-52.0, 0.0, 0.0]], Interpolation::CubicSpline));
        channels.push(rot_ch(10, t.clone(), &[[-32.0, -18.0, -10.0], [-34.0, -18.0, -10.0], [-32.0, -18.0, -10.0]], Interpolation::CubicSpline));
        channels.push(rot_ch(11, t.clone(), &[[-60.0, 0.0, 0.0], [-62.0, 0.0, 0.0], [-60.0, 0.0, 0.0]], Interpolation::CubicSpline));
    } else {
        channels.push(rot_ch(6, t.clone(), &[[4.0, 0.0, 8.0], [6.0, 0.0, 9.5], [4.0, 0.0, 8.0]], Interpolation::CubicSpline));
        channels.push(rot_ch(10, t.clone(), &[[4.0, 0.0, -8.0], [6.0, 0.0, -9.5], [4.0, 0.0, -8.0]], Interpolation::CubicSpline));
    }
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels,
        morph_tracks: Vec::new(),
    }
}

fn clip_humanoid_locomotion(
    name: &str,
    dur: f32,
    thigh_amp: f32,
    knee_amp: f32,
    lean_deg: f32,
    bob_amp: f32,
    arm_amp: f32,
) -> AnimationClip {
    let steps = 8usize;
    let times: Vec<f32> = (0..=steps).map(|i| dur * i as f32 / steps as f32).collect();
    let mut hips_p = Vec::with_capacity(steps + 1);
    let mut hips_r = Vec::with_capacity(steps + 1);
    let mut chest_r = Vec::with_capacity(steps + 1);
    let mut l_thigh = Vec::with_capacity(steps + 1);
    let mut l_shin = Vec::with_capacity(steps + 1);
    let mut l_foot = Vec::with_capacity(steps + 1);
    let mut r_thigh = Vec::with_capacity(steps + 1);
    let mut r_shin = Vec::with_capacity(steps + 1);
    let mut r_foot = Vec::with_capacity(steps + 1);
    let mut l_arm = Vec::with_capacity(steps + 1);
    let mut l_fore = Vec::with_capacity(steps + 1);
    let mut r_arm = Vec::with_capacity(steps + 1);
    let mut r_fore = Vec::with_capacity(steps + 1);

    for i in 0..=steps {
        let ph = (i as f32 / steps as f32) * TAU;
        let s = ph.sin();
        let c = ph.cos();
        let bob = (2.0 * ph).cos() * bob_amp;
        hips_p.push([0.0, 0.96 - bob_amp * 0.5 + bob, 0.0]);
        hips_r.push([lean_deg * 0.35, s * 6.0, c * 2.5]);
        chest_r.push([lean_deg * 0.65, -s * 8.0, -c * 2.0]);

        // Left leg leads on sin > 0; right leg is pi out of phase.
        l_thigh.push([-s * thigh_amp, 0.0, 0.0]);
        l_shin.push([((c + 1.0) * 0.5) * knee_amp, 0.0, 0.0]);
        l_foot.push([s * 12.0, 0.0, 0.0]);

        r_thigh.push([s * thigh_amp, 0.0, 0.0]);
        r_shin.push([((-c + 1.0) * 0.5) * knee_amp, 0.0, 0.0]);
        r_foot.push([-s * 12.0, 0.0, 0.0]);

        // Arms swing opposite to thighs
        l_arm.push([s * arm_amp, 0.0, 6.0]);
        l_fore.push([-(18.0 + (s.max(0.0)) * 28.0), 0.0, 0.0]);
        r_arm.push([-s * arm_amp, 0.0, -6.0]);
        r_fore.push([-(18.0 + ((-s).max(0.0)) * 28.0), 0.0, 0.0]);
    }

    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(0, times.clone(), &hips_p, Interpolation::CubicSpline),
            rot_ch(0, times.clone(), &hips_r, Interpolation::CubicSpline),
            rot_ch(2, times.clone(), &chest_r, Interpolation::CubicSpline),
            rot_ch(6, times.clone(), &l_arm, Interpolation::CubicSpline),
            rot_ch(7, times.clone(), &l_fore, Interpolation::CubicSpline),
            rot_ch(10, times.clone(), &r_arm, Interpolation::CubicSpline),
            rot_ch(11, times.clone(), &r_fore, Interpolation::CubicSpline),
            rot_ch(14, times.clone(), &l_thigh, Interpolation::CubicSpline),
            rot_ch(15, times.clone(), &l_shin, Interpolation::CubicSpline),
            rot_ch(16, times.clone(), &l_foot, Interpolation::CubicSpline),
            rot_ch(18, times.clone(), &r_thigh, Interpolation::CubicSpline),
            rot_ch(19, times.clone(), &r_shin, Interpolation::CubicSpline),
            rot_ch(20, times, &r_foot, Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_humanoid_crouch_idle(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.5, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(0, t.clone(), &[[0.0, 0.64, 0.0], [0.0, 0.655, 0.0], [0.0, 0.64, 0.0]], Interpolation::CubicSpline),
            rot_ch(1, t.clone(), &[[16.0, 0.0, 0.0], [14.0, 0.0, 0.0], [16.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(14, t.clone(), &[[-58.0, 0.0, 0.0], [-56.0, 0.0, 0.0], [-58.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(15, t.clone(), &[[92.0, 0.0, 0.0], [90.0, 0.0, 0.0], [92.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(18, t.clone(), &[[-58.0, 0.0, 0.0], [-56.0, 0.0, 0.0], [-58.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(19, t, &[[92.0, 0.0, 0.0], [90.0, 0.0, 0.0], [92.0, 0.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_shooter_ads(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.5, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            rot_ch(2, t.clone(), &[[6.0, -14.0, 0.0], [5.0, -14.5, 0.0], [6.0, -14.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(4, t.clone(), &[[4.0, 12.0, 8.0], [3.5, 12.0, 8.0], [4.0, 12.0, 8.0]], Interpolation::CubicSpline),
            rot_ch(6, t.clone(), &[[-68.0, 32.0, 10.0], [-69.0, 32.0, 10.0], [-68.0, 32.0, 10.0]], Interpolation::CubicSpline),
            rot_ch(7, t.clone(), &[[-58.0, 0.0, 0.0], [-58.5, 0.0, 0.0], [-58.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(10, t.clone(), &[[-66.0, -24.0, -18.0], [-67.0, -24.0, -18.0], [-66.0, -24.0, -18.0]], Interpolation::CubicSpline),
            rot_ch(11, t, &[[-82.0, 0.0, 0.0], [-82.5, 0.0, 0.0], [-82.0, 0.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_shooter_fire_recoil(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.14, dur * 0.55, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            rot_ch(2, t.clone(), &[[6.0, -12.0, 0.0], [-4.0, -12.0, 0.0], [3.0, -12.0, 0.0], [6.0, -12.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(10, t.clone(), &[[-66.0, -22.0, -16.0], [-80.0, -22.0, -16.0], [-70.0, -22.0, -16.0], [-66.0, -22.0, -16.0]], Interpolation::CubicSpline),
            rot_ch(12, t.clone(), &[[0.0, 0.0, 0.0], [-18.0, 0.0, 0.0], [-4.0, 0.0, 0.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
            pos_ch(13, t, &[[0.0, -0.04, 0.14], [0.0, -0.02, 0.08], [0.0, -0.035, 0.125], [0.0, -0.04, 0.14]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_shooter_reload(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.25, dur * 0.60, dur * 0.82, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            rot_ch(6, t.clone(), &[[-42.0, 22.0, 8.0], [-14.0, 10.0, 18.0], [-56.0, 28.0, 6.0], [-62.0, 20.0, 12.0], [-42.0, 22.0, 8.0]], Interpolation::CubicSpline),
            rot_ch(7, t.clone(), &[[-54.0, 0.0, 0.0], [-92.0, 0.0, 0.0], [-74.0, 0.0, 0.0], [-64.0, 0.0, 0.0], [-54.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(10, t.clone(), &[[-38.0, -18.0, -10.0], [-46.0, -12.0, -24.0], [-44.0, -14.0, -20.0], [-40.0, -18.0, -12.0], [-38.0, -18.0, -10.0]], Interpolation::CubicSpline),
            rot_ch(13, t, &[[0.0, 0.0, 0.0], [0.0, 0.0, 28.0], [0.0, 0.0, 22.0], [0.0, 0.0, 6.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_rpg_light_attack(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.28, dur * 0.52, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            rot_ch(2, t.clone(), &[[4.0, 0.0, 0.0], [8.0, -32.0, 0.0], [12.0, 38.0, 0.0], [4.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(10, t.clone(), &[[-20.0, 0.0, -12.0], [-78.0, -35.0, -35.0], [-22.0, 48.0, 12.0], [-20.0, 0.0, -12.0]], Interpolation::CubicSpline),
            rot_ch(11, t, &[[-28.0, 0.0, 0.0], [-45.0, 0.0, 0.0], [-12.0, 0.0, 0.0], [-28.0, 0.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_rpg_heavy_slash(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.34, dur * 0.62, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(0, t.clone(), &[[0.0, 0.96, 0.0], [0.0, 0.92, -0.06], [0.0, 0.88, 0.14], [0.0, 0.96, 0.0]], Interpolation::CubicSpline),
            rot_ch(2, t.clone(), &[[4.0, 0.0, 0.0], [-14.0, -45.0, -8.0], [24.0, 52.0, 10.0], [4.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(10, t.clone(), &[[-20.0, 0.0, -10.0], [-135.0, -20.0, -25.0], [18.0, 55.0, 15.0], [-20.0, 0.0, -10.0]], Interpolation::CubicSpline),
            rot_ch(6, t, &[[-15.0, 0.0, 10.0], [-110.0, 20.0, 15.0], [12.0, -35.0, 10.0], [-15.0, 0.0, 10.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_rpg_dodge_roll(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.25, dur * 0.55, dur * 0.80, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(0, t.clone(), &[[0.0, 0.96, 0.0], [0.0, 0.55, 0.35], [0.0, 0.48, 0.85], [0.0, 0.72, 1.15], [0.0, 0.96, 0.0]], Interpolation::CubicSpline),
            rot_ch(0, t.clone(), &[[0.0, 0.0, 0.0], [85.0, 0.0, 0.0], [175.0, 0.0, 0.0], [290.0, 0.0, 0.0], [0.0, 0.0, 0.0]], Interpolation::Linear),
            rot_ch(14, t.clone(), &[[0.0, 0.0, 0.0], [-85.0, 0.0, 0.0], [-95.0, 0.0, 0.0], [-45.0, 0.0, 0.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(18, t, &[[0.0, 0.0, 0.0], [-85.0, 0.0, 0.0], [-95.0, 0.0, 0.0], [-45.0, 0.0, 0.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_rpg_block_parry(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.30, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            rot_ch(2, t.clone(), &[[4.0, 12.0, 0.0], [6.0, 18.0, 0.0], [4.0, 12.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(6, t.clone(), &[[-68.0, 38.0, 22.0], [-74.0, 44.0, 26.0], [-68.0, 38.0, 22.0]], Interpolation::CubicSpline),
            rot_ch(7, t, &[[-82.0, 0.0, 0.0], [-88.0, 0.0, 0.0], [-82.0, 0.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_rpg_jump(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.22, dur * 0.55, dur * 0.85, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(0, t.clone(), &[[0.0, 0.96, 0.0], [0.0, 0.78, 0.0], [0.0, 1.56, 0.0], [0.0, 0.82, 0.0], [0.0, 0.96, 0.0]], Interpolation::CubicSpline),
            rot_ch(14, t.clone(), &[[0.0, 0.0, 0.0], [-36.0, 0.0, 0.0], [-28.0, 0.0, 0.0], [-42.0, 0.0, 0.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(15, t.clone(), &[[0.0, 0.0, 0.0], [62.0, 0.0, 0.0], [45.0, 0.0, 0.0], [72.0, 0.0, 0.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(18, t.clone(), &[[0.0, 0.0, 0.0], [-36.0, 0.0, 0.0], [-14.0, 0.0, 0.0], [-42.0, 0.0, 0.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(19, t, &[[0.0, 0.0, 0.0], [62.0, 0.0, 0.0], [28.0, 0.0, 0.0], [72.0, 0.0, 0.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_survival_climb(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.5, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(0, t.clone(), &[[0.0, 0.96, 0.0], [0.0, 1.06, 0.04], [0.0, 0.96, 0.0]], Interpolation::CubicSpline),
            rot_ch(6, t.clone(), &[[-138.0, 0.0, 12.0], [-64.0, 0.0, 12.0], [-138.0, 0.0, 12.0]], Interpolation::CubicSpline),
            rot_ch(10, t.clone(), &[[-64.0, 0.0, -12.0], [-138.0, 0.0, -12.0], [-64.0, 0.0, -12.0]], Interpolation::CubicSpline),
            rot_ch(14, t.clone(), &[[-20.0, 0.0, 0.0], [-74.0, 0.0, 0.0], [-20.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(18, t, &[[-74.0, 0.0, 0.0], [-20.0, 0.0, 0.0], [-74.0, 0.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_survival_chop(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.36, dur * 0.52, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            rot_ch(2, t.clone(), &[[4.0, 0.0, 0.0], [-18.0, -24.0, 0.0], [26.0, 22.0, 0.0], [4.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(6, t.clone(), &[[-30.0, 14.0, 8.0], [-128.0, 16.0, 12.0], [-24.0, 22.0, 6.0], [-30.0, 14.0, 8.0]], Interpolation::CubicSpline),
            rot_ch(10, t, &[[-30.0, -14.0, -8.0], [-132.0, -16.0, -12.0], [-24.0, -22.0, -6.0], [-30.0, -14.0, -8.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_survival_swim(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.5, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            rot_ch(0, t.clone(), &[[78.0, 0.0, 0.0], [76.0, 0.0, 0.0], [78.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(6, t.clone(), &[[-145.0, 0.0, 24.0], [-35.0, 0.0, 32.0], [-145.0, 0.0, 24.0]], Interpolation::CubicSpline),
            rot_ch(10, t.clone(), &[[-35.0, 0.0, -32.0], [-145.0, 0.0, -24.0], [-35.0, 0.0, -32.0]], Interpolation::CubicSpline),
            rot_ch(14, t.clone(), &[[18.0, 0.0, 0.0], [-16.0, 0.0, 0.0], [18.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(18, t, &[[-16.0, 0.0, 0.0], [18.0, 0.0, 0.0], [-16.0, 0.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_survival_shiver(name: &str, dur: f32) -> AnimationClip {
    let steps = 8usize;
    let times: Vec<f32> = (0..=steps).map(|i| dur * i as f32 / steps as f32).collect();
    let chest: Vec<[f32; 3]> = (0..=steps)
        .map(|i| [10.0, if i % 2 == 0 { 2.8 } else { -2.8 }, if i % 2 == 0 { 1.8 } else { -1.8 }])
        .collect();
    let l_arm: Vec<[f32; 3]> = (0..=steps)
        .map(|i| [-46.0, 32.0, if i % 2 == 0 { 14.0 } else { 10.0 }])
        .collect();
    let r_arm: Vec<[f32; 3]> = (0..=steps)
        .map(|i| [-46.0, -32.0, if i % 2 == 0 { -14.0 } else { -10.0 }])
        .collect();
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            rot_ch(2, times.clone(), &chest, Interpolation::Linear),
            rot_ch(6, times.clone(), &l_arm, Interpolation::Linear),
            rot_ch(10, times, &r_arm, Interpolation::Linear),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_survival_warm_campfire(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.5, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(0, t.clone(), &[[0.0, 0.68, 0.0], [0.0, 0.70, 0.0], [0.0, 0.68, 0.0]], Interpolation::CubicSpline),
            rot_ch(6, t.clone(), &[[-62.0, 16.0, 8.0], [-66.0, 20.0, 6.0], [-62.0, 16.0, 8.0]], Interpolation::CubicSpline),
            rot_ch(10, t.clone(), &[[-62.0, -16.0, -8.0], [-66.0, -20.0, -6.0], [-62.0, -16.0, -8.0]], Interpolation::CubicSpline),
            rot_ch(14, t.clone(), &[[-52.0, 0.0, 0.0], [-50.0, 0.0, 0.0], [-52.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(18, t, &[[-52.0, 0.0, 0.0], [-50.0, 0.0, 0.0], [-52.0, 0.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_quadruped_idle(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.5, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(0, t.clone(), &[[0.0, 0.78, -0.35], [0.0, 0.80, -0.35], [0.0, 0.78, -0.35]], Interpolation::CubicSpline),
            rot_ch(4, t.clone(), &[[0.0, -6.0, 0.0], [-4.0, 6.0, 0.0], [0.0, -6.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(7, t.clone(), &[[0.0, -14.0, 0.0], [0.0, 14.0, 0.0], [0.0, -14.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(8, t, &[[0.0, -18.0, 0.0], [0.0, 18.0, 0.0], [0.0, -18.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_quadruped_gait(name: &str, dur: f32, limb_amp: f32, spine_amp: f32, bob: f32) -> AnimationClip {
    let steps = 8usize;
    let times: Vec<f32> = (0..=steps).map(|i| dur * i as f32 / steps as f32).collect();
    let mut pelv = Vec::with_capacity(steps + 1);
    let mut sp2 = Vec::with_capacity(steps + 1);
    let mut fl = Vec::with_capacity(steps + 1);
    let mut fr = Vec::with_capacity(steps + 1);
    let mut bl = Vec::with_capacity(steps + 1);
    let mut br = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let ph = (i as f32 / steps as f32) * TAU;
        let s = ph.sin();
        let c = ph.cos();
        pelv.push([0.0, 0.78 + c * bob, -0.35]);
        sp2.push([s * spine_amp * 0.35, 0.0, 0.0]);
        fl.push([s * limb_amp, 0.0, 0.0]);
        fr.push([-s * limb_amp, 0.0, 0.0]);
        bl.push([-s * limb_amp, 0.0, 0.0]);
        br.push([s * limb_amp, 0.0, 0.0]);
    }
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(0, times.clone(), &pelv, Interpolation::CubicSpline),
            rot_ch(2, times.clone(), &sp2, Interpolation::CubicSpline),
            rot_ch(10, times.clone(), &fl, Interpolation::CubicSpline),
            rot_ch(12, times.clone(), &fr, Interpolation::CubicSpline),
            rot_ch(14, times.clone(), &bl, Interpolation::CubicSpline),
            rot_ch(16, times, &br, Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_quadruped_pounce(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.30, dur * 0.62, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(0, t.clone(), &[[0.0, 0.78, -0.35], [0.0, 0.56, -0.45], [0.0, 1.24, 0.10], [0.0, 0.78, -0.35]], Interpolation::CubicSpline),
            rot_ch(0, t.clone(), &[[0.0, 0.0, 0.0], [16.0, 0.0, 0.0], [-24.0, 0.0, 0.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(6, t.clone(), &[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [42.0, 0.0, 0.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(10, t.clone(), &[[0.0, 0.0, 0.0], [32.0, 0.0, 0.0], [-62.0, 0.0, 0.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(12, t, &[[0.0, 0.0, 0.0], [32.0, 0.0, 0.0], [-62.0, 0.0, 0.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_mech_idle(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.5, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(0, t.clone(), &[[0.0, 1.85, 0.0], [0.0, 1.88, 0.0], [0.0, 1.85, 0.0]], Interpolation::CubicSpline),
            rot_ch(2, t, &[[0.0, -8.0, 0.0], [0.0, 8.0, 0.0], [0.0, -8.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_mech_stomp_walk(name: &str, dur: f32) -> AnimationClip {
    let steps = 8usize;
    let times: Vec<f32> = (0..=steps).map(|i| dur * i as f32 / steps as f32).collect();
    let mut pelv = Vec::with_capacity(steps + 1);
    let mut l_hip = Vec::with_capacity(steps + 1);
    let mut r_hip = Vec::with_capacity(steps + 1);
    let mut torso = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let ph = (i as f32 / steps as f32) * TAU;
        let s = ph.sin();
        let c = (2.0 * ph).cos();
        pelv.push([s * 0.06, 1.85 + c * 0.08, 0.0]);
        l_hip.push([-s * 28.0, 0.0, 0.0]);
        r_hip.push([s * 28.0, 0.0, 0.0]);
        torso.push([4.0, -s * 6.0, -s * 3.0]);
    }
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(0, times.clone(), &pelv, Interpolation::CubicSpline),
            rot_ch(1, times.clone(), &torso, Interpolation::CubicSpline),
            rot_ch(5, times.clone(), &l_hip, Interpolation::CubicSpline),
            rot_ch(9, times, &r_hip, Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_mech_boost_dash(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.5, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(0, t.clone(), &[[0.0, 1.72, 0.0], [0.0, 1.78, 0.0], [0.0, 1.72, 0.0]], Interpolation::CubicSpline),
            rot_ch(1, t.clone(), &[[22.0, 0.0, 0.0], [24.0, 0.0, 0.0], [22.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(5, t.clone(), &[[26.0, 0.0, 0.0], [28.0, 0.0, 0.0], [26.0, 0.0, 0.0]], Interpolation::CubicSpline),
            rot_ch(9, t, &[[26.0, 0.0, 0.0], [28.0, 0.0, 0.0], [26.0, 0.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_mech_salvo_fire(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.18, dur * 0.48, dur * 0.65, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(3, t.clone(), &[[-0.68, 0.05, 0.35], [-0.68, 0.05, 0.12], [-0.68, 0.05, 0.35], [-0.68, 0.05, 0.35], [-0.68, 0.05, 0.35]], Interpolation::CubicSpline),
            pos_ch(4, t.clone(), &[[0.68, 0.05, 0.35], [0.68, 0.05, 0.35], [0.68, 0.05, 0.35], [0.68, 0.05, 0.12], [0.68, 0.05, 0.35]], Interpolation::CubicSpline),
            rot_ch(2, t, &[[0.0, 0.0, 0.0], [-4.0, 3.0, 0.0], [0.0, 0.0, 0.0], [-4.0, -3.0, 0.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_fps_idle_sway(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.5, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(7, t.clone(), &[[0.0, 0.04, 0.10], [0.008, 0.048, 0.10], [0.0, 0.04, 0.10]], Interpolation::CubicSpline),
            rot_ch(7, t, &[[0.0, 0.0, -1.2], [0.8, 0.6, 1.2], [0.0, 0.0, -1.2]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_fps_ads_in(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(6, t.clone(), &[[-0.04, 0.04, 0.20], [-0.18, 0.14, 0.16]], Interpolation::CubicSpline),
            rot_ch(7, t, &[[0.0, 0.0, 0.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_fps_fire_kick(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.18, dur * 0.60, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            pos_ch(7, t.clone(), &[[0.0, 0.04, 0.10], [0.0, 0.055, 0.03], [0.0, 0.044, 0.085], [0.0, 0.04, 0.10]], Interpolation::CubicSpline),
            rot_ch(7, t.clone(), &[[0.0, 0.0, 0.0], [-6.5, 0.0, 0.0], [-1.5, 0.0, 0.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
            pos_ch(8, t, &[[0.0, 0.05, 0.04], [0.0, 0.05, -0.05], [0.0, 0.05, 0.04], [0.0, 0.05, 0.04]], Interpolation::Linear),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_fps_tactical_reload(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.25, dur * 0.58, dur * 0.80, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            rot_ch(7, t.clone(), &[[0.0, 0.0, 0.0], [8.0, -14.0, 32.0], [10.0, -12.0, 26.0], [2.0, -4.0, 8.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
            pos_ch(9, t.clone(), &[[0.0, -0.12, 0.08], [0.0, -0.34, 0.08], [0.0, -0.12, 0.08], [0.0, -0.12, 0.08], [0.0, -0.12, 0.08]], Interpolation::CubicSpline),
            pos_ch(8, t, &[[0.0, 0.05, 0.04], [0.0, 0.05, 0.04], [0.0, 0.05, 0.04], [0.0, 0.05, -0.04], [0.0, 0.05, 0.04]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

fn clip_fps_inspect(name: &str, dur: f32) -> AnimationClip {
    let t = vec![0.0, dur * 0.35, dur * 0.70, dur];
    AnimationClip {
        name: name.into(),
        duration: dur,
        channels: vec![
            rot_ch(7, t, &[[0.0, 0.0, 0.0], [12.0, -42.0, 38.0], [6.0, 34.0, -28.0], [0.0, 0.0, 0.0]], Interpolation::CubicSpline),
        ],
        morph_tracks: Vec::new(),
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_new_loads_biped_shooter_and_all_six_presets_load_cleanly() {
        let mut ed = AnimEditorState::new();
        assert_eq!(ed.preset_name, "biped_shooter");
        assert_eq!(ed.skeleton.joints.len(), 22);
        assert_eq!(ed.clips.len(), 8);
        assert_eq!(ed.blend_spaces.len(), 1);
        assert!(!ed.states.is_empty());
        assert!(!ed.transitions.is_empty());
        assert!(!ed.layers.is_empty());
        assert_eq!(ed.ik_constraints.len(), 4);

        let expected = [
            ("biped_shooter", 22, 8),
            ("action_rpg_hero", 22, 8),
            ("open_world_survival", 22, 8),
            ("quadruped_creature", 18, 4),
            ("mech_biped", 14, 4),
            ("fps_arms_weapon", 12, 5),
        ];
        for (preset, joints, clips) in expected {
            ed.load_preset(preset).unwrap();
            assert_eq!(ed.preset_name, preset);
            assert_eq!(ed.skeleton.joints.len(), joints, "preset {preset} joint count");
            assert_eq!(ed.clips.len(), clips, "preset {preset} clip count");
            let frame = ed.evaluate(0.25, 1.0 / 60.0);
            assert_eq!(frame.joints.len(), joints);
            for j in &frame.joints {
                assert!(j.world_pos.iter().all(|v| v.is_finite()));
                assert!(j.local_rot_deg.iter().all(|v| v.is_finite()));
            }
        }
        assert!(ed.load_preset("nonexistent_rig").is_err());
    }

    #[test]
    fn blend_space_2d_inverse_distance_weights_normalize_to_one() {
        let bs = BlendSpace2D {
            name: "Loco".into(),
            param_x: "strafe".into(),
            param_y: "speed".into(),
            samples: vec![
                BlendSample2D { clip_name: "Idle".into(), x: 0.0, y: 0.0 },
                BlendSample2D { clip_name: "Walk".into(), x: 0.0, y: 2.0 },
                BlendSample2D { clip_name: "Run".into(), x: 0.0, y: 5.0 },
                BlendSample2D { clip_name: "StrafeR".into(), x: 2.0, y: 0.0 },
            ],
        };

        // Exact sample match -> weight 1.0
        let exact = bs.evaluate_weights(0.0, 2.0);
        let sum_exact: f32 = exact.iter().map(|(_, w)| w).sum();
        assert!((sum_exact - 1.0).abs() < 1e-5);
        let walk_w = exact.iter().find(|(n, _)| n == "Walk").unwrap().1;
        assert!((walk_w - 1.0).abs() < 1e-5);

        // Midpoint between Idle and Walk -> Walk and Idle dominate smoothly, sum = 1.0
        let mid = bs.evaluate_weights(0.0, 1.0);
        let sum_mid: f32 = mid.iter().map(|(_, w)| w).sum();
        assert!((sum_mid - 1.0).abs() < 1e-5);
        let idle_m = mid.iter().find(|(n, _)| n == "Idle").unwrap().1;
        let walk_m = mid.iter().find(|(n, _)| n == "Walk").unwrap().1;
        let run_m = mid.iter().find(|(n, _)| n == "Run").unwrap().1;
        assert!((idle_m - walk_m).abs() < 1e-5);
        assert!(walk_m > run_m * 5.0);
    }

    #[test]
    fn keyframe_crud_duration_extend_summary_and_lr_mirroring() {
        let mut ed = AnimEditorState::new();
        ed.create_clip("CustomPose", 1.0).unwrap();
        assert!(ed.create_clip("CustomPose", 1.0).is_err());

        let l_arm = ed.find_bone("LeftUpperArm").unwrap();
        let r_arm = ed.find_bone("RightUpperArm").unwrap();
        assert_eq!(ed.find_bone(&l_arm.to_string()), Some(l_arm));
        assert_eq!(ed.find_bone("leftupperarm"), Some(l_arm));

        // Insert out-of-order keyframes and extend duration to 1.5s
        ed.set_keyframe(
            "CustomPose",
            l_arm,
            1.5,
            None,
            Some([30.0, 20.0, 45.0]),
            None,
            Interpolation::CubicSpline,
        )
        .unwrap();
        ed.set_keyframe(
            "CustomPose",
            l_arm,
            0.25,
            None,
            Some([10.0, 15.0, 25.0]),
            None,
            Interpolation::CubicSpline,
        )
        .unwrap();
        let clip = ed.clips.iter().find(|c| c.name == "CustomPose").unwrap();
        assert!((clip.duration - 1.5).abs() < 1e-5);

        // Update existing keyframe within 1e-4s
        ed.set_keyframe(
            "CustomPose",
            l_arm,
            0.25002,
            None,
            Some([12.0, 18.0, 28.0]),
            None,
            Interpolation::Linear,
        )
        .unwrap();

        let summary = ed.clip_keyframe_summary("CustomPose");
        assert_eq!(summary.len(), 1);
        assert_eq!(summary[0].0, l_arm);
        assert_eq!(summary[0].1, "LeftUpperArm");
        assert_eq!(summary[0].2.len(), 2);
        assert_eq!(summary[0].3, "Linear");

        // Mirror L <-> R across X plane at t = 1.5
        let updated = ed.mirror_pose_lr("CustomPose", 1.5).unwrap();
        assert!(updated >= 2);
        let clip_after = ed.clips.iter().find(|c| c.name == "CustomPose").unwrap();
        let sampled = sample_clip_clamped(clip_after, &ed.skeleton, 1.5);
        // Original LeftUpperArm rotation [30, 20, 45] mirrored across X plane -> RightUpperArm has X same, Y/Z flipped!
        let orig_q = euler_deg_to_quat([30.0, 20.0, 45.0]);
        let expected_r = Quat::from_xyzw(orig_q.x, -orig_q.y, -orig_q.z, orig_q.w).normalize();
        assert!(
            sampled[r_arm].rotation.dot(expected_r).abs() > 0.999,
            "RightUpperArm should match X-plane mirror of LeftUpperArm"
        );

        // Delete keyframe
        assert!(ed.delete_keyframe("CustomPose", l_arm, 0.25).unwrap());
        assert!(!ed.delete_keyframe("CustomPose", l_arm, 0.99).unwrap());
    }

    #[test]
    fn state_machine_transitions_notifies_ik_and_facs_evaluation() {
        let mut ed = AnimEditorState::new();
        // Trigger transition from Locomotion -> Aim -> Fire
        ed.set_param("aiming", 1.0);
        let f1 = ed.evaluate(0.10, 1.0 / 60.0);
        assert_eq!(f1.active_state, "Aim");
        assert_eq!(f1.active_clip, "AimDownSights");

        ed.set_param("firing", 1.0);
        let f2 = ed.evaluate(0.03, 0.03);
        assert_eq!(f2.active_state, "Fire");
        assert_eq!(f2.active_clip, "FireRecoil");
        assert!(
            f2.fired_notifies.iter().any(|n| n.event == "muzzle_flash"),
            "muzzle_flash notify at 0.02s must fire in [0.0, 0.03]"
        );

        // Add and remove custom notify
        let nid = ed.add_notify("FireRecoil", 0.20, "custom_fx", "smoke").unwrap();
        assert!(ed.remove_notify("FireRecoil", nid));
        assert!(!ed.remove_notify("FireRecoil", nid));

        // Enable RightHandWeaponIK and verify hand reaches target
        let target = [0.18, 1.26, 0.30];
        ed.set_ik_target("RightHandWeaponIK", Some(true), Some(target), Some(1.0))
            .unwrap();
        ed.set_facs("jawOpen", 0.75).unwrap();
        ed.set_facs("eyeBlinkLeft", 0.5).unwrap();
        assert!(ed.set_facs("not_a_facs_channel", 0.5).is_err());

        let f3 = ed.evaluate(0.15, 1.0 / 60.0);
        let r_hand = ed.find_bone("RightHand").unwrap();
        let hand_pos = Vec3::from_array(f3.joints[r_hand].world_pos);
        assert!(
            (hand_pos - Vec3::from_array(target)).length() < 0.05,
            "RightHandWeaponIK should pull hand onto target: got {hand_pos:?}"
        );
        assert_eq!(f3.active_facs.len(), 2);
        assert!(f3.ik_targets.iter().any(|(n, _, en)| n == "RightHandWeaponIK" && *en));
    }

    #[test]
    fn retargeting_detects_mixamo_ue5_and_unity_rigs() {
        let ed = AnimEditorState::new();

        let mixamo: Vec<String> = [
            "mixamorig:Hips",
            "mixamorig:Spine",
            "mixamorig:Spine2",
            "mixamorig:Neck",
            "mixamorig:Head",
            "mixamorig:LeftArm",
            "mixamorig:LeftForeArm",
            "mixamorig:LeftHand",
            "mixamorig:RightArm",
            "mixamorig:RightForeArm",
            "mixamorig:RightHand",
            "mixamorig:LeftUpLeg",
            "mixamorig:LeftLeg",
            "mixamorig:LeftFoot",
            "mixamorig:RightUpLeg",
            "mixamorig:RightLeg",
            "mixamorig:RightFoot",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let m_map = ed.retarget_from_bone_names(&mixamo);
        assert_eq!(m_map.source_rig_detected, "Mixamo");
        assert_eq!(m_map.mapped_bones.len(), mixamo.len());
        assert!(m_map.unmapped_bones.is_empty());
        assert!((m_map.confidence - 1.0).abs() < 1e-5);

        let ue5: Vec<String> = [
            "pelvis",
            "spine_01",
            "spine_02",
            "clavicle_l",
            "upperarm_l",
            "lowerarm_l",
            "hand_l",
            "thigh_l",
            "calf_l",
            "foot_l",
            "mystery_antenna",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let u_map = ed.retarget_from_bone_names(&ue5);
        assert_eq!(u_map.source_rig_detected, "UE5_Mannequin");
        assert_eq!(u_map.mapped_bones.len(), 10);
        assert_eq!(u_map.unmapped_bones, vec!["mystery_antenna".to_string()]);

        let unity: Vec<String> = [
            "Hips",
            "Chest",
            "Head",
            "LeftUpperLeg",
            "LeftLowerLeg",
            "RightLowerArm",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let uni_map = ed.retarget_from_bone_names(&unity);
        assert_eq!(uni_map.source_rig_detected, "Unity_Humanoid");
        assert_eq!(uni_map.mapped_bones.len(), 6);
    }

    #[test]
    fn additive_and_override_layers_modify_masked_bones_only() {
        let mut ed = AnimEditorState::new();
        ed.set_param("speed", 0.0);
        // Disable IK so we inspect pure layer blending
        for ik in &mut ed.ik_constraints {
            ik.enabled = false;
        }
        let base_frame = ed.evaluate(0.25, 1.0 / 60.0);
        let l_thigh = ed.find_bone("LeftThigh").unwrap();
        let r_arm = ed.find_bone("RightUpperArm").unwrap();

        ed.layers[0].weight = 1.0; // UpperBodyAim layer mask
        let layered_frame = ed.evaluate(0.25, 1.0 / 60.0);
        // Leg bone mask weight is 0.0 -> LeftThigh unchanged
        assert_eq!(base_frame.joints[l_thigh].local_rot_deg, layered_frame.joints[l_thigh].local_rot_deg);
        // Upper body bone mask weight is 1.0 -> RightUpperArm changes toward AimDownSights
        assert_ne!(base_frame.joints[r_arm].local_rot_deg, layered_frame.joints[r_arm].local_rot_deg);
    }

    #[test]
    fn foot_lock_fabrik_and_look_at_ik_constraints_solve_accurately() {
        // 1. FootLock raises left foot onto elevated ground_y = 0.22
        let mut ed = AnimEditorState::new();
        ed.set_ik_target("LeftFootLock", Some(true), Some([-0.11, 0.22, 0.0]), Some(1.0))
            .unwrap();
        let frame = ed.evaluate(0.0, 1.0 / 60.0);
        let l_foot = ed.find_bone("LeftFoot").unwrap();
        assert!(
            (frame.joints[l_foot].world_pos[1] - 0.22).abs() < 0.03,
            "LeftFootLock should lift foot to y=0.22, got {}",
            frame.joints[l_foot].world_pos[1]
        );

        // 2. LookAt clamps extreme off-axis targets within max_yaw_deg
        ed.set_ik_target("HeadLookAt", Some(true), Some([10.0, 1.64, 0.0]), Some(1.0))
            .unwrap();
        let look_frame = ed.evaluate(0.0, 1.0 / 60.0);
        let head = ed.find_bone("Head").unwrap();
        assert!(
            look_frame.joints[head].local_rot_deg[1].abs() <= 61.0,
            "HeadLookAt yaw should stay clamped within 60 deg, got {:?}",
            look_frame.joints[head].local_rot_deg
        );

        // 3. FABRIK chain in quadruped_creature pulls tail tip toward target
        ed.load_preset("quadruped_creature").unwrap();
        let tail_target = [0.22, 0.86, -0.82];
        ed.set_ik_target("TailFabrik", Some(true), Some(tail_target), Some(1.0))
            .unwrap();
        let q_frame = ed.evaluate(0.0, 1.0 / 60.0);
        let tail_tip = ed.find_bone("Tail3").unwrap();
        let tip_p = Vec3::from_array(q_frame.joints[tail_tip].world_pos);
        assert!(
            (tip_p - Vec3::from_array(tail_target)).length() < 0.08,
            "TailFabrik tip should converge toward target: got {tip_p:?}"
        );
    }

    #[test]
    fn blend_space_evaluation_and_looping_notify_wraparound() {
        let mut ed = AnimEditorState::new();
        ed.set_param("speed", 1.8); // Matches Walk sample in Locomotion2D
        let f = ed.evaluate(0.26, 0.04);
        assert_eq!(f.active_clip, "Walk");
        assert!(
            f.fired_notifies.iter().any(|n| n.event == "footstep" && n.payload == "left"),
            "Walk left footstep at 0.25s should fire in [0.22, 0.26]"
        );

        // Test notify firing across loop boundary (t = 0.99 -> 1.02 wraps across 1.0s)
        let _ = ed.add_notify("Walk", 0.01, "loop_wrap_cue", "start");
        let f_wrap = ed.evaluate(1.02, 0.04);
        assert!(
            f_wrap.fired_notifies.iter().any(|n| n.event == "loop_wrap_cue"),
            "notify at 0.01s should fire when stepping across 1.0s loop wrap"
        );
    }

    #[test]
    fn gpu_pose_output_motion_matching_and_branch_layer_mask() {
        let mut ed = AnimEditorState::new();
        ed.set_facs("jawOpen", 0.72).unwrap();
        let (frame, gpu) = ed.evaluate_gpu_pose(0.25, 1.0 / 60.0);
        assert_eq!(gpu.bone_matrices.len(), ed.skeleton.joints.len());
        assert!((gpu.morph_weights[FACS_CHANNELS.iter().position(|&c| c == "jawOpen").unwrap()] - 0.72).abs() < 1e-5);
        let pose_ref = gpu.to_skeleton_pose_ref("biped_shooter", Some(frame.active_clip), frame.time_s);
        assert_eq!(pose_ref.bone_matrices.len(), ed.skeleton.joints.len());

        let spine = ed.find_bone("Spine").unwrap();
        let mask = LayerMask::from_bone_branch("UpperBranch", "AimDownSights", &ed.skeleton, spine, 1.0);
        let l_thigh = ed.find_bone("LeftThigh").unwrap();
        let head = ed.find_bone("Head").unwrap();
        assert_eq!(mask.bone_weights[l_thigh], 0.0);
        assert_eq!(mask.bone_weights[head], 1.0);

        ed.enable_motion_matching(0.1);
        let query = MotionFeature {
            clip_id: 0,
            frame_time: 0.0,
            future_pos_xz: [[0.0, 0.3], [0.0, 0.6], [0.0, 0.9]],
            future_dir_xz: [[0.0, 1.0]; 3],
            left_foot_pos: [-0.1, 0.0, 0.0],
            right_foot_pos: [0.1, 0.0, 0.0],
            hip_velocity: [0.0, 0.0, 1.5],
        };
        let (mm_frame, mm_gpu) = ed.evaluate_motion_matched(&query, 1.0 / 60.0);
        assert_eq!(mm_gpu.bone_matrices.len(), ed.skeleton.joints.len());
        assert!(!mm_frame.active_clip.is_empty());
    }

    #[test]
    fn load_imported_rig_replaces_preset_and_evaluates_clips_and_morphs() {
        let mut ed = AnimEditorState::new();
        assert_eq!(ed.preset_name, "biped_shooter");
        assert_eq!(ed.skeleton.joints.len(), 22);

        let skel = build_skeleton_from_specs(&[
            ("root", None, [0.0, 0.0, 0.0]),
            ("spine", Some(0), [0.0, 0.5, 0.0]),
            ("head", Some(1), [0.0, 0.4, 0.0]),
        ]);
        let idle = AnimationClip {
            name: "Idle".to_string(),
            duration: 1.0,
            channels: vec![rot_ch(
                1,
                vec![0.0, 0.5, 1.0],
                &[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 0.0, 0.0]],
                Interpolation::Linear,
            )],
            morph_tracks: Vec::new(),
        };
        let walk = AnimationClip {
            name: "Walk".to_string(),
            duration: 0.8,
            channels: vec![pos_ch(
                0,
                vec![0.0, 0.8],
                &[[0.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
                Interpolation::Linear,
            )],
            morph_tracks: Vec::new(),
        };
        let morphs = vec!["jawOpen".to_string(), "eyeBlinkLeft".to_string()];

        ed.load_imported_rig("blender_hero", skel, vec![idle, walk], morphs.clone());
        assert_eq!(ed.preset_name, "blender_hero");
        assert_eq!(ed.skeleton.joints.len(), 3);
        assert_eq!(ed.clips.len(), 2);
        assert_eq!(ed.states.len(), 2);
        assert_eq!(ed.active_state, "Idle");
        assert_eq!(ed.active_clip, "Idle");
        assert_eq!(ed.imported_morph_names, morphs);

        let (frame, gpu) = ed.evaluate_gpu_pose(0.5, 1.0 / 60.0);
        assert_eq!(frame.preset, "blender_hero");
        assert_eq!(frame.joints.len(), 3);
        assert_eq!(gpu.bone_matrices.len(), 3);
        assert!(frame.joints[1].local_rot_deg[0].abs() > 5.0);
    }

    #[test]
    fn facs_curve_track_ingests_array_and_dict_clamps_and_interpolates() {
        let mut f0 = vec![0.0f32; 52];
        let mut f1 = vec![0.0f32; 52];
        let jaw_idx = FACS_CHANNELS.iter().position(|&c| c == "jawOpen").unwrap();
        let smile_idx = FACS_CHANNELS
            .iter()
            .position(|&c| c == "mouthSmileLeft")
            .unwrap();
        f0[jaw_idx] = -0.25; // should clamp to 0.0
        f1[jaw_idx] = 1.6; // should clamp to 1.0
        f1[smile_idx] = 0.4;

        let arr_json = serde_json::json!({
            "integrated_lufs": -20.1,
            "duration_s": 0.5,
            "words": [
                {"word": "Hello", "start": 0.0, "end": 0.25},
                {"word": "world", "start": 0.25, "end": 0.5}
            ],
            "facs_frames": [
                {"time": 0.2, "weights": f1},
                {"time": 0.0, "weights": f0}
            ]
        })
        .to_string();

        let track = FacsCurveTrack::from_worker_json(&arr_json).expect("valid 52-array track");
        assert!((track.integrated_lufs - (-20.1)).abs() < 1e-4);
        assert_eq!(track.words.len(), 2);
        assert_eq!(track.frames.len(), 2);
        // Sorted ascending by time_s
        assert!((track.frames[0].time_s - 0.0).abs() < 1e-6);
        assert!((track.frames[1].time_s - 0.2).abs() < 1e-6);
        assert!((track.frames[0].weights[jaw_idx] - 0.0).abs() < 1e-6);
        assert!((track.frames[1].weights[jaw_idx] - 1.0).abs() < 1e-6);

        // Before start, midpoint, and after end sampling
        assert!((track.sample_at(-0.5)[jaw_idx] - 0.0).abs() < 1e-6);
        let mid = track.sample_at(0.1);
        assert!((mid[jaw_idx] - 0.5).abs() < 1e-5);
        assert!((mid[smile_idx] - 0.2).abs() < 1e-5);
        assert!((track.sample_at(1.0)[jaw_idx] - 1.0).abs() < 1e-6);

        // Dict weights support + clamping + AnimEditorState application
        let dict_json = serde_json::json!({
            "lufs": -19.8,
            "facs_frames": [
                {"time_s": 0.0, "weights": {"jawOpen": 0.0}},
                {"time_s": 0.4, "weights": {"jawOpen": 2.0, "mouthPucker": 0.6}}
            ]
        })
        .to_string();
        let dict_track = FacsCurveTrack::from_worker_json(&dict_json).expect("valid dict track");
        let pucker_idx = FACS_CHANNELS
            .iter()
            .position(|&c| c == "mouthPucker")
            .unwrap();
        let sampled_mid = dict_track.sample_at(0.2);
        assert!((sampled_mid[jaw_idx] - 0.5).abs() < 1e-5);
        assert!((sampled_mid[pucker_idx] - 0.3).abs() < 1e-5);

        let mut ed = AnimEditorState::new();
        ed.load_facs_track(dict_track);
        ed.apply_facs_at(0.2);
        assert!((ed.morph_rig.weights[jaw_idx] - 0.5).abs() < 1e-5);
        assert!((ed.morph_rig.weights[pucker_idx] - 0.3).abs() < 1e-5);

        // Serde round-trip of FacsCurveTrack
        let serialized = serde_json::to_string(&ed.facs_track.as_ref().unwrap()).unwrap();
        let deserialized: FacsCurveTrack = serde_json::from_str(&serialized).unwrap();
        assert_eq!(&deserialized, ed.facs_track.as_ref().unwrap());
    }

    #[test]
    fn facs_curve_track_and_set_facs_array_reject_invalid_counts_and_non_finite() {
        let bad_51 = serde_json::json!({
            "integrated_lufs": -20.0,
            "facs_frames": [{"time": 0.0, "weights": vec![0.1f32; 51]}]
        })
        .to_string();
        let err51 = FacsCurveTrack::from_worker_json(&bad_51).unwrap_err();
        assert!(err51.contains("52"), "unexpected error: {err51}");

        let bad_53 = serde_json::json!({
            "integrated_lufs": -20.0,
            "facs_frames": [{"time": 0.0, "weights": vec![0.1f32; 53]}]
        })
        .to_string();
        assert!(FacsCurveTrack::from_worker_json(&bad_53).is_err());

        let bad_channel = serde_json::json!({
            "integrated_lufs": -20.0,
            "facs_frames": [{"time": 0.0, "weights": {"nonexistentChannel": 0.5}}]
        })
        .to_string();
        assert!(FacsCurveTrack::from_worker_json(&bad_channel).is_err());

        let mut ed = AnimEditorState::new();
        assert!(ed.set_facs_array(&[0.0; 51]).is_err());
        assert!(ed.set_facs_array(&[0.0; 53]).is_err());
        let mut non_finite = [0.0f32; 52];
        non_finite[0] = f32::NAN;
        assert!(ed.set_facs_array(&non_finite).is_err());

        let mut valid = [0.0f32; 52];
        valid[24] = 1.75; // jawOpen clamped to 1.0
        valid[26] = -0.3; // mouthClose clamped to 0.0
        ed.set_facs_array(&valid).expect("52 finite weights accepted");
        assert!((ed.morph_rig.weights[24] - 1.0).abs() < 1e-6);
        assert!((ed.morph_rig.weights[26] - 0.0).abs() < 1e-6);
    }
}
