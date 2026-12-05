//! Character facial morphs (52 ARKit/FACS channels + phoneme lip-sync), layered animation state
//! machine with root motion & IK foot-locking, Behavior Trees with Blackboard, and AI perception.

use crate::animation::{AnimationClip, JointPose, Skeleton};
use crate::motion::{solve_two_bone_ik, TwoBoneIkResult};
use glam::Vec3;
use std::collections::HashMap;

// ============================================================================
// 1. MorphTargetRig (52 ARKit / FACS Blendshapes + Phoneme Lip-Sync)
// ============================================================================

pub const FACS_CHANNELS: [&str; 52] = [
    "browDownLeft",
    "browDownRight",
    "browInnerUp",
    "browOuterUpLeft",
    "browOuterUpRight",
    "cheekPuff",
    "cheekSquintLeft",
    "cheekSquintRight",
    "eyeBlinkLeft",
    "eyeBlinkRight",
    "eyeLookDownLeft",
    "eyeLookDownRight",
    "eyeLookInLeft",
    "eyeLookInRight",
    "eyeLookOutLeft",
    "eyeLookOutRight",
    "eyeLookUpLeft",
    "eyeLookUpRight",
    "eyeSquintLeft",
    "eyeSquintRight",
    "eyeWideLeft",
    "eyeWideRight",
    "jawForward",
    "jawLeft",
    "jawOpen",
    "jawRight",
    "mouthClose",
    "mouthDimpleLeft",
    "mouthDimpleRight",
    "mouthFrownLeft",
    "mouthFrownRight",
    "mouthFunnel",
    "mouthLeft",
    "mouthLowerDownLeft",
    "mouthLowerDownRight",
    "mouthPressLeft",
    "mouthPressRight",
    "mouthPucker",
    "mouthRight",
    "mouthRollLower",
    "mouthRollUpper",
    "mouthShrugLower",
    "mouthShrugUpper",
    "mouthSmileLeft",
    "mouthSmileRight",
    "mouthStretchLeft",
    "mouthStretchRight",
    "mouthUpperUpLeft",
    "mouthUpperUpRight",
    "noseSneerLeft",
    "noseSneerRight",
    "tongueOut",
];

#[derive(Clone, Debug)]
pub struct MorphTarget {
    pub channel: usize,
    /// Sparse per-vertex `(vertex_index, pos_delta, nrm_delta)`.
    pub deltas: Vec<(usize, Vec3, Vec3)>,
}

#[derive(Clone, Debug)]
pub struct MorphTargetRig {
    pub weights: [f32; 52],
    pub targets: Vec<MorphTarget>,
}

impl Default for MorphTargetRig {
    fn default() -> Self {
        Self::new()
    }
}

impl MorphTargetRig {
    pub fn new() -> Self {
        Self {
            weights: [0.0; 52],
            targets: Vec::new(),
        }
    }

    pub fn channel_index(name: &str) -> Option<usize> {
        FACS_CHANNELS.iter().position(|&c| c == name)
    }

    pub fn set_weight(&mut self, channel: usize, weight: f32) {
        if channel < 52 {
            self.weights[channel] = weight.clamp(0.0, 1.0);
        }
    }

    pub fn set_weight_by_name(&mut self, name: &str, weight: f32) -> bool {
        if let Some(idx) = Self::channel_index(name) {
            self.weights[idx] = weight.clamp(0.0, 1.0);
            true
        } else {
            false
        }
    }

    pub fn add_target(&mut self, target: MorphTarget) {
        self.targets.push(target);
    }

    pub fn apply_morphs(&self, base_pos: &[Vec3], base_nrm: &[Vec3]) -> (Vec<Vec3>, Vec<Vec3>) {
        let mut pos = base_pos.to_vec();
        let mut nrm = base_nrm.to_vec();
        for target in &self.targets {
            if target.channel >= 52 {
                continue;
            }
            let w = self.weights[target.channel];
            if w <= 1e-5 {
                continue;
            }
            for &(vi, dp, dn) in &target.deltas {
                if vi < pos.len() {
                    pos[vi] += dp * w;
                }
                if vi < nrm.len() {
                    nrm[vi] += dn * w;
                }
            }
        }
        for n in &mut nrm {
            if n.length_squared() > 1e-8 {
                *n = n.normalize();
            }
        }
        (pos, nrm)
    }

    /// Drive jaw & mouth viseme weights from timed phoneme cues `(time_sec, phoneme_char)`.
    pub fn lip_sync_from_phonemes(&mut self, phonemes: &[(f32, char)], time: f32) {
        // Clear viseme channels first
        let jaw_open = Self::channel_index("jawOpen").unwrap_or(24);
        let funnel = Self::channel_index("mouthFunnel").unwrap_or(31);
        let pucker = Self::channel_index("mouthPucker").unwrap_or(37);
        let close = Self::channel_index("mouthClose").unwrap_or(26);
        let smile_l = Self::channel_index("mouthSmileLeft").unwrap_or(43);
        let smile_r = Self::channel_index("mouthSmileRight").unwrap_or(44);

        for &ch in &[jaw_open, funnel, pucker, close, smile_l, smile_r] {
            self.weights[ch] = 0.0;
        }
        if phonemes.is_empty() {
            return;
        }
        // Find active phoneme cue within a 0.25s envelope window
        let mut active: Option<(char, f32)> = None;
        for &(t, ph) in phonemes {
            let dt = (time - t).abs();
            if dt <= 0.15 {
                let env = (1.0 - dt / 0.15).clamp(0.0, 1.0);
                if active.is_none_or(|(_, e)| env > e) {
                    active = Some((ph, env));
                }
            }
        }
        if let Some((ph, env)) = active {
            match ph.to_ascii_uppercase() {
                'A' => {
                    self.weights[jaw_open] = 0.85 * env;
                }
                'O' => {
                    self.weights[jaw_open] = 0.55 * env;
                    self.weights[funnel] = 0.80 * env;
                }
                'U' | 'W' => {
                    self.weights[pucker] = 0.90 * env;
                    self.weights[jaw_open] = 0.25 * env;
                }
                'E' | 'I' => {
                    self.weights[jaw_open] = 0.35 * env;
                    self.weights[smile_l] = 0.65 * env;
                    self.weights[smile_r] = 0.65 * env;
                }
                'M' | 'B' | 'P' => {
                    self.weights[close] = 0.95 * env;
                }
                _ => {
                    self.weights[jaw_open] = 0.30 * env;
                }
            }
        }
    }

    /// Convert this 52-channel ARKit/FACS rig into a generic named [`crate::morph::MorphTargetSet`].
    pub fn to_morph_target_set(&self, vertex_count: usize) -> crate::morph::MorphTargetSet {
        crate::morph::MorphTargetSet::from_morph_target_rig(self, vertex_count)
    }

    /// Extract any FACS-named targets from a generic [`crate::morph::MorphTargetSet`] into a [`MorphTargetRig`].
    pub fn from_morph_target_set(targets: &crate::morph::MorphTargetSet) -> Self {
        crate::morph::morph_target_rig_from_set(targets)
    }

    /// Map this rig's 52 FACS weights by name onto a generic [`crate::morph::MorphTargetSet`]'s
    /// weight vector (preserving default weights for unmapped non-FACS targets).
    pub fn weights_for_target_set(&self, targets: &crate::morph::MorphTargetSet) -> Vec<f32> {
        let mapping = targets.facs_mapping();
        mapping.weights_from_rig(self, &targets.default_weights())
    }
}

// ============================================================================
// 2. AnimStateMachine (Crossfades, LayerMask, Root Motion, IK Foot Locking)
// ============================================================================

#[derive(Clone, Debug)]
pub struct LayerMask {
    pub joint_weights: Vec<f32>,
}

impl LayerMask {
    pub fn uniform(joint_count: usize, weight: f32) -> Self {
        Self {
            joint_weights: vec![weight.clamp(0.0, 1.0); joint_count],
        }
    }

    /// Build a hierarchical bone mask selecting `root_bone` and all of its descendants.
    pub fn from_bone_branch(skeleton: &Skeleton, root_bone: usize, weight: f32) -> Self {
        let n = skeleton.joints.len();
        let mut weights = vec![0.0f32; n];
        if root_bone >= n {
            return Self {
                joint_weights: weights,
            };
        }
        let w = weight.clamp(0.0, 1.0);
        weights[root_bone] = w;
        // Propagate down hierarchy regardless of joint ordering
        for _ in 0..n {
            let mut changed = false;
            for i in 0..n {
                if weights[i] == 0.0 {
                    if let Some(p) = skeleton.joints[i].parent {
                        if p < n && weights[p] > 0.0 {
                            weights[i] = w;
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        Self {
            joint_weights: weights,
        }
    }

    pub fn blend_poses(&self, base: &[JointPose], overlay: &[JointPose]) -> Vec<JointPose> {
        let n = base.len().min(overlay.len());
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let w = self.joint_weights.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            out.push(JointPose::blend(base[i], overlay[i], w));
        }
        out
    }
}

#[derive(Clone, Debug)]
pub struct AnimTransition {
    pub from: String,
    pub to: String,
    pub param: String,
    pub threshold: f32,
    pub greater_than: bool,
    pub crossfade_sec: f32,
}

#[derive(Clone, Debug)]
pub struct AnimStateMachine {
    pub states: HashMap<String, AnimationClip>,
    pub transitions: Vec<AnimTransition>,
    pub params: HashMap<String, f32>,
    pub current_state: String,
    pub current_time: f32,
    prev_state: Option<String>,
    prev_time: f32,
    blend_elapsed: f32,
    blend_duration: f32,
}

impl AnimStateMachine {
    pub fn new(initial_state: impl Into<String>, initial_clip: AnimationClip) -> Self {
        let name = initial_state.into();
        let mut states = HashMap::new();
        states.insert(name.clone(), initial_clip);
        Self {
            states,
            transitions: Vec::new(),
            params: HashMap::new(),
            current_state: name,
            current_time: 0.0,
            prev_state: None,
            prev_time: 0.0,
            blend_elapsed: 0.0,
            blend_duration: 0.0,
        }
    }

    pub fn add_state(&mut self, name: impl Into<String>, clip: AnimationClip) {
        self.states.insert(name.into(), clip);
    }

    pub fn add_transition(&mut self, transition: AnimTransition) {
        self.transitions.push(transition);
    }

    pub fn set_param(&mut self, name: impl Into<String>, value: f32) {
        self.params.insert(name.into(), value);
    }

    pub fn update(&mut self, dt: f32, skeleton: &Skeleton) -> Vec<JointPose> {
        // Check conditional transitions from current state
        let mut triggered: Option<(String, f32)> = None;
        for tr in &self.transitions {
            if tr.from != self.current_state {
                continue;
            }
            let val = self.params.get(&tr.param).copied().unwrap_or(0.0);
            let ok = if tr.greater_than {
                val > tr.threshold
            } else {
                val < tr.threshold
            };
            if ok && self.states.contains_key(&tr.to) {
                triggered = Some((tr.to.clone(), tr.crossfade_sec.max(0.0)));
                break;
            }
        }
        if let Some((next, fade)) = triggered {
            self.prev_state = Some(self.current_state.clone());
            self.prev_time = self.current_time;
            self.current_state = next;
            self.current_time = 0.0;
            self.blend_elapsed = 0.0;
            self.blend_duration = fade;
        }

        self.current_time += dt;
        let cur_pose = self
            .states
            .get(&self.current_state)
            .map(|c| c.sample(skeleton, self.current_time))
            .unwrap_or_else(|| skeleton.rest_poses());

        if let Some(ref prev_name) = self.prev_state {
            self.prev_time += dt;
            self.blend_elapsed += dt;
            if self.blend_duration <= 1e-5 || self.blend_elapsed >= self.blend_duration {
                self.prev_state = None;
                return cur_pose;
            }
            let alpha = (self.blend_elapsed / self.blend_duration).clamp(0.0, 1.0);
            let prev_pose = self
                .states
                .get(prev_name)
                .map(|c| c.sample(skeleton, self.prev_time))
                .unwrap_or_else(|| skeleton.rest_poses());
            return prev_pose
                .iter()
                .zip(cur_pose.iter())
                .map(|(&a, &b)| JointPose::blend(a, b, alpha))
                .collect();
        }
        cur_pose
    }
}

/// Extract per-frame root motion delta from consecutive root joint translations.
pub fn extract_root_motion(prev_root: Vec3, cur_root: Vec3) -> Vec3 {
    cur_root - prev_root
}

/// Analytical two-bone IK foot-locking to uneven ground using `crate::motion::solve_two_bone_ik`.
pub fn lock_feet_to_ground(
    hip: Vec3,
    knee: Vec3,
    ankle: Vec3,
    pole: Vec3,
    ground_y: f32,
) -> TwoBoneIkResult {
    let upper_len = (knee - hip).length().max(1e-4);
    let lower_len = (ankle - knee).length().max(1e-4);
    let target = Vec3::new(ankle.x, ground_y, ankle.z);
    solve_two_bone_ik(hip, upper_len, lower_len, target, pole)
}

// ============================================================================
// 3. BehaviorTree & Blackboard
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BtStatus {
    Success,
    Failure,
    Running,
}

#[derive(Clone, Debug, Default)]
pub struct Blackboard {
    pub floats: HashMap<String, f32>,
    pub bools: HashMap<String, bool>,
    pub vec3s: HashMap<String, Vec3>,
    pub strings: HashMap<String, String>,
    pub executed_actions: Vec<String>,
    pub clock: f32,
}

#[derive(Clone, Debug)]
pub enum BtNode {
    Selector(Vec<BtNode>),
    Sequence(Vec<BtNode>),
    Parallel {
        min_success: usize,
        children: Vec<BtNode>,
    },
    Inverter(Box<BtNode>),
    Cooldown {
        duration: f32,
        last_run: f32,
        child: Box<BtNode>,
    },
    Condition(String),
    Action(String),
    Utility(UtilitySelector),
}

impl BtNode {
    pub fn tick(&mut self, dt: f32, bb: &mut Blackboard) -> BtStatus {
        bb.clock += dt;
        self.eval(bb)
    }

    fn eval(&mut self, bb: &mut Blackboard) -> BtStatus {
        match self {
            BtNode::Selector(children) => {
                for c in children {
                    match c.eval(bb) {
                        BtStatus::Success => return BtStatus::Success,
                        BtStatus::Running => return BtStatus::Running,
                        BtStatus::Failure => {}
                    }
                }
                BtStatus::Failure
            }
            BtNode::Sequence(children) => {
                for c in children {
                    match c.eval(bb) {
                        BtStatus::Failure => return BtStatus::Failure,
                        BtStatus::Running => return BtStatus::Running,
                        BtStatus::Success => {}
                    }
                }
                BtStatus::Success
            }
            BtNode::Parallel {
                min_success,
                children,
            } => {
                let mut succ = 0usize;
                let mut running = 0usize;
                for c in children.iter_mut() {
                    match c.eval(bb) {
                        BtStatus::Success => succ += 1,
                        BtStatus::Running => running += 1,
                        BtStatus::Failure => {}
                    }
                }
                if succ >= *min_success {
                    BtStatus::Success
                } else if running > 0 {
                    BtStatus::Running
                } else {
                    BtStatus::Failure
                }
            }
            BtNode::Inverter(child) => match child.eval(bb) {
                BtStatus::Success => BtStatus::Failure,
                BtStatus::Failure => BtStatus::Success,
                BtStatus::Running => BtStatus::Running,
            },
            BtNode::Cooldown {
                duration,
                last_run,
                child,
            } => {
                if bb.clock - *last_run < *duration {
                    return BtStatus::Failure;
                }
                let res = child.eval(bb);
                if res == BtStatus::Success {
                    *last_run = bb.clock;
                }
                res
            }
            BtNode::Condition(key) => {
                if bb.bools.get(key).copied().unwrap_or(false) {
                    BtStatus::Success
                } else {
                    BtStatus::Failure
                }
            }
            BtNode::Action(name) => {
                bb.executed_actions.push(name.clone());
                BtStatus::Success
            }
            BtNode::Utility(sel) => {
                if let Some(action) = sel.select(bb) {
                    bb.strings.insert("utility_action".into(), action.clone());
                    bb.executed_actions.push(action);
                    BtStatus::Success
                } else {
                    BtStatus::Failure
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct BehaviorTree {
    pub root: BtNode,
}

impl BehaviorTree {
    pub fn new(root: BtNode) -> Self {
        Self { root }
    }

    pub fn tick(&mut self, dt: f32, bb: &mut Blackboard) -> BtStatus {
        self.root.tick(dt, bb)
    }
}

// ============================================================================
// 4. AiPerception (Vision Cone + Hearing Radius + Memory Decay)
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub struct SensorConfig {
    pub fov_deg: f32,
    pub view_dist: f32,
    pub hearing_dist: f32,
    pub memory_sec: f32,
}

impl Default for SensorConfig {
    fn default() -> Self {
        Self {
            fov_deg: 110.0,
            view_dist: 25.0,
            hearing_dist: 15.0,
            memory_sec: 4.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PerceivedTarget {
    pub entity_id: u32,
    pub last_known_pos: Vec3,
    pub awareness: f32,
    pub time_since_seen: f32,
    pub heard: bool,
    pub seen: bool,
}

#[derive(Clone, Debug)]
pub struct AiPerception {
    pub config: SensorConfig,
    pub targets: HashMap<u32, PerceivedTarget>,
}

impl AiPerception {
    pub fn new(config: SensorConfig) -> Self {
        Self {
            config,
            targets: HashMap::new(),
        }
    }

    /// Update vision & hearing perception.
    /// `candidates`: `(entity_id, world_pos)`, `sound_events`: `(source_entity_id, world_pos, loudness)`.
    pub fn update(
        &mut self,
        observer_pos: Vec3,
        observer_fwd: Vec3,
        candidates: &[(u32, Vec3)],
        sound_events: &[(u32, Vec3, f32)],
        dt: f32,
    ) {
        self.update_with_los(observer_pos, observer_fwd, candidates, sound_events, dt, |_, _| true);
    }

    /// Update vision & hearing perception with a real line-of-sight occlusion callback.
    pub fn update_with_los<F>(
        &mut self,
        observer_pos: Vec3,
        observer_fwd: Vec3,
        candidates: &[(u32, Vec3)],
        sound_events: &[(u32, Vec3, f32)],
        dt: f32,
        mut has_los: F,
    ) where
        F: FnMut(Vec3, Vec3) -> bool,
    {
        let fwd = observer_fwd.normalize_or_zero();
        let half_fov_cos = (self.config.fov_deg * 0.5).to_radians().cos();

        for target in self.targets.values_mut() {
            target.time_since_seen += dt;
            target.seen = false;
            target.heard = false;
        }

        // Vision cone + LOS occlusion check
        for &(id, pos) in candidates {
            let delta = pos - observer_pos;
            let dist = delta.length();
            if dist <= self.config.view_dist && dist > 1e-5 {
                let dir = delta / dist;
                if dir.dot(fwd) >= half_fov_cos && has_los(observer_pos, pos) {
                    let entry = self.targets.entry(id).or_insert(PerceivedTarget {
                        entity_id: id,
                        last_known_pos: pos,
                        awareness: 0.0,
                        time_since_seen: 0.0,
                        heard: false,
                        seen: true,
                    });
                    entry.last_known_pos = pos;
                    entry.time_since_seen = 0.0;
                    entry.seen = true;
                    entry.awareness = (entry.awareness + dt * 2.0).min(1.0);
                }
            }
        }

        // Hearing check
        for &(id, pos, loudness) in sound_events {
            let dist = (pos - observer_pos).length();
            let effective_range = self.config.hearing_dist * loudness.max(0.1);
            if dist <= effective_range {
                let entry = self.targets.entry(id).or_insert(PerceivedTarget {
                    entity_id: id,
                    last_known_pos: pos,
                    awareness: 0.0,
                    time_since_seen: 0.0,
                    heard: true,
                    seen: false,
                });
                entry.last_known_pos = pos;
                entry.time_since_seen = 0.0;
                entry.heard = true;
                entry.awareness = (entry.awareness + 0.5 * loudness).min(1.0);
            }
        }

        // Memory decay & eviction
        let mem = self.config.memory_sec.max(0.1);
        self.targets.retain(|_, t| t.time_since_seen <= mem);
    }

    /// Write highest-awareness target & acoustic cues into a [`Blackboard`] for BT / Utility AI.
    pub fn sync_to_blackboard(&self, observer_pos: Vec3, bb: &mut Blackboard) {
        let mut best_target: Option<&PerceivedTarget> = None;
        let mut best_heard: Option<&PerceivedTarget> = None;
        for t in self.targets.values() {
            if best_target.is_none_or(|b| t.awareness > b.awareness) {
                best_target = Some(t);
            }
            if t.heard && best_heard.is_none_or(|b| t.awareness > b.awareness) {
                best_heard = Some(t);
            }
        }

        if let Some(t) = best_target {
            let dist = observer_pos.distance(t.last_known_pos);
            bb.bools.insert("enemy_visible".into(), t.seen);
            bb.bools.insert("has_target".into(), true);
            bb.vec3s.insert("nearest_threat_pos".into(), t.last_known_pos);
            bb.floats.insert("nearest_threat_dist".into(), dist);
            bb.floats.insert("awareness".into(), t.awareness);
        } else {
            bb.bools.insert("enemy_visible".into(), false);
            bb.bools.insert("has_target".into(), false);
            bb.floats.insert("nearest_threat_dist".into(), 999.0);
            bb.floats.insert("awareness".into(), 0.0);
        }

        if let Some(h) = best_heard {
            bb.bools.insert("heard_sound".into(), true);
            bb.vec3s.insert("last_sound_pos".into(), h.last_known_pos);
        } else {
            bb.bools.insert("heard_sound".into(), false);
        }
    }
}

// ============================================================================
// 5. Utility AI & Unified Agent Brain Controller
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub enum ResponseCurve {
    Linear,
    Quadratic(f32),
    Logistic { k: f32, mid: f32 },
    Step(f32),
}

impl ResponseCurve {
    pub fn eval(self, x: f32) -> f32 {
        let xc = x.clamp(0.0, 1.0);
        match self {
            ResponseCurve::Linear => xc,
            ResponseCurve::Quadratic(exp) => xc.powf(exp.max(0.01)),
            ResponseCurve::Logistic { k, mid } => {
                (1.0 / (1.0 + (-k * (xc - mid)).exp())).clamp(0.0, 1.0)
            }
            ResponseCurve::Step(thresh) => {
                if xc >= thresh {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Consideration {
    pub key: String,
    pub min: f32,
    pub max: f32,
    pub curve: ResponseCurve,
    pub invert: bool,
}

impl Consideration {
    pub fn new(key: impl Into<String>, min: f32, max: f32, curve: ResponseCurve, invert: bool) -> Self {
        Self {
            key: key.into(),
            min,
            max,
            curve,
            invert,
        }
    }

    pub fn score(&self, bb: &Blackboard) -> f32 {
        let raw = bb
            .floats
            .get(&self.key)
            .copied()
            .unwrap_or_else(|| if bb.bools.get(&self.key).copied().unwrap_or(false) { 1.0 } else { 0.0 });
        let span = self.max - self.min;
        let norm = if span.abs() > 1e-6 {
            ((raw - self.min) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let shaped = self.curve.eval(norm);
        if self.invert {
            (1.0 - shaped).clamp(0.0, 1.0)
        } else {
            shaped.clamp(0.0, 1.0)
        }
    }
}

#[derive(Clone, Debug)]
pub struct UtilityAction {
    pub name: String,
    pub weight: f32,
    pub cooldown_s: f32,
    pub last_run_s: f32,
    pub considerations: Vec<Consideration>,
}

impl UtilityAction {
    pub fn new(name: impl Into<String>, weight: f32, considerations: Vec<Consideration>) -> Self {
        Self {
            name: name.into(),
            weight,
            cooldown_s: 0.0,
            last_run_s: -1000.0,
            considerations,
        }
    }

    pub fn score(&self, bb: &Blackboard) -> f32 {
        if self.cooldown_s > 0.0 && bb.clock - self.last_run_s < self.cooldown_s {
            return 0.0;
        }
        if self.considerations.is_empty() {
            return self.weight.max(0.0);
        }
        // Compensated geometric product (Dave Mark Utility AI formulation)
        let mut prod = 1.0f32;
        for c in &self.considerations {
            let s = c.score(bb);
            if s <= 1e-6 {
                return 0.0;
            }
            prod *= s;
        }
        let n = self.considerations.len() as f32;
        let mod_factor = 1.0 - (1.0 / n);
        let makeup = (1.0 - prod) * mod_factor;
        let compensated = prod + makeup * prod;
        (compensated * self.weight).max(0.0)
    }
}

#[derive(Clone, Debug, Default)]
pub struct UtilitySelector {
    pub actions: Vec<UtilityAction>,
}

impl UtilitySelector {
    pub fn new(actions: Vec<UtilityAction>) -> Self {
        Self { actions }
    }

    pub fn score_all(&self, bb: &Blackboard) -> Vec<(&str, f32)> {
        self.actions
            .iter()
            .map(|a| (a.name.as_str(), a.score(bb)))
            .collect()
    }

    pub fn select(&mut self, bb: &Blackboard) -> Option<String> {
        let mut best_idx: Option<usize> = None;
        let mut best_score = 0.0f32;
        for (i, a) in self.actions.iter().enumerate() {
            let s = a.score(bb);
            if s > best_score {
                best_score = s;
                best_idx = Some(i);
            }
        }
        if let Some(idx) = best_idx {
            self.actions[idx].last_run_s = bb.clock;
            Some(self.actions[idx].name.clone())
        } else {
            None
        }
    }
}

/// Shared trait unifying perception, blackboards, Behavior Trees, Utility AI,
/// human autonomy agents, and tactical squad agents.
pub trait UnifiedAiAgent {
    fn agent_id(&self) -> u32;
    fn position(&self) -> Vec3;
    fn forward(&self) -> Vec3;
    fn write_blackboard(&self, bb: &mut Blackboard);
    fn apply_decision(&mut self, action: &str, bb: &Blackboard);
}

#[derive(Clone, Debug)]
pub struct UnifiedAiController {
    pub perception: AiPerception,
    pub blackboard: Blackboard,
    pub behavior_tree: Option<BehaviorTree>,
    pub utility: Option<UtilitySelector>,
}

impl UnifiedAiController {
    pub fn new(sensor: SensorConfig) -> Self {
        Self {
            perception: AiPerception::new(sensor),
            blackboard: Blackboard::default(),
            behavior_tree: None,
            utility: None,
        }
    }

    pub fn tick(
        &mut self,
        dt: f32,
        agent: &mut dyn UnifiedAiAgent,
        candidates: &[(u32, Vec3)],
        sounds: &[(u32, Vec3, f32)],
        has_los: &mut dyn FnMut(Vec3, Vec3) -> bool,
    ) -> Option<String> {
        let pos = agent.position();
        let fwd = agent.forward();
        self.perception
            .update_with_los(pos, fwd, candidates, sounds, dt, has_los);
        self.perception.sync_to_blackboard(pos, &mut self.blackboard);
        agent.write_blackboard(&mut self.blackboard);

        self.blackboard.executed_actions.clear();
        let mut chosen: Option<String> = None;

        if let Some(bt) = &mut self.behavior_tree {
            bt.tick(dt, &mut self.blackboard);
            chosen = self.blackboard.executed_actions.last().cloned();
        } else {
            self.blackboard.clock += dt;
        }

        if chosen.is_none() {
            if let Some(util) = &mut self.utility {
                chosen = util.select(&self.blackboard);
            }
        }

        if let Some(ref act) = chosen {
            agent.apply_decision(act, &self.blackboard);
        }
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::{AnimChannel, ChannelValues, Interpolation, Joint};
    use glam::{Mat4, Quat};

    #[test]
    fn morph_target_rig_52_facs_and_lipsync() {
        assert_eq!(FACS_CHANNELS.len(), 52);
        let mut rig = MorphTargetRig::new();
        let jaw = MorphTargetRig::channel_index("jawOpen").unwrap();
        rig.add_target(MorphTarget {
            channel: jaw,
            deltas: vec![(0, Vec3::new(0.0, -0.05, 0.0), Vec3::ZERO)],
        });
        rig.lip_sync_from_phonemes(&[(0.5, 'A'), (1.0, 'M')], 0.5);
        assert!(rig.weights[jaw] > 0.7);
        let (pos, _) = rig.apply_morphs(&[Vec3::ZERO], &[Vec3::Z]);
        assert!(pos[0].y < -0.03);
    }

    #[test]
    fn anim_state_machine_crossfade_layer_mask_and_foot_ik() {
        let skel = Skeleton {
            joints: vec![
                Joint {
                    name: "root".into(),
                    parent: None,
                    rest_translation: Vec3::ZERO,
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "spine".into(),
                    parent: Some(0),
                    rest_translation: Vec3::new(0.0, 1.0, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
            ],
            inverse_bind_matrices: vec![Mat4::IDENTITY; 2],
        };
        let idle = AnimationClip {
            name: "idle".into(),
            duration: 1.0,
            channels: vec![],
            morph_tracks: Vec::new(),
        };
        let run = AnimationClip {
            name: "run".into(),
            duration: 1.0,
            channels: vec![AnimChannel {
                joint_index: 0,
                interpolation: Interpolation::Linear,
                times: vec![0.0, 1.0],
                values: ChannelValues::Translation(vec![Vec3::ZERO, Vec3::new(0.0, 0.0, 2.0)]),
            }],
            morph_tracks: Vec::new(),
        };

        let mut sm = AnimStateMachine::new("idle", idle);
        sm.add_state("run", run);
        sm.add_transition(AnimTransition {
            from: "idle".into(),
            to: "run".into(),
            param: "speed".into(),
            threshold: 1.0,
            greater_than: true,
            crossfade_sec: 0.2,
        });
        sm.set_param("speed", 3.0);
        let p_mid = sm.update(0.1, &skel);
        assert_eq!(sm.current_state, "run");
        assert!(p_mid[0].translation.z > 0.0 && p_mid[0].translation.z < 0.2);

        let mask = LayerMask {
            joint_weights: vec![0.0, 1.0],
        };
        let blended = mask.blend_poses(&skel.rest_poses(), &p_mid);
        assert_eq!(blended[0].translation, Vec3::ZERO);

        let rm = extract_root_motion(Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 1.4));
        assert!((rm.z - 0.4).abs() < 1e-5);

        let ik = lock_feet_to_ground(
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.5, 0.1),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.5, 1.0),
            0.2,
        );
        assert!(ik.reached);
        assert!((ik.end_pos.y - 0.2).abs() < 1e-3);
    }

    #[test]
    fn behavior_tree_selector_cooldown_and_blackboard() {
        let mut bt = BehaviorTree::new(BtNode::Selector(vec![
            BtNode::Sequence(vec![
                BtNode::Condition("sees_enemy".into()),
                BtNode::Cooldown {
                    duration: 2.0,
                    last_run: -10.0,
                    child: Box::new(BtNode::Action("attack".into())),
                },
            ]),
            BtNode::Action("patrol".into()),
        ]));

        let mut bb = Blackboard::default();
        bb.bools.insert("sees_enemy".into(), true);
        assert_eq!(bt.tick(0.5, &mut bb), BtStatus::Success);
        assert_eq!(bb.executed_actions, vec!["attack"]);

        // Second tick inside cooldown window falls through to patrol
        assert_eq!(bt.tick(0.5, &mut bb), BtStatus::Success);
        assert_eq!(bb.executed_actions, vec!["attack", "patrol"]);

        // After cooldown elapses, attack triggers again
        assert_eq!(bt.tick(2.5, &mut bb), BtStatus::Success);
        assert_eq!(bb.executed_actions, vec!["attack", "patrol", "attack"]);
    }

    #[test]
    fn ai_perception_vision_hearing_and_memory() {
        let mut perc = AiPerception::new(SensorConfig {
            fov_deg: 90.0,
            view_dist: 20.0,
            hearing_dist: 10.0,
            memory_sec: 1.0,
        });
        // Candidate 1 in front, Candidate 2 behind
        perc.update(
            Vec3::ZERO,
            Vec3::Z,
            &[(1, Vec3::new(0.0, 0.0, 8.0)), (2, Vec3::new(0.0, 0.0, -5.0))],
            &[(2, Vec3::new(0.0, 0.0, -5.0), 1.0)],
            0.2,
        );
        assert!(perc.targets[&1].seen);
        assert!(perc.targets[&2].heard && !perc.targets[&2].seen);

        // Advance past memory_sec with no stimuli -> forgotten
        perc.update(Vec3::ZERO, Vec3::Z, &[], &[], 1.5);
        assert!(perc.targets.is_empty());
    }

    #[test]
    fn utility_ai_los_perception_and_unified_controller() {
        struct MockAgent {
            id: u32,
            pos: Vec3,
            hp: f32,
            last_action: String,
        }
        impl UnifiedAiAgent for MockAgent {
            fn agent_id(&self) -> u32 {
                self.id
            }
            fn position(&self) -> Vec3 {
                self.pos
            }
            fn forward(&self) -> Vec3 {
                Vec3::Z
            }
            fn write_blackboard(&self, bb: &mut Blackboard) {
                bb.floats.insert("health".into(), self.hp);
            }
            fn apply_decision(&mut self, action: &str, _bb: &Blackboard) {
                self.last_action = action.to_string();
            }
        }

        let util = UtilitySelector::new(vec![
            UtilityAction::new(
                "retreat_heal",
                1.2,
                vec![Consideration::new("health", 0.0, 100.0, ResponseCurve::Linear, true)],
            ),
            UtilityAction::new(
                "engage_enemy",
                1.0,
                vec![
                    Consideration::new("enemy_visible", 0.0, 1.0, ResponseCurve::Step(0.5), false),
                    Consideration::new("health", 0.0, 100.0, ResponseCurve::Linear, false),
                ],
            ),
        ]);

        let mut ctrl = UnifiedAiController::new(SensorConfig::default());
        ctrl.behavior_tree = Some(BehaviorTree::new(BtNode::Utility(util)));

        let mut healthy = MockAgent {
            id: 1,
            pos: Vec3::ZERO,
            hp: 95.0,
            last_action: String::new(),
        };
        // Blocked LOS -> enemy_visible stays false, so retreat_heal wins weakly over 0
        let chosen_blocked = ctrl.tick(
            0.2,
            &mut healthy,
            &[(99, Vec3::new(0.0, 0.0, 8.0))],
            &[],
            &mut |_, _| false,
        );
        assert_eq!(chosen_blocked.as_deref(), Some("retreat_heal"));

        // Clear LOS -> enemy_visible = true, engage_enemy wins strongly
        let chosen_clear = ctrl.tick(
            0.2,
            &mut healthy,
            &[(99, Vec3::new(0.0, 0.0, 8.0))],
            &[],
            &mut |_, _| true,
        );
        assert_eq!(chosen_clear.as_deref(), Some("engage_enemy"));
        assert_eq!(healthy.last_action, "engage_enemy");
    }
}
