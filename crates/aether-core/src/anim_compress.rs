//! Native animation compression (`anim.compression`).
//!
//! The codec follows the structure used by production animation compressors, implemented from
//! the published ideas only and with no external dependency:
//!
//! 1. the clip is resampled to a uniform frame rate;
//! 2. every joint component (translation, rotation, scale) becomes a *track* that is classified
//!    as `Default` (equals the rest pose, zero bytes), `Constant` (one value) or `Animated`;
//! 3. animated tracks are key-reduced (Douglas-Peucker on the decoder's own interpolation) and
//!    the surviving keys are quantised with a *variable* bit rate chosen per axis from the
//!    track's range and error budget; rotations drop `w` (smallest-three style, `w >= 0`);
//! 4. the error budget is expressed in metres at a per-joint "virtual vertex" shell so an error
//!    on a high joint counts for what it does to the bones below it, and the whole clip is
//!    verified against the source in world space; the budget is tightened until it holds.
//!
//! `CompressionReport` carries the measured ratio and the measured world-space error, so the
//! numbers are always real. The byte format is little-endian and versioned.

use crate::animation::{AnimChannel, AnimationClip, ChannelValues, Interpolation, JointPose, Skeleton};
use glam::{Quat, Vec3};

const MAGIC: &[u8; 4] = b"ACMP";
const VERSION: u8 = 1;

#[derive(Clone, Copy, Debug)]
pub struct CompressionSettings {
    /// Uniform resampling rate.
    pub fps: f32,
    /// World-space error bound (metres) at the joint shells; verified after compression.
    pub max_error_m: f32,
    /// Drop keys that the decoder's interpolation reproduces within the budget.
    pub key_reduction: bool,
}

impl Default for CompressionSettings {
    fn default() -> Self {
        Self { fps: 30.0, max_error_m: 0.001, key_reduction: true }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CompressionReport {
    pub raw_bytes: usize,
    pub compressed_bytes: usize,
    pub ratio: f32,
    /// Largest measured world-space distance (joint origins and shell vertices), metres.
    pub max_error_m: f32,
    pub mean_error_m: f32,
    pub samples: usize,
    pub kept_keys: usize,
    pub total_keys: usize,
    pub default_tracks: usize,
    pub constant_tracks: usize,
    pub animated_tracks: usize,
    /// Fraction of `max_error_m` the per-track budgets were finally given.
    pub budget_scale: f32,
}

#[derive(Clone, Debug, PartialEq)]
enum Track {
    Default,
    Constant([f32; 3]),
    Animated(AnimTrack),
}

/// Per-component compression input: values, axis tolerance, rest value, is-rotation.
type CompSpec = (Vec<[f32; 3]>, f32, [f32; 3], bool);

#[derive(Clone, Debug, PartialEq)]
struct AnimTrack {
    /// Ascending sample indices that carry a key; always contains `0` and `samples - 1`.
    kept: Vec<u32>,
    bits: [u8; 3],
    min: [f32; 3],
    extent: [f32; 3],
    /// Quantised values per kept key.
    q: Vec<[u16; 3]>,
}

impl AnimTrack {
    fn decode(&self, k: usize) -> [f32; 3] {
        let mut out = [0.0; 3];
        for (a, o) in out.iter_mut().enumerate() {
            *o = if self.bits[a] == 0 {
                self.min[a] + self.extent[a] * 0.5
            } else {
                let maxq = ((1u32 << self.bits[a]) - 1) as f32;
                self.min[a] + self.extent[a] * (self.q[k][a] as f32 / maxq)
            };
        }
        out
    }

    fn value_at(&self, f: f32) -> [f32; 3] {
        let last = *self.kept.last().unwrap() as f32;
        let f = f.clamp(0.0, last);
        let hi = self.kept.partition_point(|&k| (k as f32) <= f).min(self.kept.len() - 1);
        let lo = hi.saturating_sub(1);
        let (ka, kb) = (self.kept[lo] as f32, self.kept[hi] as f32);
        let a = self.decode(lo);
        if hi == lo || kb <= ka {
            return a;
        }
        let u = ((f - ka) / (kb - ka)).clamp(0.0, 1.0);
        let b = self.decode(hi);
        [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u, a[2] + (b[2] - a[2]) * u]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompressedClip {
    pub name: String,
    pub duration: f32,
    pub fps: f32,
    samples: u32,
    /// `joints * 3` tracks: translation, rotation, scale per joint.
    tracks: Vec<Track>,
}

#[inline]
fn quat_from_xyz(v: [f32; 3]) -> Quat {
    let w = (1.0 - v[0] * v[0] - v[1] * v[1] - v[2] * v[2]).max(0.0).sqrt();
    Quat::from_xyzw(v[0], v[1], v[2], w).normalize()
}

#[inline]
fn xyz_from_quat(q: Quat) -> [f32; 3] {
    let q = if q.w < 0.0 { -q } else { q }.normalize();
    [q.x, q.y, q.z]
}

fn shells(skel: &Skeleton) -> Vec<f32> {
    let rest = skel.rest_poses();
    let world = skel.compute_world_matrices(&rest);
    let pos: Vec<Vec3> = world.iter().map(|m| m.w_axis.truncate()).collect();
    let mut shell = vec![0.0f32; pos.len()];
    for j in 0..pos.len() {
        // every ancestor sees this joint inside its shell
        let mut p = skel.joints[j].parent;
        let mut hops = 0;
        while let Some(a) = p {
            shell[a] = shell[a].max(pos[a].distance(pos[j]));
            p = skel.joints[a].parent;
            hops += 1;
            if hops > pos.len() {
                break;
            }
        }
    }
    shell.iter().map(|s| s.max(0.1)).collect()
}

struct BitWriter {
    bytes: Vec<u8>,
    cur: u64,
    n: u32,
}
impl BitWriter {
    fn new() -> Self {
        Self { bytes: Vec::new(), cur: 0, n: 0 }
    }
    fn put(&mut self, v: u32, bits: u32) {
        if bits == 0 {
            return;
        }
        self.cur |= (v as u64 & ((1u64 << bits) - 1)) << self.n;
        self.n += bits;
        while self.n >= 8 {
            self.bytes.push((self.cur & 0xff) as u8);
            self.cur >>= 8;
            self.n -= 8;
        }
    }
    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.bytes.push((self.cur & 0xff) as u8);
        }
        self.bytes
    }
}
struct BitReader<'a> {
    bytes: &'a [u8],
    pos: usize,
    cur: u64,
    n: u32,
}
impl<'a> BitReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0, cur: 0, n: 0 }
    }
    fn get(&mut self, bits: u32) -> Result<u32, String> {
        if bits == 0 {
            return Ok(0);
        }
        while self.n < bits {
            let b = *self.bytes.get(self.pos).ok_or("compressed clip truncated")?;
            self.pos += 1;
            self.cur |= (b as u64) << self.n;
            self.n += 8;
        }
        let v = (self.cur & ((1u64 << bits) - 1)) as u32;
        self.cur >>= bits;
        self.n -= bits;
        Ok(v)
    }
}

/// Resample every joint of `clip` to `n` uniform samples (`[joint][sample]`).
fn resample(clip: &AnimationClip, skel: &Skeleton, fps: f32, n: usize) -> Vec<Vec<JointPose>> {
    let mut out = vec![Vec::with_capacity(n); skel.joints.len()];
    let end = (clip.duration - 1.0e-5).max(0.0);
    for i in 0..n {
        let t = (i as f32 / fps).min(end);
        for (j, p) in clip.sample(skel, t).into_iter().enumerate() {
            out[j].push(p);
        }
    }
    out
}

fn reduce_keys(vals: &[[f32; 3]], tol: f32, err: &dyn Fn(&[f32; 3], &[f32; 3]) -> f32) -> Vec<u32> {
    let n = vals.len();
    let mut kept = vec![0u32, (n - 1) as u32];
    let mut stack = vec![(0usize, n - 1)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let mut worst = (0usize, 0.0f32);
        for i in a + 1..b {
            let u = (i - a) as f32 / (b - a) as f32;
            let lerp = [0, 1, 2].map(|k| vals[a][k] + (vals[b][k] - vals[a][k]) * u);
            let e = err(&lerp, &vals[i]);
            if e > worst.1 {
                worst = (i, e);
            }
        }
        if worst.1 > tol {
            kept.push(worst.0 as u32);
            stack.push((a, worst.0));
            stack.push((worst.0, b));
        }
    }
    kept.sort_unstable();
    kept
}

fn bits_for(extent: f32, axis_tol: f32) -> u8 {
    if extent <= 2.0 * axis_tol {
        return 0;
    }
    for b in 1..=16u8 {
        let step = extent / ((1u32 << b) - 1) as f32;
        if step * 0.5 <= axis_tol {
            return b;
        }
    }
    16
}

fn encode_track(vals: &[[f32; 3]], tol: f32, axis_tol: f32, reduce: bool, err: &dyn Fn(&[f32; 3], &[f32; 3]) -> f32) -> Track {
    let n = vals.len();
    // constant when every sample sits within the budget of the midpoint of the range
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for v in vals {
        for a in 0..3 {
            lo[a] = lo[a].min(v[a]);
            hi[a] = hi[a].max(v[a]);
        }
    }
    if (0..3).all(|a| hi[a] - lo[a] <= 2.0 * axis_tol * 0.5) {
        return Track::Constant([0, 1, 2].map(|a| (lo[a] + hi[a]) * 0.5));
    }
    let kept = if reduce && n > 2 { reduce_keys(vals, tol, err) } else { (0..n as u32).collect() };
    let (mut klo, mut khi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for &k in &kept {
        for a in 0..3 {
            klo[a] = klo[a].min(vals[k as usize][a]);
            khi[a] = khi[a].max(vals[k as usize][a]);
        }
    }
    let extent = [0, 1, 2].map(|a| khi[a] - klo[a]);
    let bits = [0, 1, 2].map(|a| bits_for(extent[a], axis_tol));
    let q = kept
        .iter()
        .map(|&k| {
            [0, 1, 2].map(|a| {
                if bits[a] == 0 || extent[a] <= 0.0 {
                    0u16
                } else {
                    let maxq = ((1u32 << bits[a]) - 1) as f32;
                    (((vals[k as usize][a] - klo[a]) / extent[a]) * maxq).round().clamp(0.0, maxq) as u16
                }
            })
        })
        .collect();
    Track::Animated(AnimTrack { kept, bits, min: klo, extent, q })
}

fn raw_size(clip: &AnimationClip) -> usize {
    clip.channels
        .iter()
        .map(|c| {
            let comps = match &c.values {
                ChannelValues::Rotation(_) => 4,
                _ => 3,
            };
            c.times.len() * 4 + c.times.len() * comps * 4
        })
        .sum()
}

impl CompressedClip {
    /// Compress `clip`, verifying the world-space error against the source.
    pub fn compress(clip: &AnimationClip, skel: &Skeleton, settings: &CompressionSettings) -> (Self, CompressionReport) {
        // a coarse resampling rate can by itself exceed a tight bound, so raise it when needed
        let mut best: Option<(Self, CompressionReport)> = None;
        for mult in [1.0f32, 2.0, 4.0] {
            let fps = (settings.fps * mult).clamp(1.0, 240.0);
            let r = Self::compress_at(clip, skel, settings, fps);
            let ok = r.1.max_error_m <= settings.max_error_m;
            if best.as_ref().is_none_or(|b| r.1.max_error_m < b.1.max_error_m) {
                best = Some(r);
            }
            if ok {
                break;
            }
        }
        best.unwrap()
    }

    fn compress_at(clip: &AnimationClip, skel: &Skeleton, settings: &CompressionSettings, fps: f32) -> (Self, CompressionReport) {
        let n = ((clip.duration * fps).ceil() as usize + 1).max(2);
        let samples = resample(clip, skel, fps, n);
        let shell = shells(skel);
        let rest = skel.rest_poses();
        let mut best: Option<(Self, CompressionReport)> = None;
        let mut scale = 1.0f32;
        for _ in 0..8 {
            let budget = settings.max_error_m * scale;
            let mut tracks = Vec::with_capacity(skel.joints.len() * 3);
            let (mut nd, mut nc, mut na, mut kept_keys) = (0, 0, 0, 0);
            for (j, s) in samples.iter().enumerate() {
                let sh = shell[j];
                let axis_t = budget / 3.0f32.sqrt() * 0.5;
                let comps: [CompSpec; 3] = [
                    (s.iter().map(|p| p.translation.to_array()).collect(), axis_t, rest[j].translation.to_array(), false),
                    (s.iter().map(|p| xyz_from_quat(p.rotation)).collect(), axis_t / sh * 0.5, xyz_from_quat(rest[j].rotation), true),
                    (s.iter().map(|p| p.scale.to_array()).collect(), axis_t / sh, rest[j].scale.to_array(), false),
                ];
                for (vals, axis_tol, rest_v, _) in comps.iter() {
                    let default = vals.iter().all(|v| (0..3).all(|a| (v[a] - rest_v[a]).abs() <= axis_tol * 0.25));
                    if default {
                        tracks.push(Track::Default);
                        nd += 1;
                        continue;
                    }
                    let tol = axis_tol * 3.0f32.sqrt();
                    let err = |a: &[f32; 3], b: &[f32; 3]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
                    let t = encode_track(vals, tol, *axis_tol, settings.key_reduction, &err);
                    match &t {
                        Track::Constant(_) => nc += 1,
                        Track::Animated(a) => {
                            na += 1;
                            kept_keys += a.kept.len();
                        }
                        Track::Default => nd += 1,
                    }
                    tracks.push(t);
                }
            }
            let cc = Self { name: clip.name.clone(), duration: clip.duration, fps, samples: n as u32, tracks };
            let (max_e, mean_e) = cc.measure(clip, skel, &shell);
            let bytes = cc.to_bytes().len();
            let raw = raw_size(clip);
            let report = CompressionReport {
                raw_bytes: raw,
                compressed_bytes: bytes,
                ratio: raw as f32 / bytes.max(1) as f32,
                max_error_m: max_e,
                mean_error_m: mean_e,
                samples: n,
                kept_keys,
                total_keys: na * n,
                default_tracks: nd,
                constant_tracks: nc,
                animated_tracks: na,
                budget_scale: scale,
            };
            let ok = max_e <= settings.max_error_m;
            best = Some((cc, report));
            if ok {
                break;
            }
            scale *= 0.5;
        }
        best.unwrap()
    }

    /// Worst and mean world-space distance between source and compressed over joint origins and
    /// two shell vertices per joint, sampled at twice the codec rate.
    fn measure(&self, clip: &AnimationClip, skel: &Skeleton, shell: &[f32]) -> (f32, f32) {
        let steps = ((self.duration * self.fps).ceil() as usize * 2).max(2);
        let end = (self.duration - 1.0e-5).max(0.0);
        let (mut worst, mut sum, mut cnt) = (0.0f32, 0.0f64, 0usize);
        for i in 0..=steps {
            let t = (i as f32 / steps as f32 * self.duration).min(end);
            let a = skel.compute_world_matrices(&clip.sample(skel, t));
            let b = skel.compute_world_matrices(&self.sample(skel, t));
            for j in 0..a.len() {
                for v in [Vec3::ZERO, Vec3::X * shell[j], Vec3::Y * shell[j]] {
                    let e = a[j].transform_point3(v).distance(b[j].transform_point3(v));
                    worst = worst.max(e);
                    sum += e as f64;
                    cnt += 1;
                }
            }
        }
        (worst, (sum / cnt.max(1) as f64) as f32)
    }

    pub fn sample_count(&self) -> usize {
        self.samples as usize
    }

    /// Decode the pose at `time` (seconds, wrapped to the clip length).
    pub fn sample(&self, skel: &Skeleton, time: f32) -> Vec<JointPose> {
        let mut poses = skel.rest_poses();
        let t = if self.duration > 1.0e-5 { time.rem_euclid(self.duration) } else { 0.0 };
        let f = (t * self.fps).min((self.samples - 1) as f32);
        for (j, p) in poses.iter_mut().enumerate() {
            let get = |c: usize| -> Option<[f32; 3]> {
                match self.tracks.get(j * 3 + c)? {
                    Track::Default => None,
                    Track::Constant(v) => Some(*v),
                    Track::Animated(a) => Some(a.value_at(f)),
                }
            };
            if let Some(v) = get(0) {
                p.translation = Vec3::from_array(v);
            }
            if let Some(v) = get(1) {
                p.rotation = quat_from_xyz(v);
            }
            if let Some(v) = get(2) {
                p.scale = Vec3::from_array(v);
            }
        }
        poses
    }

    /// Expand to a plain linear clip at the codec's frame rate.
    pub fn to_animation_clip(&self, skel: &Skeleton) -> AnimationClip {
        let n = self.samples as usize;
        let times: Vec<f32> = (0..n).map(|i| (i as f32 / self.fps).min(self.duration)).collect();
        let mut channels = Vec::new();
        for j in 0..skel.joints.len() {
            let mut tv = Vec::with_capacity(n);
            let mut rv = Vec::with_capacity(n);
            let mut sv = Vec::with_capacity(n);
            for i in 0..n {
                let p = &self.sample_joint(skel, j, i as f32);
                tv.push(p.translation);
                rv.push(p.rotation);
                sv.push(p.scale);
            }
            for (c, values) in [(0, ChannelValues::Translation(tv)), (1, ChannelValues::Rotation(rv)), (2, ChannelValues::Scale(sv))] {
                if !matches!(self.tracks[j * 3 + c], Track::Default) {
                    channels.push(AnimChannel { joint_index: j, interpolation: Interpolation::Linear, times: times.clone(), values });
                }
            }
        }
        AnimationClip { name: self.name.clone(), duration: self.duration, channels }
    }

    fn sample_joint(&self, skel: &Skeleton, j: usize, f: f32) -> JointPose {
        let mut p = JointPose { translation: skel.joints[j].rest_translation, rotation: skel.joints[j].rest_rotation, scale: skel.joints[j].rest_scale };
        for c in 0..3 {
            let v = match &self.tracks[j * 3 + c] {
                Track::Default => continue,
                Track::Constant(v) => *v,
                Track::Animated(a) => a.value_at(f),
            };
            match c {
                0 => p.translation = Vec3::from_array(v),
                1 => p.rotation = quat_from_xyz(v),
                _ => p.scale = Vec3::from_array(v),
            }
        }
        p
    }

    // ---- byte format ------------------------------------------------------------------------

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut o = Vec::new();
        o.extend_from_slice(MAGIC);
        o.push(VERSION);
        let name = self.name.as_bytes();
        o.extend_from_slice(&(name.len() as u16).to_le_bytes());
        o.extend_from_slice(name);
        o.extend_from_slice(&self.duration.to_le_bytes());
        o.extend_from_slice(&self.fps.to_le_bytes());
        o.extend_from_slice(&self.samples.to_le_bytes());
        o.extend_from_slice(&(self.tracks.len() as u32).to_le_bytes());
        for t in &self.tracks {
            match t {
                Track::Default => o.push(0),
                Track::Constant(v) => {
                    o.push(1);
                    for x in v {
                        o.extend_from_slice(&x.to_le_bytes());
                    }
                }
                Track::Animated(a) => {
                    o.push(2);
                    o.extend_from_slice(&(a.kept.len() as u32).to_le_bytes());
                    o.extend_from_slice(&a.bits);
                    for x in a.min.iter().chain(&a.extent) {
                        o.extend_from_slice(&x.to_le_bytes());
                    }
                    // key bitmap (only when keys were dropped)
                    let all = a.kept.len() == self.samples as usize;
                    o.push(all as u8);
                    if !all {
                        let mut bm = vec![0u8; (self.samples as usize).div_ceil(8)];
                        for &k in &a.kept {
                            bm[k as usize / 8] |= 1 << (k % 8);
                        }
                        o.extend_from_slice(&bm);
                    }
                    let mut w = BitWriter::new();
                    for q in &a.q {
                        for (qv, bits) in q.iter().zip(a.bits.iter()) {
                            w.put(*qv as u32, *bits as u32);
                        }
                    }
                    let packed = w.finish();
                    o.extend_from_slice(&packed);
                }
            }
        }
        o
    }

    pub fn from_bytes(b: &[u8]) -> Result<Self, String> {
        let mut p = 0usize;
        let take = |p: &mut usize, n: usize| -> Result<&[u8], String> {
            let s = b.get(*p..*p + n).ok_or("compressed clip truncated")?;
            *p += n;
            Ok(s)
        };
        if take(&mut p, 4)? != MAGIC {
            return Err("not a compressed animation clip".into());
        }
        if take(&mut p, 1)?[0] != VERSION {
            return Err("unsupported compressed clip version".into());
        }
        let nl = u16::from_le_bytes(take(&mut p, 2)?.try_into().unwrap()) as usize;
        let name = String::from_utf8(take(&mut p, nl)?.to_vec()).map_err(|e| e.to_string())?;
        let f32_ = |s: &[u8]| f32::from_le_bytes(s.try_into().unwrap());
        let duration = f32_(take(&mut p, 4)?);
        let fps = f32_(take(&mut p, 4)?);
        let samples = u32::from_le_bytes(take(&mut p, 4)?.try_into().unwrap());
        let ntracks = u32::from_le_bytes(take(&mut p, 4)?.try_into().unwrap()) as usize;
        if samples < 2 || ntracks > 1 << 20 {
            return Err("corrupt compressed clip header".into());
        }
        let mut tracks = Vec::with_capacity(ntracks);
        for _ in 0..ntracks {
            match take(&mut p, 1)?[0] {
                0 => tracks.push(Track::Default),
                1 => {
                    let mut v = [0.0; 3];
                    for x in &mut v {
                        *x = f32_(take(&mut p, 4)?);
                    }
                    tracks.push(Track::Constant(v));
                }
                2 => {
                    let nk = u32::from_le_bytes(take(&mut p, 4)?.try_into().unwrap()) as usize;
                    if nk < 2 || nk > samples as usize {
                        return Err("corrupt key count".into());
                    }
                    let bits: [u8; 3] = take(&mut p, 3)?.try_into().unwrap();
                    if bits.iter().any(|&b| b > 16) {
                        return Err("corrupt bit width".into());
                    }
                    let mut min = [0.0; 3];
                    let mut extent = [0.0; 3];
                    for x in min.iter_mut().chain(extent.iter_mut()) {
                        *x = f32_(take(&mut p, 4)?);
                    }
                    let all = take(&mut p, 1)?[0] != 0;
                    let kept: Vec<u32> = if all {
                        (0..samples).collect()
                    } else {
                        let bm = take(&mut p, (samples as usize).div_ceil(8))?;
                        (0..samples).filter(|&k| bm[k as usize / 8] & (1 << (k % 8)) != 0).collect()
                    };
                    if kept.len() != nk {
                        return Err("key bitmap disagrees with key count".into());
                    }
                    let total_bits: usize = nk * bits.iter().map(|&b| b as usize).sum::<usize>();
                    let packed = take(&mut p, total_bits.div_ceil(8))?;
                    let mut r = BitReader::new(packed);
                    let mut q = Vec::with_capacity(nk);
                    for _ in 0..nk {
                        let mut v = [0u16; 3];
                        for ax in 0..3 {
                            v[ax] = r.get(bits[ax] as u32)? as u16;
                        }
                        q.push(v);
                    }
                    tracks.push(Track::Animated(AnimTrack { kept, bits, min, extent, q }));
                }
                _ => return Err("unknown track kind".into()),
            }
        }
        Ok(Self { name, duration, fps, samples, tracks })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim_gltf::{load_gltf_character, ProceduralGlb};

    fn walk_clip(skel: &Skeleton, seconds: f32, key_hz: f32) -> AnimationClip {
        let n = (seconds * key_hz) as usize + 1;
        let times: Vec<f32> = (0..n).map(|i| i as f32 / key_hz).collect();
        let tau = std::f32::consts::TAU;
        let mut channels = Vec::new();
        let rot = |joint: usize, axis: Vec3, amp: f32, phase: f32| AnimChannel {
            joint_index: joint,
            interpolation: Interpolation::Linear,
            times: times.clone(),
            values: ChannelValues::Rotation(times.iter().map(|t| Quat::from_axis_angle(axis, amp * (tau * t / seconds + phase).sin())).collect()),
        };
        // hips bob, thighs/knees swing, spine twist and arm swing; everything else stays on rest
        channels.push(AnimChannel {
            joint_index: 0,
            interpolation: Interpolation::Linear,
            times: times.clone(),
            values: ChannelValues::Translation(times.iter().map(|t| Vec3::new(0.0, 1.0 + 0.03 * (2.0 * tau * t / seconds).sin(), 0.0)).collect()),
        });
        channels.push(rot(5, Vec3::X, 0.6, 0.0));
        channels.push(rot(8, Vec3::X, 0.6, std::f32::consts::PI));
        channels.push(rot(6, Vec3::X, 0.4, 0.5));
        channels.push(rot(9, Vec3::X, 0.4, 0.5 + std::f32::consts::PI));
        channels.push(rot(1, Vec3::Y, 0.15, 0.0));
        channels.push(rot(11, Vec3::X, 0.5, std::f32::consts::PI));
        channels.push(rot(14, Vec3::X, 0.5, 0.0));
        let _ = skel;
        AnimationClip { name: "walk".into(), duration: seconds, channels }
    }

    fn setup() -> (Skeleton, AnimationClip) {
        let ch = load_gltf_character(&ProceduralGlb::humanoid(1.0).to_glb(), &|_| None).unwrap();
        let clip = walk_clip(&ch.skeleton, 2.0, 60.0);
        (ch.skeleton, clip)
    }

    #[test]
    fn error_is_bounded_and_ratio_is_real() {
        let (skel, clip) = setup();
        for tol in [0.002f32, 0.0005] {
            let (c, rep) = CompressedClip::compress(&clip, &skel, &CompressionSettings { max_error_m: tol, ..Default::default() });
            assert!(rep.max_error_m <= tol, "measured {} > bound {tol}", rep.max_error_m);
            assert!(rep.ratio > 4.0, "ratio {}", rep.ratio);
            assert_eq!(rep.compressed_bytes, c.to_bytes().len());
            assert!(rep.default_tracks > 20, "untouched tracks cost nothing");
        }
    }

    #[test]
    fn tighter_budget_costs_more_bytes_and_less_error() {
        let (skel, clip) = setup();
        let (_, loose) = CompressedClip::compress(&clip, &skel, &CompressionSettings { max_error_m: 0.01, ..Default::default() });
        let (_, tight) = CompressedClip::compress(&clip, &skel, &CompressionSettings { max_error_m: 0.0002, ..Default::default() });
        assert!(tight.compressed_bytes > loose.compressed_bytes);
        assert!(tight.max_error_m < loose.max_error_m);
    }

    #[test]
    fn bytes_roundtrip_exactly_and_reject_corruption() {
        let (skel, clip) = setup();
        let (c, _) = CompressedClip::compress(&clip, &skel, &CompressionSettings::default());
        let bytes = c.to_bytes();
        let d = CompressedClip::from_bytes(&bytes).unwrap();
        assert_eq!(c, d);
        for t in [0.0, 0.37, 1.0, 1.99] {
            let key = |v: Vec<JointPose>| v.iter().map(|p| (p.translation, p.rotation, p.scale)).collect::<Vec<_>>();
            assert_eq!(key(c.sample(&skel, t)), key(d.sample(&skel, t)));
        }
        assert!(CompressedClip::from_bytes(&bytes[..bytes.len() / 2]).is_err());
        assert!(CompressedClip::from_bytes(b"nope").is_err());
    }

    #[test]
    fn key_reduction_drops_keys_on_smooth_motion_without_breaking_the_bound() {
        let (skel, clip) = setup();
        let (_, with) = CompressedClip::compress(&clip, &skel, &CompressionSettings { key_reduction: true, ..Default::default() });
        let (_, without) = CompressedClip::compress(&clip, &skel, &CompressionSettings { key_reduction: false, ..Default::default() });
        assert!(with.kept_keys < without.kept_keys);
        assert!(with.max_error_m <= 0.001 && without.max_error_m <= 0.001);
    }

    #[test]
    fn expanded_clip_matches_decoder() {
        let (skel, clip) = setup();
        let (c, _) = CompressedClip::compress(&clip, &skel, &CompressionSettings::default());
        let plain = c.to_animation_clip(&skel);
        for t in [0.1f32, 0.9, 1.5] {
            let a = skel.compute_world_matrices(&plain.sample(&skel, t));
            let b = skel.compute_world_matrices(&c.sample(&skel, t));
            for j in 0..a.len() {
                assert!(a[j].w_axis.truncate().distance(b[j].w_axis.truncate()) < 2.0e-3);
            }
        }
    }

    /// `cargo test --release -p aether-core --lib compression_report -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn compression_report() {
        let (skel, clip) = setup();
        for tol in [0.01f32, 0.002, 0.001, 0.0005] {
            let (_, r) = CompressedClip::compress(&clip, &skel, &CompressionSettings { max_error_m: tol, ..Default::default() });
            println!(
                "bound {:.4} m: raw {} B -> {} B, ratio {:.1}x, measured max {:.5} m mean {:.6} m, keys {}/{}",
                tol, r.raw_bytes, r.compressed_bytes, r.ratio, r.max_error_m, r.mean_error_m, r.kept_keys, r.total_keys
            );
        }
    }
}
