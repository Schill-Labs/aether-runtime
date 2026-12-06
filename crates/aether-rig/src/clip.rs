//! Engine-agnostic animation clip adapter traits ([`ClipSource`], [`ClipSink`]) and built-in
//! serializable clip/curve types ([`RigClip`], [`JointTrack`], [`ScalarCurve`]).
//!
//! Implementing [`ClipSource`] and [`ClipSink`] lets `aether-rig` retarget directly from/to:
//! - `aether_core::animation::AnimationClip` (sparse channels)
//! - `wp/anim` `AuthoredClip` (dense SoA tracks + named `ClipCurve`s)
//! - `aether_fbx::FbxClip`
//! - `RigClip` (built-in JSON-serializable interchange clip)

use crate::math::{sanitize_f32, sanitize_quat, sanitize_vec3, slerp_shortest, Transform};
use crate::skeleton::{RigPose, RigSkeleton};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Keyframe interpolation mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveInterpolation {
    Step,
    #[default]
    Linear,
}

/// Named scalar animation curve (morph weights, foot-lock plant curves, gameplay parameters).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScalarCurve {
    pub name: String,
    pub interpolation: CurveInterpolation,
    pub times: Vec<f32>,
    pub values: Vec<f32>,
}

impl ScalarCurve {
    pub fn new(name: impl Into<String>, times: Vec<f32>, values: Vec<f32>) -> Self {
        Self {
            name: name.into(),
            interpolation: CurveInterpolation::Linear,
            times,
            values,
        }
    }

    /// Sample curve at `time` (clamped to keyframe time bounds).
    pub fn sample(&self, time: f32) -> f32 {
        let n = self.times.len().min(self.values.len());
        if n == 0 {
            return 0.0;
        }
        let (i0, i1, alpha) = find_bracket(&self.times[..n], time, self.interpolation);
        let a = sanitize_f32(self.values[i0], 0.0);
        let b = sanitize_f32(self.values[i1], a);
        a + (b - a) * alpha
    }
}

/// Typed keyframe track for a single joint's TRS channels.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct JointTrack {
    pub joint_index: usize,
    pub interpolation: CurveInterpolation,
    pub translation_times: Vec<f32>,
    pub translations: Vec<Vec3>,
    pub rotation_times: Vec<f32>,
    pub rotations: Vec<Quat>,
    pub scale_times: Vec<f32>,
    pub scales: Vec<Vec3>,
}

impl JointTrack {
    pub fn new(joint_index: usize) -> Self {
        Self {
            joint_index,
            ..Default::default()
        }
    }

    pub fn sample_translation(&self, time: f32) -> Option<Vec3> {
        let n = self.translation_times.len().min(self.translations.len());
        if n == 0 {
            return None;
        }
        let (i0, i1, alpha) = find_bracket(&self.translation_times[..n], time, self.interpolation);
        Some(self.translations[i0].lerp(self.translations[i1], alpha))
    }

    pub fn sample_rotation(&self, time: f32) -> Option<Quat> {
        let n = self.rotation_times.len().min(self.rotations.len());
        if n == 0 {
            return None;
        }
        let (i0, i1, alpha) = find_bracket(&self.rotation_times[..n], time, self.interpolation);
        Some(slerp_shortest(
            self.rotations[i0],
            self.rotations[i1],
            alpha,
        ))
    }

    pub fn sample_scale(&self, time: f32) -> Option<Vec3> {
        let n = self.scale_times.len().min(self.scales.len());
        if n == 0 {
            return None;
        }
        let (i0, i1, alpha) = find_bracket(&self.scale_times[..n], time, self.interpolation);
        Some(self.scales[i0].lerp(self.scales[i1], alpha))
    }
}

/// Self-contained, serializable animation clip with per-joint TRS tracks and named scalar curves.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RigClip {
    pub name: String,
    pub duration: f32,
    pub tracks: Vec<JointTrack>,
    pub curves: Vec<ScalarCurve>,
}

impl RigClip {
    pub fn new(name: impl Into<String>, duration: f32) -> Self {
        Self {
            name: name.into(),
            duration: sanitize_f32(duration, 0.0).max(0.0),
            tracks: Vec::new(),
            curves: Vec::new(),
        }
    }

    /// Find an existing track for `joint_index` or insert a new empty track.
    pub fn track_mut(&mut self, joint_index: usize) -> &mut JointTrack {
        if let Some(pos) = self
            .tracks
            .iter()
            .position(|t| t.joint_index == joint_index)
        {
            return &mut self.tracks[pos];
        }
        self.tracks.push(JointTrack::new(joint_index));
        self.tracks.last_mut().unwrap()
    }

    /// Find a scalar curve by exact name.
    pub fn curve(&self, name: &str) -> Option<&ScalarCurve> {
        self.curves.iter().find(|c| c.name == name)
    }

    /// Sample pose clamped to `[0, duration]`.
    pub fn sample_clamped(&self, skeleton: &RigSkeleton, time: f32) -> RigPose {
        let mut out = skeleton.rest_pose();
        self.sample_pose(skeleton, time, &mut out);
        out
    }

    /// Sample pose wrapping modulo `duration` for looping playback.
    pub fn sample_looping(&self, skeleton: &RigSkeleton, time: f32) -> RigPose {
        let t = if self.duration > 1.0e-5 {
            time.rem_euclid(self.duration)
        } else {
            0.0
        };
        self.sample_clamped(skeleton, t)
    }
}

/// Read-only clip adapter trait allowing `aether-rig` to sample any engine animation clip type.
pub trait ClipSource {
    fn clip_name(&self) -> &str;
    fn duration(&self) -> f32;

    /// Sample local joint transforms at `time` (clamped to `[0, duration]`) into `out`.
    /// Implementations should initialize `out` from `skeleton.rest_pose()` for unkeyed joints.
    fn sample_pose(&self, skeleton: &RigSkeleton, time: f32, out: &mut RigPose);

    /// Optional explicit keyframe timestamps (sorted, ascending) to use instead of uniform resampling.
    fn keyframe_times(&self) -> Option<Vec<f32>> {
        None
    }

    /// Optional named scalar curves carried by the source clip (morph weights, gameplay curves, etc.).
    fn scalar_curves(&self) -> Vec<ScalarCurve> {
        Vec::new()
    }
}

/// Output builder trait allowing `aether-rig` to emit retargeted clips directly into any engine format.
pub trait ClipSink {
    type Output;

    fn begin_clip(&mut self, name: &str, duration: f32, target_skeleton: &RigSkeleton);
    fn push_translation_track(&mut self, joint_index: usize, times: Vec<f32>, values: Vec<Vec3>);
    fn push_rotation_track(&mut self, joint_index: usize, times: Vec<f32>, values: Vec<Quat>);
    fn push_scale_track(&mut self, joint_index: usize, times: Vec<f32>, values: Vec<Vec3>);
    fn push_scalar_curve(&mut self, curve: ScalarCurve);
    fn finish(self) -> Self::Output;
}

impl ClipSource for RigClip {
    fn clip_name(&self) -> &str {
        &self.name
    }

    fn duration(&self) -> f32 {
        self.duration
    }

    fn sample_pose(&self, skeleton: &RigSkeleton, time: f32, out: &mut RigPose) {
        let n = skeleton.len();
        if out.locals.len() != n {
            out.locals.resize(n, Transform::IDENTITY);
        }
        for (i, j) in skeleton.joints.iter().enumerate() {
            out.locals[i] = j.rest;
        }
        let t = if self.duration > 1.0e-5 {
            sanitize_f32(time, 0.0).clamp(0.0, self.duration)
        } else {
            0.0
        };
        for track in &self.tracks {
            if track.joint_index >= n {
                continue;
            }
            let slot = &mut out.locals[track.joint_index];
            if let Some(tr) = track.sample_translation(t) {
                slot.translation = sanitize_vec3(tr, slot.translation);
            }
            if let Some(rot) = track.sample_rotation(t) {
                slot.rotation = sanitize_quat(rot);
            }
            if let Some(sc) = track.sample_scale(t) {
                slot.scale = sanitize_vec3(sc, slot.scale);
            }
        }
    }

    fn keyframe_times(&self) -> Option<Vec<f32>> {
        let mut times: Vec<f32> = Vec::new();
        for track in &self.tracks {
            times.extend_from_slice(&track.translation_times);
            times.extend_from_slice(&track.rotation_times);
            times.extend_from_slice(&track.scale_times);
        }
        if times.is_empty() {
            return None;
        }
        times.sort_by(|a, b| a.total_cmp(b));
        times.dedup_by(|a, b| (*a - *b).abs() <= 1.0e-5);
        Some(times)
    }

    fn scalar_curves(&self) -> Vec<ScalarCurve> {
        self.curves.clone()
    }
}

/// Default [`ClipSink`] building a [`RigClip`].
#[derive(Clone, Debug, Default)]
pub struct RigClipBuilder {
    clip: RigClip,
}

impl RigClipBuilder {
    pub fn new() -> Self {
        Self::default()
    }
}

impl ClipSink for RigClipBuilder {
    type Output = RigClip;

    fn begin_clip(&mut self, name: &str, duration: f32, _target_skeleton: &RigSkeleton) {
        self.clip = RigClip::new(name, duration);
    }

    fn push_translation_track(&mut self, joint_index: usize, times: Vec<f32>, values: Vec<Vec3>) {
        let track = self.clip.track_mut(joint_index);
        track.translation_times = times;
        track.translations = values;
    }

    fn push_rotation_track(&mut self, joint_index: usize, times: Vec<f32>, values: Vec<Quat>) {
        let track = self.clip.track_mut(joint_index);
        track.rotation_times = times;
        track.rotations = values;
    }

    fn push_scale_track(&mut self, joint_index: usize, times: Vec<f32>, values: Vec<Vec3>) {
        let track = self.clip.track_mut(joint_index);
        track.scale_times = times;
        track.scales = values;
    }

    fn push_scalar_curve(&mut self, curve: ScalarCurve) {
        self.clip.curves.push(curve);
    }

    fn finish(self) -> Self::Output {
        self.clip
    }
}

/// Binary-search keyframe bracket `(lo, hi, alpha)` for `time` in ascending `times`.
#[inline]
pub fn find_bracket(times: &[f32], time: f32, interp: CurveInterpolation) -> (usize, usize, f32) {
    let n = times.len();
    if n <= 1 || time <= times[0] {
        return (0, 0, 0.0);
    }
    if time >= times[n - 1] {
        return (n - 1, n - 1, 0.0);
    }
    let hi = times.partition_point(|&x| x < time).clamp(1, n - 1);
    let lo = hi - 1;
    if interp == CurveInterpolation::Step {
        return (lo, lo, 0.0);
    }
    let span = (times[hi] - times[lo]).max(1.0e-6);
    let alpha = ((time - times[lo]) / span).clamp(0.0, 1.0);
    (lo, hi, alpha)
}
