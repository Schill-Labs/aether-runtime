//! Runtime of the unified animation graph.
//!
//! One [`AnimGraphInstance`] per character evaluates a shared [`CompiledGraph`]. A tick is:
//! 1. `update` walks the node tree top-down with the weight each node contributes, resolves
//!    state-machine transitions, smooths blend-space inputs and collects the active leaf clips;
//! 2. montages advance (sections, branching, blend envelopes, notifies, root motion);
//! 3. leaves advance together so sync groups can follow their leader, firing notifies and
//!    accumulating root motion;
//! 4. `eval` walks the tree again, sampling into pooled SoA poses (no per-tick allocation after
//!    warm-up), blending, layering, applying IK and inertialization;
//! 5. curves become morph weights and named outputs; skinning matrices are produced.
//!
//! Instances are independent, so [`tick_batch`] evaluates thousands of characters across worker
//! threads.

use crate::anim_clip::{AuthoredClip, ClipNotify, Pose, RootXf};
use crate::anim_graph::*;
use crate::anim_warp::{warped_step, WarpSettings, WarpTarget, WARP_PREFIX};
use crate::control_rig::{apply_aim, solve_two_bone_chain, RigTargets};
use crate::jiggle_runtime::{JiggleActor, JiggleRig};
use glam::{Mat4, Quat, Vec2, Vec3};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnimEventKind {
    Notify,
    StateBegin,
    StateTick,
    StateEnd,
    MontageStarted,
    MontageEnded,
    MontageInterrupted,
    SectionStarted,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnimEvent {
    pub kind: AnimEventKind,
    pub name: String,
    pub payload: String,
    pub source: String,
    pub weight: f32,
}

const EPS_W: f32 = 1.0e-3;
const NOTIFY_WEIGHT: f32 = 0.05;

// ---------------------------------------------------------------------------------------------
// inertialization
// ---------------------------------------------------------------------------------------------

/// Captures the discontinuity between the last output and a new target pose and decays it with a
/// critically damped spring (offset and velocity per joint), so transitions need only one pose
/// evaluation instead of two.
#[derive(Clone, Debug, Default)]
struct InertOut {
    active: bool,
    y: f32,
    off_t: Vec<Vec3>,
    vel_t: Vec<Vec3>,
    off_r: Vec<Vec3>,
    vel_r: Vec<Vec3>,
    last: Option<Pose>,
    last_vel_t: Vec<Vec3>,
    last_vel_r: Vec<Vec3>,
}

impl InertOut {
    fn post(&mut self, pose: &mut Pose, trigger: Option<f32>, dt: f32) {
        let n = pose.t.len();
        if let (Some(hl), Some(last)) = (trigger, self.last.as_ref()) {
            self.y = std::f32::consts::LN_2 / hl.max(1.0e-3);
            self.off_t.resize(n, Vec3::ZERO);
            self.vel_t.resize(n, Vec3::ZERO);
            self.off_r.resize(n, Vec3::ZERO);
            self.vel_r.resize(n, Vec3::ZERO);
            for j in 0..n {
                self.off_t[j] = last.t[j] - pose.t[j];
                self.vel_t[j] = self.last_vel_t.get(j).copied().unwrap_or(Vec3::ZERO);
                let q = (last.r[j] * pose.r[j].inverse()).normalize();
                let q = if q.w < 0.0 { -q } else { q };
                self.off_r[j] = q.to_scaled_axis();
                self.vel_r[j] = self.last_vel_r.get(j).copied().unwrap_or(Vec3::ZERO);
            }
            self.active = true;
        }
        if self.active && dt > 0.0 {
            let y = self.y;
            let eydt = (-y * dt).exp();
            let mut peak = 0.0f32;
            let step = |x: &mut Vec3, v: &mut Vec3| {
                let j1 = *v + *x * y;
                *x = eydt * (*x + j1 * dt);
                *v = eydt * (*v - j1 * y * dt);
                (x.length() + v.length() * 0.1).max(0.0)
            };
            for j in 0..n {
                let (mut x, mut v) = (self.off_t[j], self.vel_t[j]);
                peak = peak.max(step(&mut x, &mut v));
                self.off_t[j] = x;
                self.vel_t[j] = v;
                let (mut x, mut v) = (self.off_r[j], self.vel_r[j]);
                peak = peak.max(step(&mut x, &mut v));
                self.off_r[j] = x;
                self.vel_r[j] = v;
            }
            if peak < 1.0e-4 {
                self.active = false;
            }
        }
        if self.active {
            for j in 0..n {
                pose.t[j] += self.off_t[j];
                pose.r[j] = (Quat::from_scaled_axis(self.off_r[j]) * pose.r[j]).normalize();
            }
        }
        if let Some(last) = self.last.as_mut() {
            if dt > 1.0e-6 {
                self.last_vel_t.resize(n, Vec3::ZERO);
                self.last_vel_r.resize(n, Vec3::ZERO);
                for j in 0..n {
                    self.last_vel_t[j] = (pose.t[j] - last.t[j]) / dt;
                    let d = (pose.r[j] * last.r[j].inverse()).normalize();
                    let d = if d.w < 0.0 { -d } else { d };
                    self.last_vel_r[j] = d.to_scaled_axis() / dt;
                }
            }
            last.copy_from(pose);
        } else {
            self.last = Some(pose.clone());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// runtime node state
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
struct ClipRt {
    time: f32,
    started: bool,
    delta: Option<RootXf>,
    active: Vec<bool>,
}

#[derive(Clone, Debug, Default)]
struct BsRt {
    phase: f32,
    sx: f32,
    sy: f32,
    init: bool,
    started: bool,
    weights: Vec<f32>,
    active: Vec<bool>,
}

#[derive(Clone, Debug)]
struct SmRt {
    cur: usize,
    prev: Option<usize>,
    state_time: f32,
    fade: f32,
    fade_dur: f32,
    pending_inert: Option<f32>,
    inert: InertOut,
}

#[derive(Clone, Debug, Default)]
struct MmRt {
    clip: u32,
    t: f32,
    time_since: f32,
    init: bool,
    pending_inert: Option<f32>,
    inert: InertOut,
    started: bool,
    active: Vec<bool>,
}

#[derive(Clone, Debug, Default)]
struct LinkedRt {
    current: usize,
    pending: Option<f32>,
    inert: InertOut,
}

#[derive(Clone, Debug, Default)]
enum NodeRt {
    #[default]
    None,
    Clip(ClipRt),
    Bs(BsRt),
    Sm(Box<SmRt>),
    Inert(Box<InertOut>),
    Linked(Box<LinkedRt>),
    Mm(Box<MmRt>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum MontagePhase {
    Playing,
    BlendingOut,
}

#[derive(Clone, Debug)]
struct MontageRt {
    def: usize,
    time: f32,
    section: usize,
    weight: f32,
    phase: MontagePhase,
    rate: f32,
    blend_out: f32,
    next_override: Option<(usize, usize)>,
    active: Vec<bool>,
    started: bool,
    interrupted: bool,
}

/// Replicable montage state (what a network layer must send to keep clients in sync).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MontageSnapshot {
    pub montage: String,
    pub time: f32,
    pub section: String,
    pub rate: f32,
    pub blending_out: bool,
}

fn initial_rt(g: &CompiledGraph, id: usize) -> NodeRt {
    match &g.nodes[id] {
        CNode::Clip { clip, start, .. } => NodeRt::Clip(ClipRt { time: start * g.clips[*clip].duration, ..Default::default() }),
        CNode::Bs1 { .. } | CNode::Bs2 { .. } => NodeRt::Bs(BsRt::default()),
        CNode::Sm(sm) => NodeRt::Sm(Box::new(SmRt { cur: sm.entry, prev: None, state_time: 0.0, fade: 1.0, fade_dur: 0.0, pending_inert: None, inert: InertOut::default() })),
        CNode::Inertialize { .. } => NodeRt::Inert(Box::default()),
        CNode::Linked { default, .. } => NodeRt::Linked(Box::new(LinkedRt { current: *default, pending: None, inert: InertOut::default() })),
        CNode::MotionMatch { .. } => NodeRt::Mm(Box::default()),
        _ => NodeRt::None,
    }
}

// ---------------------------------------------------------------------------------------------
// notifies
// ---------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn fire_notifies(notifies: &[ClipNotify], active: &mut Vec<bool>, from: f32, to: f32, dur: f32, looping: bool, first: bool, weight: f32, source: &str, out: &mut Vec<AnimEvent>) {
    if active.len() < notifies.len() {
        active.resize(notifies.len(), false);
    }
    let from = if first { from - 1.0e-4 } else { from };
    let (k0, k1) = if looping { ((from / dur).floor() as i32, (to / dur).floor() as i32) } else { (0, 0) };
    for (i, n) in notifies.iter().enumerate() {
        if n.duration <= 0.0 {
            if weight < NOTIFY_WEIGHT {
                continue;
            }
            for k in k0..=k1 {
                let at = k as f32 * dur + n.time;
                if from < at && at <= to {
                    out.push(AnimEvent { kind: AnimEventKind::Notify, name: n.name.clone(), payload: n.payload.clone(), source: source.to_string(), weight });
                }
            }
        } else {
            let tm = if looping { to.rem_euclid(dur) } else { to.min(dur) };
            let inside = weight >= NOTIFY_WEIGHT && tm >= n.time && tm < n.time + n.duration;
            let ev = |kind| AnimEvent { kind, name: n.name.clone(), payload: n.payload.clone(), source: source.to_string(), weight };
            match (active[i], inside) {
                (false, true) => out.push(ev(AnimEventKind::StateBegin)),
                (true, true) => out.push(ev(AnimEventKind::StateTick)),
                (true, false) => out.push(ev(AnimEventKind::StateEnd)),
                _ => {}
            }
            active[i] = inside;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// instance
// ---------------------------------------------------------------------------------------------

pub struct AnimGraphInstance {
    graph: Arc<CompiledGraph>,
    params: Vec<[f32; 3]>,
    rt: Vec<NodeRt>,
    w: Vec<f32>,
    leaves: Vec<usize>,
    pool: Vec<Pose>,
    out: Pose,
    pub skin: Vec<[[f32; 4]; 4]>,
    world: Vec<Mat4>,
    events: Vec<AnimEvent>,
    fired_prev: Vec<String>,
    root_tick: RootXf,
    root_acc: RootXf,
    montages: Vec<MontageRt>,
    linked_choice: Vec<usize>,
    morph: [f32; 52],
    named: Vec<(String, f32)>,
    dt: f32,
    tick_count: u64,
    /// Characters can opt out of IK, motion matching search etc. through LOD.
    pub lod_skip_ik: bool,
    sync_leader_phase: Vec<Option<f32>>,
    actor: (Vec3, f32),
    warp_targets: Vec<(String, WarpTarget)>,
    pub warp_settings: WarpSettings,
    /// Secondary motion applied to the animated pose just before skinning.
    jiggle: Option<Box<JiggleRig>>,
    jiggle_saved: Vec<(usize, Quat)>,
}

impl AnimGraphInstance {
    pub fn new(graph: Arc<CompiledGraph>) -> Self {
        let n = graph.joint_count();
        let rt = (0..graph.nodes.len()).map(|i| initial_rt(&graph, i)).collect();
        let mut out = Pose::new(n, graph.curve_names.len());
        out.set_rest(&graph.rest);
        let params = graph.param_defaults.clone();
        let linked_choice = graph.linked.iter().map(|l| l.2).collect();
        let sync_n = graph.sync_groups.len();
        let w = vec![0.0; graph.nodes.len()];
        let mut s = Self {
            skin: Vec::new(),
            world: Vec::new(),
            graph,
            params,
            rt,
            w,
            leaves: Vec::new(),
            pool: Vec::new(),
            out,
            events: Vec::new(),
            fired_prev: Vec::new(),
            root_tick: RootXf::IDENTITY,
            root_acc: RootXf::IDENTITY,
            montages: Vec::new(),
            linked_choice,
            morph: [0.0; 52],
            named: Vec::new(),
            dt: 0.0,
            tick_count: 0,
            lod_skip_ik: false,
            sync_leader_phase: vec![None; sync_n],
            actor: (Vec3::ZERO, 0.0),
            warp_targets: Vec::new(),
            warp_settings: WarpSettings::default(),
            jiggle: None,
            jiggle_saved: Vec::new(),
        };
        let pose = s.out.clone();
        s.compute_skin(&pose);
        s
    }

    pub fn graph(&self) -> &Arc<CompiledGraph> {
        &self.graph
    }

    // ---- jiggle ----
    /// Install (or remove) the jiggle rig. It runs inside every tick between graph evaluation and
    /// skinning, so skin matrices, `joint_world` and sockets all follow the secondary motion.
    /// The rig's joint count must match the graph's skeleton.
    pub fn set_jiggle(&mut self, rig: Option<JiggleRig>) -> bool {
        if let Some(r) = &rig {
            if r.joint_count() != self.graph.joint_count() {
                return false;
            }
        }
        self.jiggle = rig.map(Box::new);
        true
    }
    pub fn jiggle(&self) -> Option<&JiggleRig> {
        self.jiggle.as_deref()
    }
    pub fn jiggle_mut(&mut self) -> Option<&mut JiggleRig> {
        self.jiggle.as_deref_mut()
    }

    // ---- motion warping ----
    /// World transform of the character at the start of the next tick (needed by warp windows).
    pub fn set_actor_transform(&mut self, position: Vec3, yaw: f32) {
        self.actor = (position, yaw);
    }
    /// Register (or replace) the target for `warp:<name>` windows.
    pub fn set_warp_target(&mut self, name: &str, target: WarpTarget) {
        match self.warp_targets.iter_mut().find(|(n, _)| n == name) {
            Some(e) => e.1 = target,
            None => self.warp_targets.push((name.to_string(), target)),
        }
    }
    pub fn clear_warp_target(&mut self, name: &str) {
        self.warp_targets.retain(|(n, _)| n != name);
    }

    /// Warp the root motion `delta` covering clip time `prev..cur` when a registered
    /// `warp:<name>` notify state overlaps it.
    fn warp_step(warp: (&[(String, WarpTarget)], &WarpSettings, (Vec3, f32)), c: &AuthoredClip, notifies: &[ClipNotify], prev: f32, cur: f32, delta: RootXf) -> RootXf {
        let (targets, settings, actor) = warp;
        if targets.is_empty() || cur <= prev {
            return delta;
        }
        for n in notifies {
            let Some(key) = n.name.strip_prefix(WARP_PREFIX) else { continue };
            if n.duration <= 0.0 {
                continue;
            }
            let Some((_, target)) = targets.iter().find(|(k, _)| k == key) else { continue };
            let end = n.time + n.duration;
            if prev >= end - 1.0e-6 || cur <= n.time {
                continue;
            }
            let (a, b) = (prev.max(n.time), cur.min(end));
            let pre = c.root_delta(prev, a, false);
            let mid = c.root_delta(a, b, false);
            let post = c.root_delta(b, cur, false);
            let remaining = c.root_delta(a, end, false);
            let frac = (b - a) / (end - a).max(1.0e-5);
            let w = warped_step(mid, remaining, frac, actor.0, actor.1, target, settings);
            return pre.then(w).then(post);
        }
        delta
    }

    // ---- parameters ----
    pub fn param_index(&self, name: &str) -> Option<usize> {
        self.graph.param_index(name)
    }
    pub fn set_float_idx(&mut self, i: usize, v: f32) {
        self.params[i][0] = if v.is_finite() { v } else { 0.0 };
    }
    pub fn set_float(&mut self, name: &str, v: f32) -> bool {
        match self.param_index(name) {
            Some(i) => {
                self.set_float_idx(i, v);
                true
            }
            None => false,
        }
    }
    pub fn set_bool(&mut self, name: &str, v: bool) -> bool {
        self.set_float(name, if v { 1.0 } else { 0.0 })
    }
    pub fn set_vec3(&mut self, name: &str, v: Vec3) -> bool {
        match self.param_index(name) {
            Some(i) if v.is_finite() => {
                self.params[i] = v.to_array();
                true
            }
            _ => false,
        }
    }
    pub fn set_trigger(&mut self, name: &str) -> bool {
        self.set_float(name, 1.0)
    }
    pub fn float(&self, name: &str) -> Option<f32> {
        self.param_index(name).map(|i| self.params[i][0])
    }

    // ---- outputs ----
    pub fn pose(&self) -> &Pose {
        &self.out
    }
    /// Model-space transform of a joint from the last tick.
    pub fn joint_world(&self, joint: usize) -> Option<Mat4> {
        self.world.get(joint).copied()
    }

    /// Model-space transform of a socket: `local` (offset and rotation) in the space of the named
    /// joint. Weapons, props and effects attach by multiplying this with the entity transform.
    pub fn socket_world(&self, joint: &str, local: Mat4) -> Option<Mat4> {
        let j = self.graph.joint_index(joint)?;
        Some(self.joint_world(j)? * local)
    }

    pub fn skin_matrices(&self) -> &[[[f32; 4]; 4]] {
        &self.skin
    }
    pub fn morph_weights(&self) -> &[f32; 52] {
        &self.morph
    }
    /// Value of a named output curve from the last tick (gameplay / material curves).
    pub fn curve(&self, name: &str) -> Option<f32> {
        let i = self.graph.curve_index(name)?;
        let v = self.out.curves[i];
        (!v.is_nan()).then_some(v)
    }
    /// Curve binding outputs `(output name, value)` from the last tick.
    pub fn bound_outputs(&self) -> &[(String, f32)] {
        &self.named
    }
    pub fn drain_events(&mut self) -> Vec<AnimEvent> {
        std::mem::take(&mut self.events)
    }
    /// Root motion accumulated since the last call, in the character's frame.
    pub fn take_root_motion(&mut self) -> RootXf {
        std::mem::replace(&mut self.root_acc, RootXf::IDENTITY)
    }
    pub fn tick_count(&self) -> u64 {
        self.tick_count
    }

    /// `(state machine node, active state name)` for debug views.
    pub fn active_states(&self) -> Vec<(usize, String)> {
        let mut v = Vec::new();
        for (i, n) in self.graph.nodes.iter().enumerate() {
            if let (CNode::Sm(sm), NodeRt::Sm(rt)) = (n, &self.rt[i]) {
                if self.w[i] > 0.0 || i == self.graph.asset.root {
                    v.push((i, sm.states[rt.cur].0.clone()));
                }
            }
        }
        v
    }

    // ---- linked layers ----
    /// Swap the sub-graph used by a linked layer; the change is inertialized.
    pub fn set_linked_layer(&mut self, layer: &str, option: &str) -> bool {
        let g = self.graph.clone();
        let Some(li) = g.linked.iter().position(|l| l.0 == layer) else { return false };
        let Some(&(_, node)) = g.linked[li].1.iter().find(|o| o.0 == option) else { return false };
        for (i, n) in g.nodes.iter().enumerate() {
            if let CNode::Linked { layer: l, .. } = n {
                if *l == li {
                    if let NodeRt::Linked(rt) = &mut self.rt[i] {
                        if rt.current != node {
                            rt.current = node;
                            rt.pending = Some(0.12);
                            self.reset_subtree(&g, node);
                        }
                    }
                }
            }
        }
        self.linked_choice[li] = node;
        true
    }

    // ---- montages ----
    pub fn play_montage(&mut self, name: &str, rate: f32) -> bool {
        self.play_montage_at(name, rate, None)
    }

    pub fn play_montage_at(&mut self, name: &str, rate: f32, section: Option<&str>) -> bool {
        let g = self.graph.clone();
        let Some(di) = g.montages.iter().position(|m| m.name == name) else { return false };
        let def = &g.montages[di];
        let sec = match section {
            Some(s) => match def.sections.iter().position(|x| x.name == s) {
                Some(i) => i,
                None => return false,
            },
            None => 0,
        };
        for m in &mut self.montages {
            if g.montages[m.def].slot == def.slot && m.phase == MontagePhase::Playing {
                m.phase = MontagePhase::BlendingOut;
                m.interrupted = true;
                m.blend_out = g.montages[m.def].blend_out.max(def.blend_in * 0.5);
            }
        }
        self.montages.push(MontageRt {
            def: di,
            time: def.sections[sec].start,
            section: sec,
            weight: if def.blend_in <= 0.0 { 1.0 } else { 0.0 },
            phase: MontagePhase::Playing,
            rate: if rate.is_finite() && rate != 0.0 { rate } else { 1.0 },
            blend_out: def.blend_out,
            next_override: None,
            active: Vec::new(),
            started: false,
            interrupted: false,
        });
        self.events.push(AnimEvent { kind: AnimEventKind::MontageStarted, name: name.into(), payload: String::new(), source: name.into(), weight: 1.0 });
        true
    }

    pub fn stop_montage(&mut self, name: &str, blend_out: Option<f32>) {
        let g = self.graph.clone();
        for m in &mut self.montages {
            if g.montages[m.def].name == name && m.phase == MontagePhase::Playing {
                m.phase = MontagePhase::BlendingOut;
                m.interrupted = true;
                m.blend_out = blend_out.unwrap_or(g.montages[m.def].blend_out);
            }
        }
    }

    pub fn jump_to_section(&mut self, montage: &str, section: &str) -> bool {
        let g = self.graph.clone();
        for m in &mut self.montages {
            let d = &g.montages[m.def];
            if d.name == montage {
                if let Some(si) = d.sections.iter().position(|s| s.name == section) {
                    m.section = si;
                    m.time = d.sections[si].start;
                    self.events.push(AnimEvent { kind: AnimEventKind::SectionStarted, name: section.into(), payload: String::new(), source: montage.into(), weight: m.weight });
                    return true;
                }
            }
        }
        false
    }

    /// When `from` ends, continue with `to` instead of its authored link.
    pub fn set_next_section(&mut self, montage: &str, from: &str, to: &str) -> bool {
        let g = self.graph.clone();
        for m in &mut self.montages {
            let d = &g.montages[m.def];
            if d.name == montage {
                let f = d.sections.iter().position(|s| s.name == from);
                let t = d.sections.iter().position(|s| s.name == to);
                if let (Some(f), Some(t)) = (f, t) {
                    m.next_override = Some((f, t));
                    return true;
                }
            }
        }
        false
    }

    pub fn is_montage_playing(&self, name: &str) -> bool {
        self.montages.iter().any(|m| self.graph.montages[m.def].name == name)
    }

    pub fn montage_section(&self, name: &str) -> Option<&str> {
        self.montages.iter().find(|m| self.graph.montages[m.def].name == name).map(|m| self.graph.montages[m.def].sections[m.section].name.as_str())
    }

    pub fn montage_snapshots(&self) -> Vec<MontageSnapshot> {
        self.montages
            .iter()
            .map(|m| {
                let d = &self.graph.montages[m.def];
                MontageSnapshot { montage: d.name.clone(), time: m.time, section: d.sections[m.section].name.clone(), rate: m.rate, blending_out: m.phase == MontagePhase::BlendingOut }
            })
            .collect()
    }

    /// Apply replicated state: starts missing montages, corrects drift larger than `snap_s`.
    pub fn apply_montage_snapshots(&mut self, snaps: &[MontageSnapshot], snap_s: f32) {
        for s in snaps {
            if !self.is_montage_playing(&s.montage) && (s.blending_out || !self.play_montage_at(&s.montage, s.rate, Some(&s.section))) {
                continue;
            }
            let g = self.graph.clone();
            for m in &mut self.montages {
                let d = &g.montages[m.def];
                if d.name == s.montage {
                    if (m.time - s.time).abs() > snap_s {
                        m.time = s.time;
                    }
                    if let Some(si) = d.sections.iter().position(|x| x.name == s.section) {
                        m.section = si;
                    }
                    m.rate = s.rate;
                    if s.blending_out {
                        m.phase = MontagePhase::BlendingOut;
                    }
                }
            }
        }
    }

    // ---- pose pool ----
    fn take_pose(&mut self) -> Pose {
        match self.pool.pop() {
            Some(mut p) => {
                p.curves.fill(f32::NAN);
                p
            }
            None => Pose::new(self.graph.joint_count(), self.graph.curve_names.len()),
        }
    }
    fn give_pose(&mut self, p: Pose) {
        self.pool.push(p);
    }

    fn reset_subtree(&mut self, g: &CompiledGraph, id: usize) {
        self.rt[id] = initial_rt(g, id);
        for c in children_of(&g.nodes[id], &g.linked) {
            self.reset_subtree(g, c);
        }
    }

    // ---- tick ----
    pub fn tick(&mut self, dt: f32) {
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.25) } else { 0.0 };
        let g = self.graph.clone();
        self.dt = dt;
        let ev_start = self.events.len();
        self.root_tick = RootXf::IDENTITY;
        self.leaves.clear();
        self.w.fill(0.0);
        self.sync_leader_phase.fill(None);
        self.update_node(&g, g.asset.root, dt, 1.0);
        self.update_montages(&g, dt);
        self.advance_leaves(&g, dt);
        let mut out = self.take_pose();
        self.eval_node(&g, g.asset.root, &mut out);
        self.finish(&g, out);
        self.fired_prev = self.events[ev_start..].iter().filter(|e| e.kind == AnimEventKind::Notify).map(|e| e.name.clone()).collect();
        for (i, k) in g.param_kinds.iter().enumerate() {
            if *k == ParamKind::Trigger {
                self.params[i][0] = 0.0;
            }
        }
        self.root_acc = self.root_acc.then(self.root_tick);
        self.tick_count += 1;
    }

    fn finish(&mut self, g: &CompiledGraph, out: Pose) {
        let old = std::mem::replace(&mut self.out, out);
        self.give_pose(old);
        self.morph = [0.0; 52];
        for &(slot, ch) in &g.morph_slots {
            let v = self.out.curves[slot];
            if !v.is_nan() {
                self.morph[ch] = v.clamp(0.0, 1.0);
            }
        }
        self.named.clear();
        for (slot, scale, bias, name) in &g.bindings {
            let v = self.out.curves[*slot];
            if !v.is_nan() {
                self.named.push((name.clone(), v * scale + bias));
            }
        }
        let mut pose = std::mem::take(&mut self.out);
        if let Some(mut rig) = self.jiggle.take() {
            // simulate on the animated pose, skin it, then restore the graph's own rotations so
            // blends and inertialization never see the secondary motion
            self.jiggle_saved.clear();
            for &b in rig.chain_bones() {
                self.jiggle_saved.push((b, pose.r[b]));
            }
            let actor = JiggleActor::from_yaw(self.actor.0, self.actor.1);
            rig.apply_pose(&mut pose, actor, self.dt);
            self.compute_skin(&pose);
            for &(b, q) in &self.jiggle_saved {
                pose.r[b] = q;
            }
            self.jiggle = Some(rig);
        } else {
            self.compute_skin(&pose);
        }
        self.out = pose;
    }

    /// Skinning matrices for an arbitrary pose of this skeleton (used by LOD interpolation).
    pub fn skin_from_pose(&mut self, pose: &Pose) {
        self.compute_skin(pose);
    }

    fn compute_skin(&mut self, pose: &Pose) {
        let g = self.graph.clone();
        pose.world_matrices(&g.parents, &g.order, &mut self.world);
        self.skin.resize(g.joint_count(), [[0.0; 4]; 4]);
        for j in 0..g.joint_count() {
            let ibm = g.inverse_bind.get(j).copied().unwrap_or(Mat4::IDENTITY);
            self.skin[j] = (self.world[j] * ibm).to_cols_array_2d();
        }
    }

    // ---- update pass ----
    fn param(&self, i: usize) -> f32 {
        self.params[i][0]
    }

    fn norm_time(&self, g: &CompiledGraph, id: usize) -> Option<f32> {
        match (&g.nodes[id], &self.rt[id]) {
            (CNode::Clip { clip, .. }, NodeRt::Clip(rt)) => Some(rt.time / g.clips[*clip].duration),
            (CNode::Bs1 { .. } | CNode::Bs2 { .. }, NodeRt::Bs(rt)) => Some(rt.phase),
            (CNode::Sm(sm), NodeRt::Sm(rt)) => sm.states[rt.cur].1.and_then(|n| self.norm_time(g, n)),
            (CNode::Linked { .. }, NodeRt::Linked(rt)) => self.norm_time(g, rt.current),
            (CNode::MotionMatch { .. }, _) => None,
            _ => None,
        }
    }

    fn cond_true(&self, c: &CCond, state_time: f32, norm: Option<f32>) -> bool {
        match c {
            CCond::Param(i, op, v) => op.test(self.param(*i), *v),
            CCond::Flag(i, v) => (self.param(*i) > 0.5) == *v,
            CCond::Trigger(i) => self.param(*i) > 0.5,
            CCond::Curve(i, op, v) => {
                let c = self.out.curves.get(*i).copied().unwrap_or(f32::NAN);
                !c.is_nan() && op.test(c, *v)
            }
            CCond::StateTime(op, s) => op.test(state_time, *s),
            CCond::NormalizedTime(op, v) => op.test(norm.unwrap_or(1.0), *v),
            CCond::Notify(n) => self.fired_prev.iter().any(|f| f == n),
            CCond::AnyOf(v) => v.iter().any(|c| self.cond_true(c, state_time, norm)),
            CCond::Not(b) => !self.cond_true(b, state_time, norm),
        }
    }

    fn update_node(&mut self, g: &CompiledGraph, id: usize, dt: f32, w: f32) {
        self.w[id] = w;
        match &g.nodes[id] {
            CNode::Clip { .. } | CNode::MotionMatch { .. } => self.leaves.push(id),
            CNode::Bs1 { param, samples, smooth, .. } => {
                let x = self.param(*param);
                let NodeRt::Bs(rt) = &mut self.rt[id] else { return };
                rt.sx = smooth_toward(rt.sx, x, *smooth, dt, !rt.init);
                rt.init = true;
                let (a, b, t) = bs1_interval(samples, rt.sx);
                rt.weights.clear();
                rt.weights.resize(samples.len(), 0.0);
                rt.weights[a] += 1.0 - t;
                rt.weights[b] += t;
                self.leaves.push(id);
            }
            CNode::Bs2 { px, py, clips, tri, smooth, .. } => {
                let (x, y) = (self.param(*px), self.param(*py));
                let NodeRt::Bs(rt) = &mut self.rt[id] else { return };
                rt.sx = smooth_toward(rt.sx, x, *smooth, dt, !rt.init);
                rt.sy = smooth_toward(rt.sy, y, *smooth, dt, !rt.init);
                rt.init = true;
                bs2_weights(tri, Vec2::new(rt.sx, rt.sy), clips.len(), &mut rt.weights);
                self.leaves.push(id);
            }
            CNode::Blend { a, b, alpha, alpha_param } => {
                let al = alpha_param.map_or(*alpha, |p| self.param(p)).clamp(0.0, 1.0);
                if 1.0 - al > EPS_W {
                    self.update_node(g, *a, dt, w * (1.0 - al));
                }
                if al > EPS_W {
                    self.update_node(g, *b, dt, w * al);
                }
            }
            CNode::Layered { base, layers } => {
                self.update_node(g, *base, dt, w);
                for l in layers {
                    let lw = l.wparam.map_or(l.weight, |p| self.param(p)).clamp(0.0, 1.0);
                    if lw > EPS_W {
                        self.update_node(g, l.input, dt, w * lw);
                    }
                }
            }
            CNode::Additive { base, add, weight, wparam } => {
                let aw = wparam.map_or(*weight, |p| self.param(p)).clamp(0.0, 1.0);
                self.update_node(g, *base, dt, w);
                if aw > EPS_W {
                    self.update_node(g, *add, dt, w * aw);
                }
            }
            CNode::Sm(sm) => self.update_sm(g, id, sm, dt, w),
            CNode::Slot { input, .. } | CNode::TwoBone { input, .. } | CNode::Rig { input, .. } | CNode::Foot { input, .. } | CNode::Aim { input, .. } | CNode::PoseAsset { input, .. } | CNode::SetCurve { input, .. } | CNode::Inertialize { input, .. } => {
                self.update_node(g, *input, dt, w)
            }
            CNode::Linked { .. } => {
                let cur = match &self.rt[id] {
                    NodeRt::Linked(l) => l.current,
                    _ => return,
                };
                self.update_node(g, cur, dt, w);
            }
        }
    }

    fn update_sm(&mut self, g: &CompiledGraph, id: usize, sm: &CSm, dt: f32, w: f32) {
        let NodeRt::Sm(mut rt) = std::mem::take(&mut self.rt[id]) else { return };
        rt.state_time += dt;
        let mut hops = 0;
        let mut last_mode = TransitionMode::Cut;
        let mut last_dur = 0.0;
        let mut real_prev = rt.cur;
        let mut changed = false;
        while hops < 8 {
            let norm = sm.states[rt.cur].1.and_then(|n| self.norm_time(g, n));
            let mut best: Option<&CTransition> = None;
            for t in &sm.transitions {
                if t.from.is_some_and(|f| f != rt.cur) || t.to == rt.cur && t.from.is_none() {
                    continue;
                }
                if let Some(et) = t.exit_time {
                    if norm.unwrap_or(1.0) < et {
                        continue;
                    }
                }
                if t.conditions.iter().all(|c| self.cond_true(c, rt.state_time, norm)) && best.is_none_or(|b| t.priority > b.priority) {
                    best = Some(t);
                }
            }
            let Some(t) = best else { break };
            if sm.states[rt.cur].1.is_some() {
                real_prev = rt.cur;
            }
            rt.cur = t.to;
            rt.state_time = 0.0;
            last_mode = t.mode;
            last_dur = t.duration;
            changed = true;
            hops += 1;
            if sm.states[t.to].1.is_some() {
                break;
            }
        }
        if changed {
            if let Some(n) = sm.states[rt.cur].1 {
                self.reset_subtree(g, n);
            }
            match last_mode {
                TransitionMode::Crossfade if last_dur > 0.0 => {
                    rt.prev = Some(real_prev);
                    rt.fade = 0.0;
                    rt.fade_dur = last_dur;
                }
                TransitionMode::Inertial if last_dur > 0.0 => {
                    rt.prev = None;
                    rt.fade = 1.0;
                    rt.pending_inert = Some((last_dur * 0.25).max(0.02));
                }
                _ => {
                    rt.prev = None;
                    rt.fade = 1.0;
                }
            }
        }
        let (mut wp, mut wc) = (0.0, w);
        if rt.prev.is_some() {
            rt.fade = (rt.fade + dt / rt.fade_dur.max(1.0e-4)).min(1.0);
            wp = w * (1.0 - rt.fade);
            wc = w * rt.fade;
            if rt.fade >= 1.0 {
                rt.prev = None;
                wp = 0.0;
                wc = w;
            }
        }
        let (cur_node, prev_node) = (sm.states[rt.cur].1, rt.prev.and_then(|p| sm.states[p].1));
        self.rt[id] = NodeRt::Sm(rt);
        if let Some(n) = cur_node {
            self.update_node(g, n, dt, wc);
        }
        if let (Some(n), true) = (prev_node, wp > 0.0) {
            self.update_node(g, n, dt, wp);
        }
    }

    // ---- montages ----
    fn update_montages(&mut self, g: &CompiledGraph, dt: f32) {
        let mut ms = std::mem::take(&mut self.montages);
        let mut keep = Vec::with_capacity(ms.len());
        for mut m in ms.drain(..) {
            let d = &g.montages[m.def];
            let clip = &g.clips[d.clip];
            // envelope
            match m.phase {
                MontagePhase::Playing => m.weight = if d.blend_in <= 0.0 { 1.0 } else { (m.weight + dt / d.blend_in).min(1.0) },
                MontagePhase::BlendingOut => m.weight -= dt / m.blend_out.max(1.0e-4),
            }
            // time with sections and branching
            let mut remaining = dt * m.rate * d.rate;
            let mut t = m.time;
            let mut guard = 0;
            let mut delta = RootXf::IDENTITY;
            let first = !m.started;
            let from_all = t;
            loop {
                guard += 1;
                let sec = &d.sections[m.section];
                let to_end = sec.end - t;
                if remaining < to_end - 1.0e-6 || guard > 16 {
                    delta = delta.then(clip.root_delta(t, t + remaining.max(0.0), false));
                    t += remaining.max(0.0);
                    break;
                }
                delta = delta.then(clip.root_delta(t, sec.end, false));
                remaining -= to_end.max(0.0);
                let next = match m.next_override {
                    Some((f, to)) if f == m.section => {
                        m.next_override = None;
                        Some(to)
                    }
                    _ => sec.next,
                };
                match next {
                    Some(n) => {
                        m.section = n;
                        t = d.sections[n].start;
                        self.events.push(AnimEvent { kind: AnimEventKind::SectionStarted, name: d.sections[n].name.clone(), payload: String::new(), source: d.name.clone(), weight: m.weight });
                    }
                    None => {
                        t = sec.end;
                        if m.phase == MontagePhase::Playing {
                            m.phase = MontagePhase::BlendingOut;
                            m.blend_out = d.blend_out;
                        }
                        break;
                    }
                }
            }
            // auto blend-out near the natural end
            let last = d.sections.last().map_or(clip.duration, |s| s.end);
            if m.phase == MontagePhase::Playing && d.sections[m.section].next.is_none() && t >= last - d.blend_out {
                m.phase = MontagePhase::BlendingOut;
                m.blend_out = d.blend_out;
            }
            // notifies for the traversed range (sections may jump backwards: treat as continuous
            // forward range when t >= from)
            let (from, to) = if t >= from_all { (from_all, t) } else { (t, t) };
            fire_notifies(&d.notifies, &mut m.active, from, to, clip.duration, false, first, m.weight, &d.name, &mut self.events);
            m.started = true;
            m.time = t;
            if d.root_motion {
                if t > from_all {
                    delta = Self::warp_step((&self.warp_targets, &self.warp_settings, self.actor), clip, &d.notifies, from_all, t, delta);
                }
                self.add_root(delta, m.weight.clamp(0.0, 1.0));
            }
            if m.weight <= 0.0 && m.phase == MontagePhase::BlendingOut {
                let kind = if m.interrupted { AnimEventKind::MontageInterrupted } else { AnimEventKind::MontageEnded };
                self.events.push(AnimEvent { kind, name: d.name.clone(), payload: String::new(), source: d.name.clone(), weight: 0.0 });
                continue;
            }
            keep.push(m);
        }
        self.montages = keep;
    }

    fn add_root(&mut self, d: RootXf, w: f32) {
        self.root_tick.t += self.root_tick.r * d.t * w;
        self.root_tick.r = (self.root_tick.r * Quat::IDENTITY.slerp(d.r, w)).normalize();
    }

    // ---- leaf advance with sync groups ----
    fn advance_leaves(&mut self, g: &CompiledGraph, dt: f32) {
        let leaves = std::mem::take(&mut self.leaves);
        let sync_of = |id: usize| -> Option<&CSync> {
            match &g.nodes[id] {
                CNode::Clip { sync, .. } | CNode::Bs1 { sync, .. } | CNode::Bs2 { sync, .. } => sync.as_ref(),
                _ => None,
            }
        };
        // choose leaders
        let mut leader: Vec<Option<(usize, f32)>> = vec![None; g.sync_groups.len()];
        for &id in &leaves {
            if let Some(s) = sync_of(id) {
                let w = self.w[id];
                let cand_rank = if s.role == SyncRole::Follower { 0 } else { 1 };
                let better = match leader[s.group] {
                    None => true,
                    Some((lid, lw)) => {
                        let lr = if sync_of(lid).is_some_and(|x| x.role == SyncRole::Follower) { 0 } else { 1 };
                        (cand_rank, w) > (lr, lw)
                    }
                };
                if better {
                    leader[s.group] = Some((id, w));
                }
            }
        }
        // first pass: unsynced + leaders
        for &id in &leaves {
            let is_follower = sync_of(id).is_some_and(|s| leader[s.group].is_some_and(|(l, _)| l != id));
            if !is_follower {
                self.advance_leaf(g, id, dt, None);
                if let Some(s) = sync_of(id) {
                    self.sync_leader_phase[s.group] = self.leaf_phase(g, id);
                }
            }
        }
        for &id in &leaves {
            if let Some(s) = sync_of(id) {
                if leader[s.group].is_some_and(|(l, _)| l != id) {
                    let lead_marker = leader[s.group].and_then(|(l, _)| self.leaf_marker_phase(g, l));
                    let phase = self.sync_leader_phase[s.group];
                    let target = match (lead_marker, self.leaf_has_markers(g, id)) {
                        (Some(mp), true) => Some(mp),
                        _ => phase,
                    };
                    self.advance_leaf(g, id, dt, target);
                }
            }
        }
        self.leaves = leaves;
    }

    fn leaf_phase(&self, g: &CompiledGraph, id: usize) -> Option<f32> {
        match (&g.nodes[id], &self.rt[id]) {
            (CNode::Clip { clip, .. }, NodeRt::Clip(rt)) => Some(rt.time / g.clips[*clip].duration),
            (_, NodeRt::Bs(rt)) => Some(rt.phase),
            _ => None,
        }
    }

    fn leaf_marker_phase(&self, g: &CompiledGraph, id: usize) -> Option<f32> {
        if let (CNode::Clip { clip, .. }, NodeRt::Clip(rt)) = (&g.nodes[id], &self.rt[id]) {
            let c = &g.clips[*clip];
            return marker_phase(c, rt.time);
        }
        None
    }

    fn leaf_has_markers(&self, g: &CompiledGraph, id: usize) -> bool {
        matches!(&g.nodes[id], CNode::Clip { clip, .. } if g.clips[*clip].markers.len() >= 2)
    }

    fn advance_leaf(&mut self, g: &CompiledGraph, id: usize, dt: f32, sync_phase: Option<f32>) {
        let w = self.w[id];
        match &g.nodes[id] {
            CNode::Clip { clip, rate, rate_param, looping, .. } => {
                let c = &g.clips[*clip];
                let r = rate * rate_param.map_or(1.0, |p| self.param(p));
                let NodeRt::Clip(rt) = &mut self.rt[id] else { return };
                let prev = rt.time;
                let mut cur = prev + dt * r;
                if let Some(ph) = sync_phase {
                    cur = if c.markers.len() >= 2 { time_from_marker_phase(c, ph).unwrap_or(ph * c.duration) } else { ph * c.duration };
                    if *looping && cur < prev - c.duration * 0.5 {
                        cur += c.duration;
                    }
                }
                let mut delta = c.root_delta(prev, cur, *looping);
                if c.root_motion.enabled && !(*looping && cur >= c.duration) && prev >= 0.0 {
                    delta = Self::warp_step((&self.warp_targets, &self.warp_settings, self.actor), c, &c.notifies, prev, cur, delta);
                }
                fire_notifies(&c.notifies, &mut rt.active, prev, cur, c.duration, *looping, !rt.started, w, &c.name, &mut self.events);
                rt.started = true;
                rt.time = if *looping { cur.rem_euclid(c.duration) } else { cur.clamp(0.0, c.duration) };
                rt.delta = Some(delta);
                if c.root_motion.enabled {
                    self.add_root(delta, w);
                }
            }
            CNode::Bs1 { samples, .. } => {
                let clips: Vec<usize> = samples.iter().map(|s| s.1).collect();
                self.advance_bs(g, id, dt, sync_phase, &clips, w);
            }
            CNode::Bs2 { clips, .. } => {
                let clips = clips.clone();
                self.advance_bs(g, id, dt, sync_phase, &clips, w);
            }
            CNode::MotionMatch { db, clips, vel, facing, interval, halflife } => self.advance_mm(g, id, dt, *db, clips, *vel, *facing, *interval, *halflife, w),
            _ => {}
        }
    }

    fn advance_bs(&mut self, g: &CompiledGraph, id: usize, dt: f32, sync_phase: Option<f32>, clips: &[usize], w: f32) {
        let NodeRt::Bs(rt) = &mut self.rt[id] else { return };
        let len: f32 = clips.iter().zip(&rt.weights).map(|(c, wt)| g.clips[*c].duration * wt).sum::<f32>().max(1.0e-3);
        let prev = rt.phase;
        let mut cur = prev + dt / len;
        if let Some(ph) = sync_phase {
            cur = ph;
            if cur < prev - 0.5 {
                cur += 1.0;
            }
        }
        let mut delta = RootXf::IDENTITY;
        let mut dom = (0usize, -1.0f32);
        for (k, &c) in clips.iter().enumerate() {
            let wk = rt.weights[k];
            if wk <= EPS_W {
                continue;
            }
            let cl = &g.clips[c];
            if cl.root_motion.enabled {
                let d = cl.root_delta(prev * cl.duration, cur * cl.duration, true);
                delta.t += d.t * wk;
                delta.r = (delta.r * Quat::IDENTITY.slerp(d.r, wk)).normalize();
            }
            if wk > dom.1 {
                dom = (k, wk);
            }
        }
        let dc = &g.clips[clips[dom.0]];
        fire_notifies(&dc.notifies, &mut rt.active, prev * dc.duration, cur * dc.duration, dc.duration, true, !rt.started, w, &dc.name, &mut self.events);
        rt.started = true;
        rt.phase = cur.rem_euclid(1.0);
        self.add_root(delta, w);
    }

    #[allow(clippy::too_many_arguments)]
    fn advance_mm(&mut self, g: &CompiledGraph, id: usize, dt: f32, db: usize, clips: &[usize], vel: usize, facing: Option<usize>, interval: f32, halflife: f32, w: f32) {
        let database = &g.search_dbs[db];
        let velocity = Vec2::new(self.params[vel][0], self.params[vel][2]);
        let turn = facing.map_or(0.0, |p| self.param(p));
        let NodeRt::Mm(rt) = &mut self.rt[id] else { return };
        let mut jumped = false;
        if !rt.init {
            let q = database.query_from_frame(0, velocity, turn);
            if let Some(r) = database.search(&q, !0) {
                rt.clip = r.clip;
                rt.t = r.time;
            }
            rt.init = true;
        }
        rt.time_since += dt;
        let cur_frame = database.frame_at(rt.clip, rt.t);
        if rt.time_since >= interval && cur_frame.is_some() {
            rt.time_since = 0.0;
            let q = database.query_from_frame(cur_frame.unwrap_or(0), velocity, turn);
            if let Some(r) = database.search(&q, !0) {
                let cur_cost = cur_frame.map_or(f32::INFINITY, |f| database.frame_cost(f, &q));
                let far = r.clip != rt.clip || (r.time - rt.t).abs() > 0.15;
                if far && r.cost < cur_cost * 0.85 {
                    rt.clip = r.clip;
                    rt.t = r.time;
                    rt.pending_inert = Some(halflife);
                    jumped = true;
                }
            }
        }
        let c = &g.clips[clips[rt.clip as usize]];
        let prev = rt.t;
        let cur = prev + dt;
        let delta = c.root_delta(prev, cur, true);
        fire_notifies(&c.notifies, &mut rt.active, prev, cur, c.duration, true, !rt.started || jumped, w, &c.name, &mut self.events);
        rt.started = true;
        rt.t = cur.rem_euclid(c.duration);
        self.add_root(delta, w);
    }

    // ---- eval pass ----
    fn eval_node(&mut self, g: &CompiledGraph, id: usize, out: &mut Pose) {
        match &g.nodes[id] {
            CNode::Clip { clip, looping, .. } => {
                let NodeRt::Clip(rt) = &self.rt[id] else { return };
                let c = &g.clips[*clip];
                c.sample_into(rt.time, *looping, out);
                c.sample_curves(rt.time, *looping, &g.clip_curve_slots[*clip], &mut out.curves);
            }
            CNode::Bs1 { samples, .. } => {
                let clips: Vec<usize> = samples.iter().map(|s| s.1).collect();
                self.eval_bs(g, id, &clips, out);
            }
            CNode::Bs2 { clips, .. } => {
                let clips = clips.clone();
                self.eval_bs(g, id, &clips, out);
            }
            CNode::Blend { a, b, alpha, alpha_param } => {
                let al = alpha_param.map_or(*alpha, |p| self.param(p)).clamp(0.0, 1.0);
                if al <= EPS_W {
                    self.eval_node(g, *a, out);
                } else if al >= 1.0 - EPS_W {
                    self.eval_node(g, *b, out);
                } else {
                    self.eval_node(g, *a, out);
                    let mut t = self.take_pose();
                    self.eval_node(g, *b, &mut t);
                    out.blend_from(&t, al, None);
                    self.give_pose(t);
                }
            }
            CNode::Layered { base, layers } => {
                self.eval_node(g, *base, out);
                for l in layers {
                    let lw = l.wparam.map_or(l.weight, |p| self.param(p)).clamp(0.0, 1.0);
                    if lw <= EPS_W {
                        continue;
                    }
                    let mut t = self.take_pose();
                    self.eval_node(g, l.input, &mut t);
                    let mask = Some(g.masks[l.mask].as_slice());
                    if l.additive {
                        out.add_local(&t, lw, mask);
                    } else {
                        out.blend_from(&t, lw, mask);
                    }
                    self.give_pose(t);
                }
            }
            CNode::Additive { base, add, weight, wparam } => {
                self.eval_node(g, *base, out);
                let aw = wparam.map_or(*weight, |p| self.param(p)).clamp(0.0, 1.0);
                if aw > EPS_W {
                    let mut t = self.take_pose();
                    self.eval_node(g, *add, &mut t);
                    let mesh = matches!(&g.nodes[*add], CNode::Clip { clip, .. } if g.clips[*clip].additive_space == crate::anim_clip::AdditiveSpace::Mesh);
                    if mesh {
                        out.add_mesh_space(&t, &g.parents, &g.order, aw, None);
                    } else {
                        out.add_local(&t, aw, None);
                    }
                    self.give_pose(t);
                }
            }
            CNode::Sm(sm) => self.eval_sm(g, id, sm, out),
            CNode::Slot { slot, input, mask } => {
                self.eval_node(g, *input, out);
                let slot = *slot;
                let mask = mask.map(|m| g.masks[m].as_slice());
                let mut t = self.take_pose();
                for mi in 0..self.montages.len() {
                    let m = &self.montages[mi];
                    let d = &g.montages[m.def];
                    if d.slot != slot || m.weight <= EPS_W {
                        continue;
                    }
                    let (time, wt) = (m.time, m.weight.clamp(0.0, 1.0));
                    t.curves.fill(f32::NAN);
                    let c = &g.clips[d.clip];
                    c.sample_into(time, false, &mut t);
                    c.sample_curves(time, false, &g.clip_curve_slots[d.clip], &mut t.curves);
                    out.blend_from(&t, wt, mask);
                }
                self.give_pose(t);
            }
            CNode::Linked { .. } => {
                let NodeRt::Linked(mut rt) = std::mem::take(&mut self.rt[id]) else { return };
                self.eval_node(g, rt.current, out);
                let trig = rt.pending.take();
                rt.inert.post(out, trig, self.dt);
                self.rt[id] = NodeRt::Linked(rt);
            }
            CNode::Inertialize { input, halflife, trigger } => {
                self.eval_node(g, *input, out);
                let NodeRt::Inert(mut rt) = std::mem::take(&mut self.rt[id]) else { return };
                let trig = trigger.is_some_and(|p| self.param(p) > 0.5).then_some(*halflife);
                rt.post(out, trig, self.dt);
                self.rt[id] = NodeRt::Inert(rt);
            }
            CNode::TwoBone { input, bones, target, pole, wparam, weight } => {
                self.eval_node(g, *input, out);
                let wt = wparam.map_or(*weight, |p| self.param(p)).clamp(0.0, 1.0);
                if wt > EPS_W && !self.lod_skip_ik {
                    let tg = Vec3::from_array(self.params[*target]);
                    let pl = pole.map(|p| Vec3::from_array(self.params[p]));
                    solve_two_bone_chain(&g.topo, out, *bones, tg, pl, wt, &[None, None, None]);
                }
            }
            CNode::Rig { input, rig, eff, poles, full_body, weight } => {
                self.eval_node(g, *input, out);
                if *weight > EPS_W && !self.lod_skip_ik {
                    let mut t = RigTargets::default();
                    for (name, p) in eff {
                        t.pos.insert(name.clone(), Vec3::from_array(self.params[*p]));
                        t.weights.insert(name.clone(), *weight);
                    }
                    for (name, p) in poles {
                        t.poles.insert(name.clone(), Vec3::from_array(self.params[*p]));
                    }
                    let r = &g.rigs[*rig];
                    if *full_body {
                        r.solve_full_body(out, &t);
                    } else {
                        r.solve(out, &t, 6);
                    }
                }
            }
            CNode::Foot { input, fp, limits, gl, gr, weight } => {
                self.eval_node(g, *input, out);
                if *weight > EPS_W && !self.lod_skip_ik {
                    fp.solve(&g.topo, out, [self.param(*gl), self.param(*gr)], *weight, [&limits[0], &limits[1]]);
                }
            }
            CNode::Aim { input, yaw, pitch, bones, weights, max_yaw, max_pitch, weight } => {
                self.eval_node(g, *input, out);
                apply_aim(out, bones, weights, self.param(*yaw).to_radians(), self.param(*pitch).to_radians(), *max_yaw, *max_pitch, *weight);
            }
            CNode::PoseAsset { input, asset, drivers } => {
                self.eval_node(g, *input, out);
                let pa = &g.pose_assets[*asset];
                for (pi, driver) in drivers {
                    let wt = match driver {
                        Driver::Param(p) => self.param(*p),
                        Driver::Curve(c) => {
                            let v = out.curves.get(*c).copied().unwrap_or(f32::NAN);
                            if v.is_nan() { 0.0 } else { v }
                        }
                    }
                    .clamp(0.0, 1.0);
                    if wt <= EPS_W {
                        continue;
                    }
                    let pose = &pa.poses[*pi].1;
                    for j in 0..out.t.len() {
                        match &pa.base {
                            Some(b) => {
                                out.t[j] += (pose[j].translation - b[j].translation) * wt;
                                let d = (pose[j].rotation * b[j].rotation.inverse()).normalize();
                                out.r[j] = (Quat::IDENTITY.slerp(d, wt) * out.r[j]).normalize();
                            }
                            None => {
                                out.t[j] = out.t[j].lerp(pose[j].translation, wt);
                                out.r[j] = out.r[j].slerp(pose[j].rotation, wt);
                                out.s[j] = out.s[j].lerp(pose[j].scale, wt);
                            }
                        }
                    }
                }
            }
            CNode::SetCurve { input, curve, param } => {
                self.eval_node(g, *input, out);
                out.curves[*curve] = self.param(*param);
            }
            CNode::MotionMatch { clips, .. } => {
                let NodeRt::Mm(mut rt) = std::mem::take(&mut self.rt[id]) else { return };
                let ci = clips[rt.clip as usize];
                let c = &g.clips[ci];
                c.sample_into(rt.t, true, out);
                c.sample_curves(rt.t, true, &g.clip_curve_slots[ci], &mut out.curves);
                let trig = rt.pending_inert.take();
                rt.inert.post(out, trig, self.dt);
                self.rt[id] = NodeRt::Mm(rt);
            }
        }
    }

    fn eval_bs(&mut self, g: &CompiledGraph, id: usize, clips: &[usize], out: &mut Pose) {
        let weights = match &self.rt[id] {
            NodeRt::Bs(rt) => rt.weights.clone(),
            _ => return,
        };
        let phase = match &self.rt[id] {
            NodeRt::Bs(rt) => rt.phase,
            _ => 0.0,
        };
        let mut t = self.take_pose();
        let mut acc = 0.0f32;
        let mut first = true;
        for (k, &c) in clips.iter().enumerate() {
            let wk = weights.get(k).copied().unwrap_or(0.0);
            if wk <= EPS_W * 0.1 {
                continue;
            }
            let cl = &g.clips[c];
            let time = phase * cl.duration;
            if first {
                cl.sample_into(time, true, out);
                cl.sample_curves(time, true, &g.clip_curve_slots[c], &mut out.curves);
                first = false;
                acc = wk;
            } else {
                t.curves.fill(f32::NAN);
                cl.sample_into(time, true, &mut t);
                cl.sample_curves(time, true, &g.clip_curve_slots[c], &mut t.curves);
                out.blend_from(&t, wk / (acc + wk), None);
                acc += wk;
            }
        }
        self.give_pose(t);
    }

    fn eval_sm(&mut self, g: &CompiledGraph, id: usize, sm: &CSm, out: &mut Pose) {
        let NodeRt::Sm(mut rt) = std::mem::take(&mut self.rt[id]) else { return };
        match sm.states[rt.cur].1 {
            Some(n) => self.eval_node(g, n, out),
            None => {
                if let Some(l) = rt.inert.last.as_ref() {
                    out.copy_from(l);
                } else {
                    out.set_rest(&g.rest);
                }
            }
        }
        if let (Some(p), true) = (rt.prev, rt.fade < 1.0) {
            if let Some(pn) = sm.states[p].1 {
                let mut t = self.take_pose();
                self.eval_node(g, pn, &mut t);
                out.blend_from(&t, 1.0 - rt.fade, None);
                self.give_pose(t);
            }
        }
        let trig = rt.pending_inert.take();
        rt.inert.post(out, trig, self.dt);
        self.rt[id] = NodeRt::Sm(rt);
    }
}

// ---------------------------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------------------------

fn smooth_toward(cur: f32, target: f32, smooth: f32, dt: f32, snap: bool) -> f32 {
    if snap || smooth <= 1.0e-4 {
        target
    } else {
        cur + (target - cur) * (1.0 - (-dt / smooth).exp())
    }
}

fn bs1_interval(samples: &[(f32, usize)], x: f32) -> (usize, usize, f32) {
    let n = samples.len();
    if n == 1 || x <= samples[0].0 {
        return (0, 0, 0.0);
    }
    if x >= samples[n - 1].0 {
        return (n - 1, n - 1, 0.0);
    }
    let hi = samples.partition_point(|s| s.0 < x).clamp(1, n - 1);
    let lo = hi - 1;
    (lo, hi, (x - samples[lo].0) / (samples[hi].0 - samples[lo].0).max(1.0e-6))
}

/// Barycentric weights of the closest point of the triangulated sample set to `p`.
pub fn bs2_weights(tri: &Bs2Tri, p: Vec2, n: usize, out: &mut Vec<f32>) {
    out.clear();
    out.resize(n, 0.0);
    let p = p / tri.scale;
    let mut best = (f32::INFINITY, [0usize; 3], [0.0f32; 3]);
    for t in &tri.tris {
        let (a, b, c) = (tri.pts[t[0]], tri.pts[t[1]], tri.pts[t[2]]);
        let (cp, bary) = closest_on_triangle(p, a, b, c);
        let d = (cp - p).length_squared();
        if d < best.0 {
            best = (d, *t, bary);
        }
        if d < 1.0e-12 {
            break;
        }
    }
    for k in 0..3 {
        out[best.1[k]] += best.2[k];
    }
    let s: f32 = out.iter().sum();
    if s > 1.0e-6 {
        out.iter_mut().for_each(|w| *w /= s);
    } else {
        out[0] = 1.0;
    }
}

fn closest_on_triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> (Vec2, [f32; 3]) {
    // Ericson, Real-Time Collision Detection
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3).max(1.0e-12);
        return (a + ab * v, [1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6).max(1.0e-12);
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1.0e-12);
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc).max(1.0e-12);
    let v = vb * denom;
    let w = vc * denom;
    (a + ab * v + ac * w, [1.0 - v - w, v, w])
}

fn marker_phase(c: &AuthoredClip, t: f32) -> Option<f32> {
    let m = &c.markers;
    if m.len() < 2 {
        return None;
    }
    let t = t.rem_euclid(c.duration);
    let n = m.len();
    // find the segment [m[i], m[i+1]) on the ring that contains t
    for i in 0..n {
        let a = m[i].time;
        let b = if i + 1 < n { m[i + 1].time } else { m[0].time + c.duration };
        let tt = if t < a && i + 1 == n { t + c.duration } else { t };
        if tt >= a && tt < b {
            return Some((i as f32 + (tt - a) / (b - a).max(1.0e-6)) / n as f32);
        }
    }
    Some(0.0)
}

fn time_from_marker_phase(c: &AuthoredClip, ph: f32) -> Option<f32> {
    let m = &c.markers;
    let n = m.len();
    if n < 2 {
        return None;
    }
    let x = ph.rem_euclid(1.0) * n as f32;
    let i = (x.floor() as usize).min(n - 1);
    let f = x - i as f32;
    let a = m[i].time;
    let b = if i + 1 < n { m[i + 1].time } else { m[0].time + c.duration };
    Some((a + (b - a) * f).rem_euclid(c.duration))
}

/// Evaluate many characters across worker threads. Instances are independent, so the result does
/// not depend on thread count or scheduling.
pub fn tick_batch(instances: &mut [AnimGraphInstance], dt: f32) {
    // A tick is a few microseconds, so hand each worker a block of characters instead of one.
    const BLOCK: usize = 32;
    if instances.len() <= BLOCK {
        instances.iter_mut().for_each(|i| i.tick(dt));
    } else {
        instances.par_chunks_mut(BLOCK).for_each(|chunk| chunk.iter_mut().for_each(|i| i.tick(dt)));
    }
}

#[cfg(test)]
mod tests;
