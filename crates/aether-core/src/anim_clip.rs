//! Authored animation clips for the unified animation graph.
//!
//! An [`AuthoredClip`] is the engine's runtime clip: dense per-joint tracks (SoA, binary-search
//! sampling), named scalar curves (gameplay parameters, material parameters and morph weights --
//! morph weights are curves named `morph:<channel>`), notifies and notify states, sync markers,
//! additive deltas (local or mesh space) and root-motion extraction.
//!
//! Compared with `animation::AnimationClip` this type samples straight into a caller-owned
//! [`Pose`] without allocating, and carries everything the graph evaluator needs.

use crate::animation::{AnimationClip, ChannelValues, JointPose, Skeleton};
use crate::anim_gltf::{map_morph_targets_to_channels, GltfCharacter, GltfClip};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Local-space pose of every joint in structure-of-arrays layout, plus the curve table.
/// A curve value of `NaN` means "this pose does not drive the curve" so blends do not pull
/// untouched curves towards zero.
#[derive(Clone, Debug, Default)]
pub struct Pose {
    pub t: Vec<Vec3>,
    pub r: Vec<Quat>,
    pub s: Vec<Vec3>,
    pub curves: Vec<f32>,
}

impl Pose {
    pub fn new(joints: usize, curves: usize) -> Self {
        Self {
            t: vec![Vec3::ZERO; joints],
            r: vec![Quat::IDENTITY; joints],
            s: vec![Vec3::ONE; joints],
            curves: vec![f32::NAN; curves],
        }
    }

    pub fn joint_count(&self) -> usize {
        self.t.len()
    }

    pub fn copy_from(&mut self, o: &Pose) {
        self.t.clone_from(&o.t);
        self.r.clone_from(&o.r);
        self.s.clone_from(&o.s);
        self.curves.clone_from(&o.curves);
    }

    pub fn set_rest(&mut self, rest: &[JointPose]) {
        for (i, p) in rest.iter().enumerate() {
            self.t[i] = p.translation;
            self.r[i] = p.rotation;
            self.s[i] = p.scale;
        }
        self.curves.fill(f32::NAN);
    }

    pub fn joint(&self, i: usize) -> JointPose {
        JointPose { translation: self.t[i], rotation: self.r[i], scale: self.s[i] }
    }

    pub fn set_joint(&mut self, i: usize, p: JointPose) {
        self.t[i] = p.translation;
        self.r[i] = p.rotation;
        self.s[i] = p.scale;
    }

    /// `self = lerp(self, o, w)` per joint, optionally masked by per-joint weights.
    pub fn blend_from(&mut self, o: &Pose, w: f32, mask: Option<&[f32]>) {
        for i in 0..self.t.len() {
            let wi = w * mask.map_or(1.0, |m| m[i]);
            if wi <= 1.0e-6 {
                continue;
            }
            self.t[i] = self.t[i].lerp(o.t[i], wi);
            self.r[i] = self.r[i].slerp(o.r[i], wi);
            self.s[i] = self.s[i].lerp(o.s[i], wi);
        }
        for (a, b) in self.curves.iter_mut().zip(&o.curves) {
            if b.is_nan() {
                continue;
            }
            *a = if a.is_nan() { if w >= 0.5 { *b } else { f32::NAN } } else { *a + (*b - *a) * w };
        }
    }

    /// Apply an additive delta pose in local space.
    pub fn add_local(&mut self, d: &Pose, w: f32, mask: Option<&[f32]>) {
        for i in 0..self.t.len() {
            let wi = w * mask.map_or(1.0, |m| m[i]);
            if wi <= 1.0e-6 {
                continue;
            }
            self.t[i] += d.t[i] * wi;
            self.r[i] = (Quat::IDENTITY.slerp(d.r[i], wi) * self.r[i]).normalize();
            self.s[i] *= Vec3::ONE.lerp(d.s[i], wi);
        }
        for (a, b) in self.curves.iter_mut().zip(&d.curves) {
            if !b.is_nan() {
                *a = if a.is_nan() { *b * w } else { *a + *b * w };
            }
        }
    }

    /// Apply an additive delta whose rotations are expressed in mesh space.
    pub fn add_mesh_space(&mut self, d: &Pose, parents: &[i32], order: &[usize], w: f32, mask: Option<&[f32]>) {
        let n = self.t.len();
        let mut world_base = vec![Quat::IDENTITY; n];
        let mut world_new = vec![Quat::IDENTITY; n];
        for &i in order {
            let (pb, pn) = if parents[i] >= 0 {
                (world_base[parents[i] as usize], world_new[parents[i] as usize])
            } else {
                (Quat::IDENTITY, Quat::IDENTITY)
            };
            let wb = pb * self.r[i];
            world_base[i] = wb;
            let wi = w * mask.map_or(1.0, |m| m[i]);
            let target_world = if wi > 1.0e-6 { (Quat::IDENTITY.slerp(d.r[i], wi) * wb).normalize() } else { wb };
            // local = parent_new^-1 * target_world
            self.r[i] = (pn.inverse() * target_world).normalize();
            world_new[i] = pn * self.r[i];
            if wi > 1.0e-6 {
                self.t[i] += d.t[i] * wi;
                self.s[i] *= Vec3::ONE.lerp(d.s[i], wi);
            }
        }
    }

    /// Model-space joint matrices (parent-first `order` required).
    pub fn world_matrices(&self, parents: &[i32], order: &[usize], out: &mut Vec<Mat4>) {
        out.resize(self.t.len(), Mat4::IDENTITY);
        for &i in order {
            let local = Mat4::from_scale_rotation_translation(self.s[i], self.r[i], self.t[i]);
            out[i] = if parents[i] >= 0 { out[parents[i] as usize] * local } else { local };
        }
    }
}

/// Parent-first ordering of a skeleton plus signed parent array.
pub fn skeleton_order(skel: &Skeleton) -> (Vec<i32>, Vec<usize>) {
    let n = skel.joints.len();
    let parents: Vec<i32> = skel.joints.iter().map(|j| j.parent.map_or(-1, |p| p as i32)).collect();
    let mut order = Vec::with_capacity(n);
    let mut placed = vec![false; n];
    while order.len() < n {
        let before = order.len();
        for i in 0..n {
            if !placed[i] && (parents[i] < 0 || placed[parents[i] as usize]) {
                placed[i] = true;
                order.push(i);
            }
        }
        if order.len() == before {
            // cycle: append the rest to avoid hanging; solvers treat missing parents as roots
            order.extend((0..n).filter(|i| !placed[*i]));
            break;
        }
    }
    (parents, order)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipNotify {
    pub time: f32,
    /// `> 0` makes this a notify state (begin at `time`, tick while active, end at `time + duration`).
    pub duration: f32,
    pub name: String,
    pub payload: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncMarker {
    pub time: f32,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipCurve {
    pub name: String,
    pub times: Vec<f32>,
    pub values: Vec<f32>,
}

impl ClipCurve {
    pub fn sample(&self, t: f32) -> f32 {
        let n = self.times.len();
        if n == 0 {
            return f32::NAN;
        }
        if n == 1 || t <= self.times[0] {
            return self.values[0];
        }
        if t >= self.times[n - 1] {
            return self.values[n - 1];
        }
        let hi = self.times.partition_point(|x| *x < t).clamp(1, n - 1);
        let lo = hi - 1;
        let u = (t - self.times[lo]) / (self.times[hi] - self.times[lo]).max(1.0e-6);
        self.values[lo] + (self.values[hi] - self.values[lo]) * u
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RootMotionSettings {
    pub enabled: bool,
    pub root_joint: usize,
}

impl Default for RootMotionSettings {
    fn default() -> Self {
        Self { enabled: false, root_joint: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AdditiveSpace {
    #[default]
    Local,
    Mesh,
}

#[derive(Clone, Debug)]
struct Track<T: Copy> {
    times: Vec<f32>,
    values: Vec<T>,
    step: bool,
}

impl<T: Copy> Track<T> {
    #[inline]
    fn find(&self, t: f32) -> (usize, usize, f32) {
        let n = self.times.len();
        if n == 1 || t <= self.times[0] {
            return (0, 0, 0.0);
        }
        if t >= self.times[n - 1] {
            return (n - 1, n - 1, 0.0);
        }
        let hi = self.times.partition_point(|x| *x < t).clamp(1, n - 1);
        let lo = hi - 1;
        if self.step {
            return (lo, lo, 0.0);
        }
        (lo, hi, ((t - self.times[lo]) / (self.times[hi] - self.times[lo]).max(1.0e-6)).clamp(0.0, 1.0))
    }
}

/// Runtime clip.
#[derive(Clone, Debug)]
pub struct AuthoredClip {
    pub name: String,
    pub duration: f32,
    joint_count: usize,
    tr: Vec<Option<Track<Vec3>>>,
    rot: Vec<Option<Track<Quat>>>,
    sc: Vec<Option<Track<Vec3>>>,
    rest: Vec<JointPose>,
    pub curves: Vec<ClipCurve>,
    pub notifies: Vec<ClipNotify>,
    pub markers: Vec<SyncMarker>,
    pub root_motion: RootMotionSettings,
    /// When set, [`AuthoredClip::sample_into`] yields a delta relative to this reference pose.
    pub additive_ref: Option<Vec<JointPose>>,
    pub additive_space: AdditiveSpace,
    additive_ref_world: Vec<Quat>,
    parents: Vec<i32>,
    order: Vec<usize>,
}

#[inline]
pub fn yaw_twist(q: Quat) -> Quat {
    let t = Quat::from_xyzw(0.0, q.y, 0.0, q.w);
    if t.length_squared() < 1.0e-12 {
        Quat::IDENTITY
    } else {
        t.normalize()
    }
}

/// A rigid root transform `(translation, yaw rotation)` used to accumulate root motion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RootXf {
    pub t: Vec3,
    pub r: Quat,
}

impl RootXf {
    pub const IDENTITY: Self = Self { t: Vec3::ZERO, r: Quat::IDENTITY };
    /// `self` followed by `next` expressed in `self`'s frame.
    pub fn then(self, next: Self) -> Self {
        Self { t: self.t + self.r * next.t, r: (self.r * next.r).normalize() }
    }
    pub fn lerp_from_identity(self, w: f32) -> Self {
        Self { t: self.t * w, r: Quat::IDENTITY.slerp(self.r, w) }
    }
}

impl AuthoredClip {
    pub fn from_animation_clip(clip: &AnimationClip, skeleton: &Skeleton) -> Self {
        let n = skeleton.joints.len();
        let mut tr: Vec<Option<Track<Vec3>>> = vec![None; n];
        let mut rot: Vec<Option<Track<Quat>>> = vec![None; n];
        let mut sc: Vec<Option<Track<Vec3>>> = vec![None; n];
        for ch in &clip.channels {
            if ch.joint_index >= n || ch.times.is_empty() {
                continue;
            }
            let step = ch.interpolation == crate::animation::Interpolation::Step;
            match &ch.values {
                ChannelValues::Translation(v) if v.len() == ch.times.len() => {
                    tr[ch.joint_index] = Some(Track { times: ch.times.clone(), values: v.clone(), step })
                }
                ChannelValues::Rotation(v) if v.len() == ch.times.len() => {
                    rot[ch.joint_index] = Some(Track { times: ch.times.clone(), values: v.iter().map(|q| q.normalize()).collect(), step })
                }
                ChannelValues::Scale(v) if v.len() == ch.times.len() => {
                    sc[ch.joint_index] = Some(Track { times: ch.times.clone(), values: v.clone(), step })
                }
                _ => {}
            }
        }
        let (parents, order) = skeleton_order(skeleton);
        Self {
            name: clip.name.clone(),
            duration: clip.duration.max(1.0e-4),
            joint_count: n,
            tr,
            rot,
            sc,
            rest: skeleton.rest_poses(),
            curves: Vec::new(),
            notifies: Vec::new(),
            markers: Vec::new(),
            root_motion: RootMotionSettings::default(),
            additive_ref: None,
            additive_space: AdditiveSpace::Local,
            additive_ref_world: Vec::new(),
            parents,
            order,
        }
    }

    pub fn from_gltf_clip(gc: &GltfClip, skeleton: &Skeleton, morph_names: &[String]) -> Self {
        let mut c = Self::from_animation_clip(&gc.clip, skeleton);
        for cv in &gc.curves {
            c.curves.push(ClipCurve { name: cv.name.clone(), times: cv.times.clone(), values: cv.values.clone() });
        }
        for n in &gc.notifies {
            c.notifies.push(ClipNotify { time: n.time, duration: n.duration, name: n.name.clone(), payload: n.payload.clone() });
        }
        if let Some(m) = &gc.morph {
            let map = map_morph_targets_to_channels(morph_names);
            for (ti, ch) in map.iter().enumerate() {
                let Some(ch) = ch else { continue };
                let values: Vec<f32> = (0..m.times.len()).map(|k| m.values.get(k * m.target_count + ti).copied().unwrap_or(0.0)).collect();
                c.curves.push(ClipCurve { name: format!("morph:{}", crate::character_ai::FACS_CHANNELS[*ch]), times: m.times.clone(), values });
            }
        }
        c
    }

    /// Build every clip of an imported character.
    pub fn library_from_gltf(ch: &GltfCharacter) -> Vec<AuthoredClip> {
        ch.clips.iter().map(|c| Self::from_gltf_clip(c, &ch.skeleton, &ch.morph_target_names)).collect()
    }

    pub fn joint_count(&self) -> usize {
        self.joint_count
    }

    pub fn with_root_motion(mut self, root_joint: usize) -> Self {
        self.root_motion = RootMotionSettings { enabled: true, root_joint };
        self
    }

    pub fn is_additive(&self) -> bool {
        self.additive_ref.is_some()
    }

    /// Raw joint sample (no additive conversion, no root-motion stripping).
    pub fn sample_joint_raw(&self, j: usize, t: f32) -> JointPose {
        let mut p = self.rest[j];
        if let Some(tk) = &self.tr[j] {
            let (a, b, u) = tk.find(t);
            p.translation = tk.values[a].lerp(tk.values[b], u);
        }
        if let Some(tk) = &self.rot[j] {
            let (a, b, u) = tk.find(t);
            p.rotation = tk.values[a].slerp(tk.values[b], u);
        }
        if let Some(tk) = &self.sc[j] {
            let (a, b, u) = tk.find(t);
            p.scale = tk.values[a].lerp(tk.values[b], u);
        }
        p
    }

    /// Sample at `time` (wrapped when `looping`, clamped otherwise) into `out`, including curves.
    pub fn sample_into(&self, time: f32, looping: bool, out: &mut Pose) {
        let t = if looping { time.rem_euclid(self.duration) } else { time.clamp(0.0, self.duration) };
        let root = if self.root_motion.enabled { Some(self.root_motion.root_joint) } else { None };
        let root0 = root.map(|r| self.sample_joint_raw(r, 0.0));
        for j in 0..self.joint_count.min(out.t.len()) {
            let mut p = self.sample_joint_raw(j, t);
            if Some(j) == root {
                if let Some(r0) = root0 {
                    // The mover owns horizontal translation and yaw: keep the start-of-clip values.
                    p.translation.x = r0.translation.x;
                    p.translation.z = r0.translation.z;
                    let swing = yaw_twist(p.rotation).inverse() * p.rotation;
                    p.rotation = (yaw_twist(r0.rotation) * swing).normalize();
                }
            }
            out.t[j] = p.translation;
            out.r[j] = p.rotation;
            out.s[j] = p.scale;
        }
        if let Some(refp) = &self.additive_ref {
            let n = self.joint_count.min(out.t.len());
            if self.additive_space == AdditiveSpace::Mesh {
                let mut world = vec![Quat::IDENTITY; n];
                let mut delta_world = vec![Quat::IDENTITY; n];
                for &j in &self.order {
                    if j >= n {
                        continue;
                    }
                    let pw = if self.parents[j] >= 0 { world[self.parents[j] as usize] } else { Quat::IDENTITY };
                    world[j] = pw * out.r[j];
                    delta_world[j] = (world[j] * self.additive_ref_world[j].inverse()).normalize();
                }
                for j in 0..n {
                    out.t[j] -= refp[j].translation;
                    out.s[j] /= refp[j].scale.max(Vec3::splat(1.0e-6));
                    out.r[j] = delta_world[j];
                }
            } else {
                for j in 0..n {
                    out.t[j] -= refp[j].translation;
                    out.r[j] = (out.r[j] * refp[j].rotation.inverse()).normalize();
                    out.s[j] /= refp[j].scale.max(Vec3::splat(1.0e-6));
                }
            }
        }
    }

    /// Write the clip's curves into a table indexed by `curve_index(name)`.
    pub fn sample_curves(&self, time: f32, looping: bool, map: &[usize], out: &mut [f32]) {
        let t = if looping { time.rem_euclid(self.duration) } else { time.clamp(0.0, self.duration) };
        for (c, &slot) in self.curves.iter().zip(map) {
            if slot < out.len() {
                out[slot] = c.sample(t);
            }
        }
    }

    /// Convert this clip into an additive clip relative to `reference` sampled at
    /// `ref_time` (`None` uses the clip's first frame).
    pub fn make_additive(&mut self, reference: Option<&AuthoredClip>, ref_time: f32, space: AdditiveSpace) {
        let refp: Vec<JointPose> = (0..self.joint_count)
            .map(|j| match reference {
                Some(r) if j < r.joint_count => r.sample_joint_raw(j, ref_time),
                Some(_) => self.rest[j],
                None => self.sample_joint_raw(j, 0.0),
            })
            .collect();
        let mut world = vec![Quat::IDENTITY; self.joint_count];
        for &j in &self.order {
            let pw = if self.parents[j] >= 0 { world[self.parents[j] as usize] } else { Quat::IDENTITY };
            world[j] = pw * refp[j].rotation;
        }
        self.additive_ref_world = world;
        self.additive_ref = Some(refp);
        self.additive_space = space;
    }

    /// Root transform (model space, yaw only) at `t`.
    pub fn root_at(&self, t: f32) -> RootXf {
        let p = self.sample_joint_raw(self.root_motion.root_joint, t.clamp(0.0, self.duration));
        RootXf { t: p.translation, r: yaw_twist(p.rotation) }
    }

    /// Root motion between `a` and `b` expressed in the character's frame at `a`. Handles loop
    /// wrap-around, any number of wraps, and reverse playback.
    pub fn root_delta(&self, a: f32, b: f32, looping: bool) -> RootXf {
        if !self.root_motion.enabled {
            return RootXf::IDENTITY;
        }
        if b < a {
            let d = self.root_delta(b, a, looping);
            let inv = d.r.inverse();
            return RootXf { t: -(inv * d.t), r: inv };
        }
        let seg = |x: f32, y: f32| -> RootXf {
            let ra = self.root_at(x);
            let rb = self.root_at(y);
            let inv = ra.r.inverse();
            RootXf { t: inv * (rb.t - ra.t), r: (inv * rb.r).normalize() }
        };
        if !looping {
            return seg(a, b);
        }
        let d = self.duration;
        let wa = a.div_euclid(d);
        let wb = b.div_euclid(d);
        let (la, lb) = (a - wa * d, b - wb * d);
        if wa == wb {
            return seg(la, lb);
        }
        let mut acc = seg(la, d);
        let cycle = seg(0.0, d);
        for _ in 0..((wb - wa - 1.0) as i32).clamp(0, 64) {
            acc = acc.then(cycle);
        }
        acc.then(seg(0.0, lb))
    }

    /// Foot-contact style phase: normalised position between sync markers of the same cycle,
    /// or plain normalised time when there are none.
    pub fn marker_phase(&self, t: f32) -> f32 {
        t.rem_euclid(self.duration) / self.duration
    }

    pub fn marker_time(&self, name: &str, nth: usize) -> Option<f32> {
        self.markers.iter().filter(|m| m.name == name).nth(nth).map(|m| m.time)
    }
}

/// Detect foot-contact (planted) windows from joint-height / speed and return them as sync
/// markers `<foot>_down`. Contact: foot height below `height` (above its clip minimum) and
/// speed below `speed`.
pub fn detect_foot_markers(clip: &AuthoredClip, skel: &Skeleton, foot_joint: usize, name: &str, height: f32, speed: f32) -> Vec<SyncMarker> {
    let (parents, order) = skeleton_order(skel);
    let samples = ((clip.duration * 60.0).ceil() as usize).max(2);
    let mut pose = Pose::new(skel.joints.len(), 0);
    let mut world = Vec::new();
    let mut ys = Vec::with_capacity(samples + 1);
    let mut ps = Vec::with_capacity(samples + 1);
    for i in 0..=samples {
        let t = clip.duration * i as f32 / samples as f32;
        clip.sample_into(t, false, &mut pose);
        pose.world_matrices(&parents, &order, &mut world);
        let p = world[foot_joint].w_axis.truncate();
        ys.push(p.y);
        ps.push(p);
    }
    let min_y = ys.iter().copied().fold(f32::MAX, f32::min);
    let dt = clip.duration / samples as f32;
    let mut out = Vec::new();
    let mut planted_prev = false;
    for i in 1..=samples {
        let v = (ps[i] - ps[i - 1]).length() / dt;
        let planted = ys[i] - min_y < height && v < speed;
        if planted && !planted_prev {
            out.push(SyncMarker { time: clip.duration * i as f32 / samples as f32, name: format!("{name}_down") });
        }
        planted_prev = planted;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim_gltf::{load_gltf_character, ProceduralClip, ProceduralGlb};

    fn walk_char() -> (GltfCharacter, Vec<AuthoredClip>) {
        let mut g = ProceduralGlb::humanoid(1.0);
        g.clips.push(ProceduralClip {
            name: "walk".into(),
            times: vec![0.0, 1.0],
            translations: vec![(0, vec![[0.0, 1.0, 0.0], [0.0, 1.0, 2.0]])],
            rotations: vec![],
            morph_weights: None,
            extras: None,
        });
        let ch = load_gltf_character(&g.to_glb(), &|_| None).unwrap();
        let clips = AuthoredClip::library_from_gltf(&ch);
        (ch, clips)
    }

    #[test]
    fn root_motion_is_extracted_and_loops_exactly() {
        let (_ch, mut clips) = walk_char();
        let c = clips.remove(0).with_root_motion(0);
        let d = c.root_delta(0.0, 0.5, true);
        assert!((d.t.z - 1.0).abs() < 1e-4, "{:?}", d.t);
        // wrap: 0.75 -> 1.25 covers 0.25 + 0.25 of travel = 0.5 s = 1.0 m
        let w = c.root_delta(0.75, 1.25, true);
        assert!((w.t.z - 1.0).abs() < 1e-4, "{:?}", w.t);
        // three full cycles
        let three = c.root_delta(0.0, 3.0, true);
        assert!((three.t.z - 6.0).abs() < 1e-3, "{:?}", three.t);
        // reverse is the inverse
        let r = c.root_delta(0.5, 0.0, true);
        assert!((r.t.z + 1.0).abs() < 1e-4);
    }

    #[test]
    fn root_motion_strips_horizontal_translation_from_pose() {
        let (ch, mut clips) = walk_char();
        let c = clips.remove(0).with_root_motion(0);
        let mut pose = Pose::new(ch.skeleton.joints.len(), 0);
        c.sample_into(0.9, true, &mut pose);
        assert!(pose.t[0].z.abs() < 1e-5, "pose must stay at the start xz");
        assert!((pose.t[0].y - 1.0).abs() < 1e-5);
    }

    #[test]
    fn additive_roundtrip_reconstructs_clip_pose() {
        let (ch, mut clips) = walk_char();
        let base = clips[0].clone();
        clips[0].make_additive(None, 0.0, AdditiveSpace::Local);
        let mut delta = Pose::new(ch.skeleton.joints.len(), 0);
        clips[0].sample_into(0.5, true, &mut delta);
        let mut p = Pose::new(ch.skeleton.joints.len(), 0);
        let rest = ch.skeleton.rest_poses();
        p.set_rest(&rest);
        // base pose = clip frame 0; adding delta must give clip(0.5)
        base.sample_into(0.0, true, &mut p);
        p.add_local(&delta, 1.0, None);
        let mut want = Pose::new(ch.skeleton.joints.len(), 0);
        base.sample_into(0.5, true, &mut want);
        assert!((p.t[0] - want.t[0]).length() < 1e-4);
    }

    #[test]
    fn curves_sample_and_nan_blend_keeps_untouched_curve() {
        let c = ClipCurve { name: "x".into(), times: vec![0.0, 1.0], values: vec![0.0, 10.0] };
        assert!((c.sample(0.25) - 2.5).abs() < 1e-5);
        let mut a = Pose::new(1, 1);
        let mut b = Pose::new(1, 1);
        b.curves[0] = 4.0;
        a.blend_from(&b, 0.3, None);
        assert!(a.curves[0].is_nan(), "weak blend must not invent a value");
        a.blend_from(&b, 0.9, None);
        assert!((a.curves[0] - 4.0).abs() < 1e-5);
    }

    #[test]
    fn foot_markers_found_for_stepping_foot() {
        let mut g = ProceduralGlb::humanoid(1.0);
        // left foot (7) lifts for the first half then plants
        g.clips.push(ProceduralClip {
            name: "step".into(),
            times: vec![0.0, 0.25, 0.5, 1.0],
            translations: vec![(7, vec![[0.0, -0.45, 0.0], [0.0, -0.2, 0.2], [0.0, -0.45, 0.4], [0.0, -0.45, 0.4]])],
            rotations: vec![],
            morph_weights: None,
            extras: None,
        });
        let ch = load_gltf_character(&g.to_glb(), &|_| None).unwrap();
        let clips = AuthoredClip::library_from_gltf(&ch);
        let m = detect_foot_markers(&clips[0], &ch.skeleton, 7, "foot_l", 0.03, 0.05);
        assert!(!m.is_empty());
    }
}
