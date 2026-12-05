//! Jiggle physics in the running character: the scene component, the per-character rig that
//! sits between the animation graph and skinning, and the helpers the player, the editor and the
//! agent tools share.
//!
//! The pose pipeline is: animation graph (or procedural controller) -> animated local pose ->
//! [`JiggleRig::apply_pose`] / [`JiggleRig::apply_joint_poses`] (build the world-space
//! [`BoneWorld`] array, [`JiggleSim::step`], write the simulated local rotations back) -> skin
//! matrices. The rig never allocates after construction: every scratch buffer is sized for the
//! skeleton once and reused.
//!
//! * Wind: [`JiggleEnv::wind`] carries the weather system's wind at the character; `None` uses the
//!   document's own wind.
//! * LOD: [`JiggleEnv::viewer_distance`] feeds the per-chain `lod_distance`; a rig whose chains are
//!   all culled does no per-bone work beyond the distance check and leaves the pose untouched.
//! * Pause and time dilation: the caller passes the simulation dt (0 while paused, scaled by the
//!   global time scale); [`JiggleComponent::time_scale`] scales it per character.
//! * Teleports: [`JiggleRig::teleport`] (or a root jump past the document's `teleport_distance`)
//!   re-snaps the chains to the animated pose so nothing whips across the map.

use crate::anim_clip::Pose;
use crate::animation::{JointPose, Skeleton};
use crate::jiggle::{
    error_report, BoneWorld, JiggleCollider, JiggleConfig, JiggleDebugPrim, JiggleReport,
    JiggleSim, JiggleStep, StepStatus,
};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Scene component: the `aether.jiggle.v1` document an entity's skeleton is simulated with.
///
/// `document` holds the JSON inline (what the editor and the agent tools write); `asset` names a
/// document file instead (cooked as `anim/<name>`, resolved by the loader). Inline wins when both
/// are set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JiggleComponent {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    /// Per-character simulation speed (0 freezes the secondary motion).
    pub time_scale: f32,
    /// Multiplier on the weather wind the character feels.
    pub wind_scale: f32,
}

impl Default for JiggleComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            document: None,
            asset: None,
            time_scale: 1.0,
            wind_scale: 1.0,
        }
    }
}

impl JiggleComponent {
    /// Component carrying `config` as an inline document.
    pub fn from_config(config: &JiggleConfig) -> Self {
        Self {
            document: Some(config.to_json()),
            ..Self::default()
        }
    }

    /// Parse the component's document. `load_asset` resolves `asset` names to JSON text.
    pub fn resolve(
        &self,
        load_asset: &dyn Fn(&str) -> Option<String>,
    ) -> Result<JiggleConfig, JiggleReport> {
        let text = match (&self.document, &self.asset) {
            (Some(doc), _) => doc.clone(),
            (None, Some(name)) => load_asset(name).ok_or_else(|| {
                error_report(
                    "AE-JIG-0017",
                    format!("jiggle asset '{name}' could not be read"),
                    Some("asset".into()),
                )
            })?,
            (None, None) => {
                return Err(error_report(
                    "AE-JIG-0017",
                    "jiggle component has neither an inline document nor an asset",
                    Some("document".into()),
                ))
            }
        };
        let cfg = JiggleConfig::from_json(&text)?;
        let ranges = [
            ("time_scale", self.time_scale, 0.0, 16.0),
            ("wind_scale", self.wind_scale, 0.0, 16.0),
        ];
        for (field, v, lo, hi) in ranges {
            if !v.is_finite() || v < lo || v > hi {
                return Err(error_report(
                    "AE-JIG-0014",
                    format!("{field} {v} is outside {lo}..={hi}"),
                    Some(field.into()),
                ));
            }
        }
        Ok(cfg)
    }

    /// Resolve and check the document against a skeleton (bone counts and chain parentage).
    /// Errors come back as a report, never a panic.
    pub fn resolve_for_skeleton(
        &self,
        skeleton: &Skeleton,
        load_asset: &dyn Fn(&str) -> Option<String>,
    ) -> Result<JiggleConfig, JiggleReport> {
        let cfg = self.resolve(load_asset)?;
        let report = validate_for_skeleton(&cfg, skeleton);
        if report.ok {
            Ok(cfg)
        } else {
            Err(report)
        }
    }
}

/// Parent indices of every joint, in skeleton order.
pub fn skeleton_parents(skeleton: &Skeleton) -> Vec<Option<usize>> {
    skeleton.joints.iter().map(|j| j.parent).collect()
}

/// The skeleton a `SmartAnimComponent::preset` name builds (`None` for authored / unknown ones).
pub fn preset_skeleton(preset: &str) -> Option<Skeleton> {
    if preset == crate::jiggle_demo_rig::PRESET {
        return Some(crate::jiggle_demo_rig::ponytail_skeleton());
    }
    if preset.trim().is_empty() {
        return None;
    }
    let mut editor = crate::anim_editor::AnimEditorState::new();
    editor.load_preset(preset).ok()?;
    Some(editor.skeleton)
}

/// Skeleton of an entity whose smart-animation preset names a built-in rig.
pub fn skeleton_of_entity(ent: &crate::world_doc::UnifiedEntity) -> Option<Skeleton> {
    ent.smart_anim.as_ref().and_then(|s| preset_skeleton(&s.preset))
}

/// `validate_bone_count` plus `validate_hierarchy` for `cfg` against `skeleton`.
pub fn validate_for_skeleton(cfg: &JiggleConfig, skeleton: &Skeleton) -> JiggleReport {
    let parents = skeleton_parents(skeleton);
    let mut report = cfg.validate_bone_count(parents.len());
    if report.ok {
        let h = cfg.validate_hierarchy(&parents);
        report.ok &= h.ok;
        report.diagnostics.extend(h.diagnostics);
    }
    report
}

/// Per-frame inputs from the world: weather wind, camera distance and flags.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JiggleEnv {
    /// World wind velocity (m/s) at the character. `None` keeps the document's wind.
    pub wind: Option<[f32; 3]>,
    /// Distance from the viewer, compared with each chain's `lod_distance`.
    pub viewer_distance: f32,
}

impl Default for JiggleEnv {
    fn default() -> Self {
        Self {
            wind: None,
            viewer_distance: 0.0,
        }
    }
}

/// Where the character is in the world this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JiggleActor {
    pub position: Vec3,
    pub rotation: Quat,
}

impl JiggleActor {
    pub const IDENTITY: Self = Self {
        position: Vec3::ZERO,
        rotation: Quat::IDENTITY,
    };

    /// Actor facing `yaw` radians about +Y at `position`.
    pub fn from_yaw(position: Vec3, yaw: f32) -> Self {
        Self {
            position,
            rotation: Quat::from_rotation_y(yaw),
        }
    }
}

/// One character's jiggle simulation plus the scratch buffers that connect it to a pose.
#[derive(Clone, Debug)]
pub struct JiggleRig {
    sim: JiggleSim,
    parents: Vec<Option<usize>>,
    /// Joints the sim needs world transforms for (chain bones, colliders, their ancestors), parent first.
    needed: Vec<usize>,
    chain_bones: Vec<usize>,
    anim: Vec<BoneWorld>,
    rot_out: Vec<Quat>,
    world: Vec<Mat4>,
    world_rot: Vec<Quat>,
    base_wind: [f32; 3],
    base_variation: f32,
    time_scale: f32,
    wind_scale: f32,
    prev_actor: Option<Vec3>,
    teleport: bool,
    pub env: JiggleEnv,
    pub last_status: StepStatus,
    steps: u64,
    debug: Vec<JiggleDebugPrim>,
}

impl JiggleRig {
    /// Build a rig for a skeleton given as parent indices (`parents[i] < i` is not required).
    pub fn new(cfg: JiggleConfig, parents: Vec<Option<usize>>) -> Result<Self, JiggleReport> {
        let bone_report = cfg.validate_bone_count(parents.len());
        if !bone_report.ok {
            return Err(bone_report);
        }
        let hier = cfg.validate_hierarchy(&parents);
        if !hier.ok {
            return Err(hier);
        }
        let n = parents.len();
        let mut chain_bones = Vec::new();
        let mut want = vec![false; n];
        for c in &cfg.chains {
            for &b in &c.bones {
                if !want[b] {
                    chain_bones.push(b);
                }
                mark_ancestors(&parents, b, &mut want);
            }
        }
        for col in &cfg.colliders {
            mark_ancestors(&parents, collider_bone(col), &mut want);
        }
        // the parent of a chain root supplies the reference rotation when writing back
        let mut needed = parent_first_order(&parents, &want);
        needed.shrink_to_fit();
        let base_wind = cfg.wind;
        let base_variation = cfg.wind_variation;
        let sim = JiggleSim::new(cfg)?;
        Ok(Self {
            sim,
            needed,
            chain_bones,
            anim: vec![BoneWorld::default(); n],
            rot_out: vec![Quat::IDENTITY; n],
            world: vec![Mat4::IDENTITY; n],
            world_rot: vec![Quat::IDENTITY; n],
            parents,
            base_wind,
            base_variation,
            time_scale: 1.0,
            wind_scale: 1.0,
            prev_actor: None,
            teleport: false,
            env: JiggleEnv::default(),
            last_status: StepStatus::IgnoredDt,
            steps: 0,
            debug: Vec::new(),
        })
    }

    /// Build a rig straight from a component and the character's skeleton.
    pub fn from_component(
        component: &JiggleComponent,
        skeleton: &Skeleton,
        load_asset: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Self, JiggleReport> {
        let cfg = component.resolve_for_skeleton(skeleton, load_asset)?;
        let mut rig = Self::new(cfg, skeleton_parents(skeleton))?;
        rig.time_scale = component.time_scale;
        rig.wind_scale = component.wind_scale;
        Ok(rig)
    }

    pub fn sim(&self) -> &JiggleSim {
        &self.sim
    }

    /// Joints the sim rotates, in chain order.
    pub fn chain_bones(&self) -> &[usize] {
        &self.chain_bones
    }

    pub fn config(&self) -> &JiggleConfig {
        self.sim.config()
    }

    pub fn set_time_scale(&mut self, scale: f32) {
        self.time_scale = if scale.is_finite() { scale.max(0.0) } else { 1.0 };
    }

    pub fn set_wind_scale(&mut self, scale: f32) {
        self.wind_scale = if scale.is_finite() { scale.max(0.0) } else { 1.0 };
    }

    /// Joint count this rig was built for.
    pub fn joint_count(&self) -> usize {
        self.parents.len()
    }

    /// Number of simulation frames that advanced the chains.
    pub fn steps_advanced(&self) -> u64 {
        self.steps
    }

    /// Re-snap the chains to the animated pose on the next frame.
    pub fn teleport(&mut self) {
        self.teleport = true;
    }

    /// World positions of the simulated (blended) chain bones, for tests and debug draw.
    pub fn bone_position(&self, chain: usize, index: usize) -> Option<Vec3> {
        self.sim.bone_position(chain, index)
    }

    /// Debug primitives for the last frame (chain lines, colliders). Reuses an internal buffer.
    pub fn debug_prims(&mut self) -> &[JiggleDebugPrim] {
        self.sim.push_debug(&self.anim, &mut self.debug);
        &self.debug
    }

    /// Advance the sim for a pose given as a glTF-style local pose and write the result back.
    pub fn apply_pose(&mut self, pose: &mut Pose, actor: JiggleActor, dt: f32) -> StepStatus {
        let n = self.parents.len().min(pose.t.len());
        if n != self.parents.len() {
            return StepStatus::BoneCount;
        }
        let status = self.step_from(
            |i| (pose.s[i], pose.r[i], pose.t[i]),
            actor,
            dt,
        );
        if self.writes_back(status) {
            for &b in &self.chain_bones {
                pose.r[b] = self.rot_out[b];
            }
        }
        status
    }

    /// Same as [`Self::apply_pose`] for the editor / procedural controller pose type.
    pub fn apply_joint_poses(
        &mut self,
        poses: &mut [JointPose],
        actor: JiggleActor,
        dt: f32,
    ) -> StepStatus {
        if poses.len() != self.parents.len() {
            return StepStatus::BoneCount;
        }
        let status = self.step_from(
            |i| (poses[i].scale, poses[i].rotation, poses[i].translation),
            actor,
            dt,
        );
        if self.writes_back(status) {
            for &b in &self.chain_bones {
                poses[b].rotation = self.rot_out[b];
            }
        }
        status
    }

    fn writes_back(&self, status: StepStatus) -> bool {
        matches!(status, StepStatus::Advanced | StepStatus::IgnoredDt) && self.sim.is_ready()
    }

    fn step_from(
        &mut self,
        local: impl Fn(usize) -> (Vec3, Quat, Vec3),
        actor: JiggleActor,
        dt: f32,
    ) -> StepStatus {
        let a_rot = if actor.rotation.is_finite() && actor.rotation.length_squared() > 1.0e-8 {
            actor.rotation.normalize()
        } else {
            Quat::IDENTITY
        };
        let a_pos = if actor.position.is_finite() {
            actor.position
        } else {
            Vec3::ZERO
        };
        // world transforms for the joints the sim reads, parent first
        for &i in &self.needed {
            let (s, r, t) = local(i);
            let lm = Mat4::from_scale_rotation_translation(s, r, t);
            match self.parents[i] {
                Some(p) => {
                    self.world[i] = self.world[p] * lm;
                    self.world_rot[i] = self.world_rot[p] * r;
                }
                None => {
                    self.world[i] = lm;
                    self.world_rot[i] = r;
                }
            }
            self.anim[i] = BoneWorld {
                translation: a_pos + a_rot * self.world[i].w_axis.truncate(),
                rotation: (a_rot * self.world_rot[i]).normalize(),
            };
        }
        let sim_dt = dt * self.time_scale;
        let velocity = match self.prev_actor {
            Some(prev) if dt > 1.0e-6 => (a_pos - prev) / dt,
            _ => Vec3::ZERO,
        };
        if dt > 1.0e-6 {
            self.prev_actor = Some(a_pos);
        }
        if self.teleport {
            self.teleport = false;
            self.sim.reset();
        }
        match self.env.wind {
            Some(w) => {
                let s = self.wind_scale;
                self.sim
                    .set_wind([w[0] * s, w[1] * s, w[2] * s], self.base_variation);
            }
            None => self.sim.set_wind(self.base_wind, self.base_variation),
        }
        let status = self.sim.step(&JiggleStep {
            animated: &self.anim,
            dt: sim_dt,
            character_velocity: velocity,
            viewer_distance: self.env.viewer_distance,
        });
        if status == StepStatus::Advanced {
            self.steps += 1;
        }
        self.last_status = status;
        if matches!(status, StepStatus::Advanced | StepStatus::IgnoredDt) && self.sim.is_ready() {
            self.sim
                .write_local_rotations(&self.anim, &self.parents, &mut self.rot_out);
        }
        status
    }

    /// Stable FNV-1a hash of the simulated chain bone positions (determinism checks).
    pub fn state_hash(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut mix = |bytes: &[u8]| {
            for b in bytes {
                h ^= u64::from(*b);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        for (ci, c) in self.sim.config().chains.iter().enumerate() {
            for k in 0..c.bones.len() {
                if let Some(p) = self.sim.bone_position(ci, k) {
                    for f in p.to_array() {
                        mix(&f.to_bits().to_le_bytes());
                    }
                }
            }
        }
        h
    }
}

fn collider_bone(c: &JiggleCollider) -> usize {
    match c {
        JiggleCollider::Sphere { bone, .. }
        | JiggleCollider::Capsule { bone, .. }
        | JiggleCollider::Plane { bone, .. } => *bone,
    }
}

fn mark_ancestors(parents: &[Option<usize>], bone: usize, want: &mut [bool]) {
    let mut cur = Some(bone);
    let mut guard = 0;
    while let Some(b) = cur {
        if b >= want.len() || guard > parents.len() {
            break;
        }
        if want[b] && b != bone {
            break;
        }
        want[b] = true;
        cur = parents[b];
        guard += 1;
    }
}

fn parent_first_order(parents: &[Option<usize>], want: &[bool]) -> Vec<usize> {
    let n = parents.len();
    let mut placed = vec![false; n];
    let mut order = Vec::new();
    let total = want.iter().filter(|w| **w).count();
    while order.len() < total {
        let before = order.len();
        for i in 0..n {
            if want[i] && !placed[i] && parents[i].is_none_or(|p| p >= n || placed[p] || !want[p]) {
                placed[i] = true;
                order.push(i);
            }
        }
        if order.len() == before {
            break;
        }
    }
    order
}

/// Diagnostics for every enabled jiggle component of `scene`, given each entity's skeleton by
/// `skeleton_of` (entities it returns `None` for are only parsed, not checked against bones).
/// Returned as `(entity id, entity name, report)` for the failing ones.
pub fn scene_jiggle_diagnostics(
    scene: &crate::world_doc::UnifiedScene,
    skeleton_of: &dyn Fn(&crate::world_doc::UnifiedEntity) -> Option<Skeleton>,
    load_asset: &dyn Fn(&str) -> Option<String>,
) -> Vec<(crate::world_doc::EntityId, String, JiggleReport)> {
    let mut out = Vec::new();
    for ent in scene.entities.values() {
        let Some(comp) = ent.jiggle.as_ref().filter(|c| c.enabled) else {
            continue;
        };
        let res = match skeleton_of(ent) {
            Some(skel) => comp.resolve_for_skeleton(&skel, load_asset).map(|_| ()),
            None => comp.resolve(load_asset).map(|_| ()),
        };
        if let Err(report) = res {
            out.push((ent.id, ent.name.clone(), report));
        }
    }
    out
}

/// Scripted motion for [`simulate_headless`]: the character walks along +X for `move_frames`, then
/// stands still; wind blows for the whole run when set.
#[derive(Clone, Debug, PartialEq)]
pub struct HeadlessScript {
    pub frames: u32,
    pub move_frames: u32,
    /// Walking speed in m/s.
    pub speed: f32,
    /// Wind (m/s) overriding the document wind; `None` keeps the document's.
    pub wind: Option<[f32; 3]>,
    /// Frame time in seconds.
    pub dt: f32,
    /// Chain whose tip is measured.
    pub chain: usize,
}

impl Default for HeadlessScript {
    fn default() -> Self {
        Self {
            frames: 240,
            move_frames: 60,
            speed: 2.0,
            wind: None,
            dt: 1.0 / 60.0,
            chain: 0,
        }
    }
}

/// Settle metrics from [`simulate_headless`]. Offsets are the simulated tip minus the animated tip,
/// along the walking direction (+X): negative while it trails the walk, positive on overshoot.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HeadlessReport {
    pub frames: u32,
    pub steps_advanced: u64,
    /// Largest trailing offset while moving (metres, positive number).
    pub peak_lag: f32,
    /// Largest swing past the final hanging position after the character stopped (metres).
    pub overshoot: f32,
    /// First frame after which the tip stays within `settle_tolerance` of where it finally hangs.
    pub settle_frame: Option<u32>,
    pub settle_tolerance: f32,
    /// Tip minus animated tip at the final frame (world, metres).
    pub final_offset: [f32; 3],
    pub tip: [f32; 3],
    /// Largest deviation of a segment from its rest length (metres).
    pub max_segment_error: f32,
    pub finite: bool,
    pub state_hash: u64,
}

/// Run `rig` headless against `skeleton`'s rest pose with a scripted walk-then-stop and report how
/// the chain moved. Deterministic: the same rig, script and skeleton give the same hash.
pub fn simulate_headless(
    rig: &mut JiggleRig,
    skeleton: &Skeleton,
    script: &HeadlessScript,
) -> Result<HeadlessReport, JiggleReport> {
    let chain = script.chain;
    let Some(&tip_joint) = rig
        .sim
        .config()
        .chains
        .get(chain)
        .and_then(|c| c.bones.last())
    else {
        return Err(error_report(
            "AE-JIG-0015",
            format!("chain {chain} does not exist"),
            Some("headless.chain".to_string()),
        ));
    };
    if skeleton.joints.len() != rig.parents.len() || tip_joint >= skeleton.joints.len() {
        return Err(error_report(
            "AE-JIG-0015",
            "skeleton does not match the rig".to_string(),
            Some("headless.skeleton".to_string()),
        ));
    }
    let rest = skeleton.rest_poses();
    let rest_world = skeleton.compute_world_matrices(&rest);
    let rest_tip = rest_world[tip_joint].w_axis.truncate();
    let last = rig
        .sim
        .config()
        .chains[chain]
        .bones
        .len()
        .saturating_sub(1);
    let tol = 0.01;
    let saved_wind = rig.env.wind;
    if script.wind.is_some() {
        rig.env.wind = script.wind;
    }
    let mut poses = rest.clone();
    let mut report = HeadlessReport {
        frames: script.frames,
        steps_advanced: 0,
        peak_lag: 0.0,
        overshoot: 0.0,
        settle_frame: None,
        settle_tolerance: tol,
        final_offset: [0.0; 3],
        tip: [0.0; 3],
        max_segment_error: 0.0,
        finite: true,
        state_hash: 0,
    };
    let start_steps = rig.steps_advanced();
    let mut x = 0.0f32;
    let mut tips: Vec<Vec3> = Vec::with_capacity(script.frames as usize);
    for f in 0..script.frames {
        if f < script.move_frames {
            x += script.speed * script.dt;
        }
        poses.clone_from_slice(&rest);
        let actor = JiggleActor {
            position: Vec3::new(x, 0.0, 0.0),
            rotation: Quat::IDENTITY,
        };
        rig.apply_joint_poses(&mut poses, actor, script.dt);
        let animated_tip = actor.position + rest_tip;
        let Some(tip) = rig.bone_position(chain, last) else {
            continue;
        };
        report.finite &= tip.is_finite();
        let off = tip - animated_tip;
        report.tip = tip.to_array();
        report.final_offset = off.to_array();
        tips.push(tip);
        if f < script.move_frames {
            report.peak_lag = report.peak_lag.max(-off.x * script.speed.signum());
        }
        for k in 1..=last {
            if let (Some(a), Some(b), Some(len)) = (
                rig.bone_position(chain, k - 1),
                rig.bone_position(chain, k),
                rig.sim.rest_length(chain, k),
            ) {
                report.max_segment_error = report.max_segment_error.max(((b - a).length() - len).abs());
            }
        }
    }
    // After the stop: how far the tip swings past where it finally hangs, and the first frame from
    // which it stays within the tolerance of that final position.
    if let Some(&final_tip) = tips.last() {
        let dir = if script.speed < 0.0 { -1.0 } else { 1.0 };
        let mut last_bad: Option<usize> = None;
        for (f, tip) in tips.iter().enumerate().skip(script.move_frames as usize) {
            report.overshoot = report.overshoot.max((tip.x - final_tip.x) * dir);
            if tip.distance(final_tip) > tol {
                last_bad = Some(f);
            }
        }
        report.settle_frame = match last_bad {
            None => Some(script.move_frames),
            Some(f) if f + 1 < tips.len() => Some(f as u32 + 1),
            Some(_) => None,
        };
    }
    report.steps_advanced = rig.steps_advanced() - start_steps;
    report.state_hash = rig.state_hash();
    rig.env.wind = saved_wind;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::animation::Joint;

    const BONES: usize = 6;
    const SEG: f32 = 0.1;

    fn test_skeleton() -> Skeleton {
        let joints = (0..BONES)
            .map(|i| Joint {
                name: format!("b{i}"),
                parent: if i == 0 { None } else { Some(i - 1) },
                rest_translation: if i == 0 {
                    Vec3::new(0.0, 1.5, 0.0)
                } else {
                    Vec3::new(0.0, -SEG, 0.0)
                },
                rest_rotation: Quat::IDENTITY,
                rest_scale: Vec3::ONE,
            })
            .collect();
        let mut s = Skeleton {
            joints,
            inverse_bind_matrices: Vec::new(),
        };
        let w = s.compute_world_matrices(&s.rest_poses());
        s.inverse_bind_matrices = w.iter().map(Mat4::inverse).collect();
        s
    }

    fn test_doc(extra: &str) -> String {
        format!(
            r#"{{"schema":"aether.jiggle.v1","wind":[0,0,0],"chains":[{{"name":"tail","bones":[0,1,2,3,4,5],"lod_distance":20.0,
            "stiffness":0.08,"damping":1.5,"drag":1.0,"inertia":0.95,"angle_limit_deg":85.0}}]{extra}}}"#
        )
    }

    fn make_rig(doc: &str) -> JiggleRig {
        let comp = JiggleComponent {
            document: Some(doc.to_string()),
            ..JiggleComponent::default()
        };
        JiggleRig::from_component(&comp, &test_skeleton(), &|_| None).expect("rig builds")
    }

    /// World position of the last joint after the rig rewrote the pose (what skinning shows).
    fn fk_tip(skel: &Skeleton, poses: &[JointPose]) -> Vec3 {
        let w = skel.compute_world_matrices(poses);
        w[BONES - 1].w_axis.truncate()
    }

    fn pose_at(skel: &Skeleton, root_x: f32) -> Vec<JointPose> {
        let mut p = skel.rest_poses();
        p[0].translation.x = root_x;
        p
    }

    /// Root slides 0.6 m in 20 frames, then holds. Returns (tip x - root x) per frame.
    fn run_move_and_stop(rig: &mut JiggleRig, frames: usize) -> Vec<f32> {
        let skel = test_skeleton();
        let mut out = Vec::new();
        for f in 0..frames {
            let root_x = (f as f32 / 20.0).min(1.0) * 0.6;
            let mut poses = pose_at(&skel, root_x);
            rig.apply_joint_poses(&mut poses, JiggleActor::IDENTITY, 1.0 / 60.0);
            out.push(fk_tip(&skel, &poses).x - root_x);
        }
        out
    }

    #[test]
    fn moving_then_stopping_shows_lag_overshoot_and_settle() {
        let mut rig = make_rig(&test_doc(""));
        let lag = run_move_and_stop(&mut rig, 420);
        let moving = lag[10..20].iter().cloned().fold(f32::MAX, f32::min);
        assert!(moving < -0.03, "tip must trail the moving root: {moving}");
        let overshoot = lag[21..120].iter().cloned().fold(f32::MIN, f32::max);
        assert!(overshoot > 0.01, "tip must swing past the root after it stops: {overshoot}");
        let settled = lag[400..].iter().map(|v| v.abs()).fold(0.0f32, f32::max);
        assert!(settled < 0.02, "tip must settle under the root: {settled}");
        let tail_motion = (lag[419] - lag[400]).abs();
        assert!(tail_motion < 0.004, "settled tip is at rest: {tail_motion}");
    }

    fn settled_tip_x(wind: Option<[f32; 3]>) -> f32 {
        let skel = test_skeleton();
        let mut rig = make_rig(&test_doc(""));
        rig.env.wind = wind;
        let mut x = 0.0;
        for _ in 0..600 {
            let mut poses = skel.rest_poses();
            rig.apply_joint_poses(&mut poses, JiggleActor::IDENTITY, 1.0 / 60.0);
            x = fk_tip(&skel, &poses).x;
        }
        x
    }

    #[test]
    fn wind_changes_the_rest_direction() {
        let calm = settled_tip_x(None);
        let windy = settled_tip_x(Some([12.0, 0.0, 0.0]));
        let reversed = settled_tip_x(Some([-12.0, 0.0, 0.0]));
        assert!(calm.abs() < 0.01, "no wind: tip hangs straight, {calm}");
        assert!(windy > calm + 0.03, "wind +X bends the tail +X: {windy} vs {calm}");
        assert!(reversed < calm - 0.03, "wind -X bends it the other way: {reversed}");
    }

    #[test]
    fn document_wind_applies_without_weather_and_weather_overrides_it() {
        let skel = test_skeleton();
        let doc = test_doc("").replace("\"wind\":[0,0,0]", "\"wind\":[12,0,0]");
        let mut rig = make_rig(&doc);
        let mut doc_tip = 0.0;
        for _ in 0..600 {
            let mut poses = skel.rest_poses();
            rig.apply_joint_poses(&mut poses, JiggleActor::IDENTITY, 1.0 / 60.0);
            doc_tip = fk_tip(&skel, &poses).x;
        }
        assert!(doc_tip > 0.03, "document wind bends the tail: {doc_tip}");
        rig.env.wind = Some([-12.0, 0.0, 0.0]);
        let mut weather_tip = 0.0;
        for _ in 0..600 {
            let mut poses = skel.rest_poses();
            rig.apply_joint_poses(&mut poses, JiggleActor::IDENTITY, 1.0 / 60.0);
            weather_tip = fk_tip(&skel, &poses).x;
        }
        assert!(weather_tip < -0.03, "weather wind replaces the document wind: {weather_tip}");
    }

    #[test]
    fn lod_cut_off_stops_stepping_and_leaves_the_pose_alone() {
        let skel = test_skeleton();
        let mut rig = make_rig(&test_doc(""));
        run_move_and_stop(&mut rig, 30);
        let advanced = rig.steps_advanced();
        assert!(advanced > 0);
        rig.env.viewer_distance = 50.0;
        for f in 0..30 {
            let mut poses = pose_at(&skel, 0.6 + f as f32 * 0.001);
            let before = poses.clone();
            let status = rig.apply_joint_poses(&mut poses, JiggleActor::IDENTITY, 1.0 / 60.0);
            assert_eq!(status, StepStatus::LodDisabled);
            assert_eq!(poses, before, "culled rig must not touch the pose");
        }
        assert_eq!(rig.steps_advanced(), advanced, "no steps while culled");
        // coming back into range resumes without a pop
        rig.env.viewer_distance = 5.0;
        let mut poses = pose_at(&skel, 0.63);
        let status = rig.apply_joint_poses(&mut poses, JiggleActor::IDENTITY, 1.0 / 60.0);
        assert_eq!(status, StepStatus::Advanced);
        let tip = fk_tip(&skel, &poses);
        assert!((tip.x - 0.63).abs() < 0.02, "resumed from the animated pose: {tip}");
    }

    #[test]
    fn pause_time_scale_and_teleport() {
        let skel = test_skeleton();
        let mut rig = make_rig(&test_doc(""));
        run_move_and_stop(&mut rig, 40);
        let hash = rig.state_hash();
        let mut poses = pose_at(&skel, 0.6);
        // paused: dt 0 keeps the state and still returns a pose
        assert_eq!(
            rig.apply_joint_poses(&mut poses, JiggleActor::IDENTITY, 0.0),
            StepStatus::IgnoredDt
        );
        assert_eq!(rig.state_hash(), hash);
        // frozen by time scale
        rig.set_time_scale(0.0);
        assert_eq!(
            rig.apply_joint_poses(&mut poses, JiggleActor::IDENTITY, 1.0 / 60.0),
            StepStatus::IgnoredDt
        );
        assert_eq!(rig.state_hash(), hash);
        rig.set_time_scale(1.0);
        // slow motion advances less per frame than real time
        let mut slow = rig.clone();
        slow.set_time_scale(0.25);
        let (real0, slow0) = (rig.sim().elapsed(), slow.sim().elapsed());
        for _ in 0..8 {
            let mut a = pose_at(&skel, 0.6);
            let mut b = pose_at(&skel, 0.6);
            rig.apply_joint_poses(&mut a, JiggleActor::IDENTITY, 1.0 / 60.0);
            slow.apply_joint_poses(&mut b, JiggleActor::IDENTITY, 1.0 / 60.0);
        }
        let (t_real, t_slow) = (rig.sim().elapsed() - real0, slow.sim().elapsed() - slow0);
        assert!(
            t_slow < t_real * 0.5,
            "quarter speed advances far less simulated time: {t_slow} vs {t_real}"
        );
        // teleport re-snaps to the animated pose
        rig.teleport();
        let mut poses = pose_at(&skel, 0.6);
        assert_eq!(
            rig.apply_joint_poses(&mut poses, JiggleActor::IDENTITY, 1.0 / 60.0),
            StepStatus::Reset
        );
        let mut p2 = pose_at(&skel, 0.6);
        rig.apply_joint_poses(&mut p2, JiggleActor::IDENTITY, 1.0 / 60.0);
        assert!((fk_tip(&skel, &p2).x - 0.6).abs() < 0.02);
        // a big jump of the actor teleports too
        let mut p3 = pose_at(&skel, 0.6);
        let s = rig.apply_joint_poses(
            &mut p3,
            JiggleActor::from_yaw(Vec3::new(40.0, 0.0, 0.0), 0.0),
            1.0 / 60.0,
        );
        assert_eq!(s, StepStatus::Reset);
    }

    #[test]
    fn identical_inputs_give_identical_bone_state_hashes() {
        let hashes: Vec<u64> = (0..3)
            .map(|_| {
                let mut rig = make_rig(&test_doc(""));
                rig.env.wind = Some([4.0, 0.0, 1.0]);
                run_move_and_stop(&mut rig, 200);
                rig.state_hash()
            })
            .collect();
        assert_eq!(hashes[0], hashes[1]);
        assert_eq!(hashes[1], hashes[2]);
        assert_ne!(hashes[0], 0);
    }

    #[test]
    fn steady_state_stepping_does_not_grow_buffers() {
        let skel = test_skeleton();
        let mut rig = make_rig(&test_doc(""));
        let mut poses = skel.rest_poses();
        rig.apply_joint_poses(&mut poses, JiggleActor::IDENTITY, 1.0 / 60.0);
        let caps = (
            rig.anim.capacity(),
            rig.world.capacity(),
            rig.needed.capacity(),
            rig.rot_out.capacity(),
        );
        for f in 0..300 {
            let mut p = pose_at(&skel, (f as f32 * 0.1).sin());
            rig.apply_joint_poses(&mut p, JiggleActor::IDENTITY, 1.0 / 60.0);
        }
        assert_eq!(
            caps,
            (
                rig.anim.capacity(),
                rig.world.capacity(),
                rig.needed.capacity(),
                rig.rot_out.capacity()
            )
        );
    }

    #[test]
    fn jiggle_component_roundtrips_through_scene_text_and_json() {
        use crate::world_doc::UnifiedScene;
        let mut scene = UnifiedScene::new("JiggleScene");
        let id = scene.spawn("Pony");
        let bare = scene.to_aether_text();
        assert!(!bare.contains("jiggle {"));
        let comp = JiggleComponent {
            document: Some(test_doc("")),
            asset: Some("pony.jiggle.json".into()),
            time_scale: 0.5,
            wind_scale: 2.0,
            enabled: false,
        };
        let h0 = scene.deterministic_world_hash();
        scene.get_mut(id).unwrap().jiggle = Some(comp.clone());
        assert_ne!(scene.deterministic_world_hash(), h0);
        let text = scene.to_aether_text();
        assert!(text.contains("jiggle {"));
        let parsed = UnifiedScene::from_aether_text(&text).expect("parse");
        assert_eq!(parsed.get(id).unwrap().jiggle.as_ref(), Some(&comp));
        assert_eq!(parsed.to_aether_text(), text);
        assert_eq!(parsed.deterministic_world_hash(), scene.deterministic_world_hash());
        let json = serde_json::to_string(&scene).unwrap();
        let back: UnifiedScene = serde_json::from_str(&json).unwrap();
        assert_eq!(back.get(id).unwrap().jiggle.as_ref(), Some(&comp));
        // an old scene without the block still loads
        let legacy: UnifiedScene = serde_json::from_str(&serde_json::to_string(&UnifiedScene::new("x")).unwrap()).unwrap();
        assert!(legacy.entities.values().all(|e| e.jiggle.is_none()));
    }

    #[test]
    fn scene_diagnostics_name_the_failing_entity() {
        use crate::world_doc::UnifiedScene;
        let mut scene = UnifiedScene::new("Diag");
        let good = scene.spawn("Good");
        let bad = scene.spawn("Bad");
        scene.get_mut(good).unwrap().jiggle = Some(JiggleComponent {
            document: Some(test_doc("")),
            ..JiggleComponent::default()
        });
        scene.get_mut(bad).unwrap().jiggle = Some(JiggleComponent {
            document: Some(test_doc("").replace("[0,1,2,3,4,5]", "[0,1,2,3,4,9]")),
            ..JiggleComponent::default()
        });
        let skel = test_skeleton();
        let diags = scene_jiggle_diagnostics(&scene, &|_| Some(skel.clone()), &|_| None);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].0, bad);
        assert!(diags[0].2.diagnostics.iter().any(|d| d.code == "AE-JIG-0015"));
    }

    fn chain_skeleton(n: usize) -> Vec<Option<usize>> {
        (0..n).map(|i| if i == 0 { None } else { Some(i - 1) }).collect()
    }

    #[test]
    fn component_without_document_reports_instead_of_panicking() {
        let comp = JiggleComponent::default();
        let err = comp.resolve(&|_| None).unwrap_err();
        assert!(!err.ok);
        assert_eq!(err.diagnostics[0].code, "AE-JIG-0017");
        let bad = JiggleComponent {
            document: Some("{not json".into()),
            ..JiggleComponent::default()
        };
        assert!(bad.resolve(&|_| None).is_err());
        let missing = JiggleComponent {
            asset: Some("none.json".into()),
            ..JiggleComponent::default()
        };
        assert_eq!(
            missing.resolve(&|_| None).unwrap_err().diagnostics[0].code,
            "AE-JIG-0017"
        );
    }

    #[test]
    fn rig_rejects_a_chain_that_does_not_follow_the_skeleton() {
        let cfg = crate::jiggle::demo_config().unwrap();
        // six-bone chain 0..5 against a skeleton whose bone 3 is not the child of bone 2
        let mut parents = chain_skeleton(6);
        parents[3] = Some(0);
        let err = JiggleRig::new(cfg.clone(), parents).err().unwrap();
        assert!(err.diagnostics.iter().any(|d| d.code == "AE-JIG-0012"));
        let err = JiggleRig::new(cfg, chain_skeleton(4)).err().unwrap();
        assert!(!err.ok);
    }

    #[test]
    fn headless_walk_and_stop_reports_lag_overshoot_and_settle() {
        let skel = test_skeleton();
        let mut rig = make_rig(&test_doc(""));
        let script = HeadlessScript { frames: 600, ..HeadlessScript::default() };
        let r = simulate_headless(&mut rig, &skel, &script).unwrap();
        assert!(r.finite);
        assert!(r.peak_lag > 0.02, "chain trails the walk: {r:?}");
        assert!(r.overshoot > 0.0, "chain swings past on stop: {r:?}");
        let settle = r.settle_frame.expect("settles within 10 s");
        assert!(settle > script.move_frames && settle < 600, "{r:?}");
        assert!(r.max_segment_error < 0.02, "{r:?}");
        let again = simulate_headless(&mut make_rig(&test_doc("")), &skel, &script).unwrap();
        let third = simulate_headless(&mut make_rig(&test_doc("")), &skel, &script).unwrap();
        assert_eq!(r.state_hash, again.state_hash);
        assert_eq!(r.state_hash, third.state_hash);
        let bad = HeadlessScript { chain: 7, ..script };
        assert!(simulate_headless(&mut make_rig(&test_doc("")), &skel, &bad).is_err());
    }

    #[test]
    fn headless_wind_pushes_the_tip_downwind() {
        let skel = test_skeleton();
        let calm = simulate_headless(
            &mut make_rig(&test_doc("")),
            &skel,
            &HeadlessScript { frames: 300, move_frames: 0, ..HeadlessScript::default() },
        )
        .unwrap();
        let windy = simulate_headless(
            &mut make_rig(&test_doc("")),
            &skel,
            &HeadlessScript { frames: 300, move_frames: 0, wind: Some([0.0, 0.0, 9.0]), ..HeadlessScript::default() },
        )
        .unwrap();
        assert!(calm.final_offset[2].abs() < 0.01, "{calm:?}");
        assert!(windy.final_offset[2] > 0.03, "{windy:?}");
    }
}
