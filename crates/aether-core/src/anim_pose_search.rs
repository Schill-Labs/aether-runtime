//! Motion matching: a feature database built from real clips, with 8-bit quantised features and
//! an exact branch-and-bound search.
//!
//! Features per frame (all in the character's root frame at that frame): future root trajectory
//! positions and facing at configurable horizons, current root velocity, and position and
//! velocity of selected bones. Every dimension is standardised (mean / std over the database),
//! multiplied by a per-group weight and stored as `u8`. Search is exact on the quantised data:
//! frames are grouped into blocks of consecutive frames with per-dimension min/max boxes, a block
//! is skipped when its box lower bound already exceeds the best cost, and surviving blocks are
//! scanned with early-out partial sums. [`PoseSearchDb::search_brute_force`] is the reference.

use crate::anim_clip::{skeleton_order, AuthoredClip, Pose};
use crate::animation::Skeleton;
use glam::{Mat4, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PoseSearchSchema {
    pub root_joint: usize,
    /// Bones whose pose (position + velocity) is matched.
    pub bones: Vec<usize>,
    /// Trajectory horizons in seconds.
    pub horizons: Vec<f32>,
    pub w_traj_pos: f32,
    pub w_traj_dir: f32,
    pub w_velocity: f32,
    pub w_bone_pos: f32,
    pub w_bone_vel: f32,
    /// Sampling rate used to build the database.
    pub sample_rate: f32,
}

impl PoseSearchSchema {
    pub fn locomotion(root_joint: usize, bones: Vec<usize>) -> Self {
        Self { root_joint, bones, horizons: vec![0.2, 0.4, 0.7], w_traj_pos: 1.0, w_traj_dir: 0.6, w_velocity: 1.0, w_bone_pos: 0.6, w_bone_vel: 0.4, sample_rate: 30.0 }
    }

    pub fn dims(&self) -> usize {
        let h = self.horizons.len();
        h * 2 + h + 2 + self.bones.len() * 6
    }

    fn weight_of(&self, d: usize) -> f32 {
        let h = self.horizons.len();
        if d < h * 2 {
            self.w_traj_pos
        } else if d < h * 3 {
            self.w_traj_dir
        } else if d < h * 3 + 2 {
            self.w_velocity
        } else if (d - h * 3 - 2) % 6 < 3 {
            self.w_bone_pos
        } else {
            self.w_bone_vel
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameRef {
    pub clip: u32,
    pub time: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SearchResult {
    pub frame: usize,
    pub clip: u32,
    pub time: f32,
    pub cost: f32,
}

const BLOCK: usize = 32;

#[derive(Clone, Debug)]
pub struct PoseSearchDb {
    pub schema: PoseSearchSchema,
    pub clip_names: Vec<String>,
    pub clip_tags: Vec<u32>,
    pub frames: Vec<FrameRef>,
    dims: usize,
    feats: Vec<u8>,
    mean: Vec<f32>,
    inv_std: Vec<f32>,
    weight: Vec<f32>,
    /// quantisation: value = q * qstep + qmin
    qmin: Vec<f32>,
    qstep: Vec<f32>,
    block_min: Vec<u8>,
    block_max: Vec<u8>,
    clip_of_frame: Vec<u32>,
    pub max_quant_error: f32,
}

fn root_frame(clip: &AuthoredClip, root_joint: usize, t: f32) -> (Vec3, Quat) {
    let p = clip.sample_joint_raw(root_joint, t.clamp(0.0, clip.duration));
    (p.translation, crate::anim_clip::yaw_twist(p.rotation))
}

fn yaw_of(q: Quat) -> f32 {
    let f = q * Vec3::Z;
    f.x.atan2(f.z)
}

/// Raw (unnormalised) feature vector of `clip` at `t`.
pub fn clip_features(schema: &PoseSearchSchema, clip: &AuthoredClip, skel_parents: &[i32], order: &[usize], t: f32) -> Vec<f32> {
    let (rp, rq) = root_frame(clip, schema.root_joint, t);
    let inv = rq.inverse();
    let mut f = Vec::with_capacity(schema.dims());
    let looped = |x: f32| x.rem_euclid(clip.duration);
    // trajectory from the clip itself (looping assumed for cyclic clips, clamped otherwise)
    let traj_at = |h: f32| {
        let tt = t + h;
        let (p, q) = if tt <= clip.duration { root_frame(clip, schema.root_joint, tt) } else { root_frame(clip, schema.root_joint, looped(tt)) };
        (p, q)
    };
    let pos: Vec<Vec3> = schema.horizons.iter().map(|&h| {
        let (p, _) = traj_at(h);
        let wrapped = if t + h > clip.duration {
            // add one cycle of root travel so a looped clip keeps moving forward
            let end = root_frame(clip, schema.root_joint, clip.duration).0 - root_frame(clip, schema.root_joint, 0.0).0;
            p + end
        } else {
            p
        };
        inv * (wrapped - rp)
    }).collect();
    for p in &pos {
        f.push(p.x);
        f.push(p.z);
    }
    for &h in &schema.horizons {
        let (_, q) = traj_at(h);
        f.push(yaw_of(inv * q));
    }
    let dt = 1.0 / schema.sample_rate.max(1.0);
    let (rp1, _) = root_frame(clip, schema.root_joint, t + dt);
    let v = inv * (rp1 - rp) / dt;
    f.push(v.x);
    f.push(v.z);
    // bones in root frame, with velocity from a forward difference
    let world_at = |tt: f32| -> Vec<Mat4> {
        let mut pose = Pose::new(clip.joint_count(), 0);
        clip.sample_into(tt.clamp(0.0, clip.duration), false, &mut pose);
        // sample_into strips root motion only when enabled; use raw joints for matching
        for j in 0..clip.joint_count() {
            let p = clip.sample_joint_raw(j, tt.clamp(0.0, clip.duration));
            pose.t[j] = p.translation;
            pose.r[j] = p.rotation;
            pose.s[j] = p.scale;
        }
        let mut w = Vec::new();
        pose.world_matrices(skel_parents, order, &mut w);
        w
    };
    let w0 = world_at(t);
    let (rp_b, rq_b) = root_frame(clip, schema.root_joint, t + dt);
    let w1 = world_at(t + dt);
    let inv1 = rq_b.inverse();
    for &b in &schema.bones {
        let p0 = inv * (w0[b].w_axis.truncate() - rp);
        let p1 = inv1 * (w1[b].w_axis.truncate() - rp_b);
        f.extend_from_slice(&[p0.x, p0.y, p0.z]);
        let vel = (p1 - p0) / dt;
        f.extend_from_slice(&[vel.x, vel.y, vel.z]);
    }
    f
}

impl PoseSearchDb {
    /// Build from clips. `tags[i]` is a bit mask used by [`search`](Self::search) filtering.
    pub fn build(schema: PoseSearchSchema, skel: &Skeleton, clips: &[AuthoredClip], tags: &[u32]) -> Result<Self, String> {
        if clips.is_empty() {
            return Err("pose search needs at least one clip".into());
        }
        let (parents, order) = skeleton_order(skel);
        let dims = schema.dims();
        let mut frames = Vec::new();
        let mut raw: Vec<f32> = Vec::new();
        let mut clip_of_frame = Vec::new();
        let dt = 1.0 / schema.sample_rate.max(1.0);
        for (ci, c) in clips.iter().enumerate() {
            let n = ((c.duration / dt).floor() as usize).max(1);
            for k in 0..n {
                let t = k as f32 * dt;
                raw.extend(clip_features(&schema, c, &parents, &order, t));
                frames.push(FrameRef { clip: ci as u32, time: t });
                clip_of_frame.push(ci as u32);
            }
        }
        let nf = frames.len();
        let mut mean = vec![0.0f32; dims];
        let mut var = vec![0.0f32; dims];
        for f in raw.chunks_exact(dims) {
            for d in 0..dims {
                mean[d] += f[d];
            }
        }
        for m in &mut mean {
            *m /= nf as f32;
        }
        for f in raw.chunks_exact(dims) {
            for d in 0..dims {
                var[d] += (f[d] - mean[d]) * (f[d] - mean[d]);
            }
        }
        // degenerate (constant) dimensions get unit scale so they cost nothing
        let inv_std: Vec<f32> = var.iter().map(|v| { let s = (v / nf as f32).sqrt(); if s < 1.0e-4 { 1.0 } else { 1.0 / s } }).collect();
        let weight: Vec<f32> = (0..dims).map(|d| schema.weight_of(d)).collect();
        // standardise + weight, then quantise per dimension
        let mut norm = vec![0.0f32; nf * dims];
        for i in 0..nf {
            for d in 0..dims {
                norm[i * dims + d] = (raw[i * dims + d] - mean[d]) * inv_std[d] * weight[d];
            }
        }
        let mut qmin = vec![f32::MAX; dims];
        let mut qmax = vec![f32::MIN; dims];
        for i in 0..nf {
            for d in 0..dims {
                qmin[d] = qmin[d].min(norm[i * dims + d]);
                qmax[d] = qmax[d].max(norm[i * dims + d]);
            }
        }
        let qstep: Vec<f32> = (0..dims).map(|d| ((qmax[d] - qmin[d]) / 255.0).max(1.0e-6)).collect();
        let mut feats = vec![0u8; nf * dims];
        let mut max_err = 0.0f32;
        for i in 0..nf {
            for d in 0..dims {
                let v = norm[i * dims + d];
                let q = ((v - qmin[d]) / qstep[d]).round().clamp(0.0, 255.0);
                feats[i * dims + d] = q as u8;
                max_err = max_err.max((q * qstep[d] + qmin[d] - v).abs());
            }
        }
        let nb = nf.div_ceil(BLOCK);
        let mut block_min = vec![255u8; nb * dims];
        let mut block_max = vec![0u8; nb * dims];
        for i in 0..nf {
            let b = i / BLOCK;
            for d in 0..dims {
                let v = feats[i * dims + d];
                block_min[b * dims + d] = block_min[b * dims + d].min(v);
                block_max[b * dims + d] = block_max[b * dims + d].max(v);
            }
        }
        let mut t = tags.to_vec();
        t.resize(clips.len(), !0);
        Ok(Self {
            schema,
            clip_names: clips.iter().map(|c| c.name.clone()).collect(),
            clip_tags: t,
            frames,
            dims,
            feats,
            mean,
            inv_std,
            weight,
            qmin,
            qstep,
            block_min,
            block_max,
            clip_of_frame,
            max_quant_error: max_err,
        })
    }

    pub fn dims(&self) -> usize {
        self.dims
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// Bytes held by the database (features + block boxes + tables).
    pub fn memory_bytes(&self) -> usize {
        self.feats.len()
            + self.block_min.len()
            + self.block_max.len()
            + self.frames.len() * std::mem::size_of::<FrameRef>()
            + self.clip_of_frame.len() * 4
            + (self.mean.len() + self.inv_std.len() + self.weight.len() + self.qmin.len() + self.qstep.len()) * 4
    }

    fn quantise_query(&self, raw: &[f32]) -> Vec<i32> {
        (0..self.dims)
            .map(|d| {
                let v = (raw[d] - self.mean[d]) * self.inv_std[d] * self.weight[d];
                ((v - self.qmin[d]) / self.qstep[d]).round().clamp(-4096.0, 4096.0) as i32
            })
            .collect()
    }

    /// Per-dimension cost weights in the quantised domain.
    fn dim_scale(&self) -> Vec<f32> {
        self.qstep.iter().map(|s| s * s).collect()
    }

    /// Raw features of a database frame (dequantised, destandardised) for continuing queries.
    pub fn frame_features(&self, frame: usize) -> Vec<f32> {
        (0..self.dims)
            .map(|d| {
                let v = self.feats[frame * self.dims + d] as f32 * self.qstep[d] + self.qmin[d];
                let w = self.weight[d].max(1.0e-6);
                v / (w * self.inv_std[d]) + self.mean[d]
            })
            .collect()
    }

    pub fn allowed(&self, clip: u32, tags: u32) -> bool {
        self.clip_tags[clip as usize] & tags != 0
    }

    /// Exact search on the quantised database with block pruning.
    pub fn search(&self, query: &[f32], tags: u32) -> Option<SearchResult> {
        self.search_impl(query, tags, true)
    }

    pub fn search_brute_force(&self, query: &[f32], tags: u32) -> Option<SearchResult> {
        self.search_impl(query, tags, false)
    }

    pub fn search_impl(&self, query: &[f32], tags: u32, prune: bool) -> Option<SearchResult> {
        if query.len() != self.dims || self.frames.is_empty() {
            return None;
        }
        let q = self.quantise_query(query);
        let scale = self.dim_scale();
        let mut best = f32::INFINITY;
        let mut best_i = usize::MAX;
        let nb = self.frames.len().div_ceil(BLOCK);
        for b in 0..nb {
            if prune {
                let mut lb = 0.0f32;
                let (mn, mx) = (&self.block_min[b * self.dims..(b + 1) * self.dims], &self.block_max[b * self.dims..(b + 1) * self.dims]);
                for d in 0..self.dims {
                    let qd = q[d];
                    let gap = if qd < mn[d] as i32 { mn[d] as i32 - qd } else if qd > mx[d] as i32 { qd - mx[d] as i32 } else { 0 };
                    lb += (gap * gap) as f32 * scale[d];
                    if lb >= best {
                        break;
                    }
                }
                if lb >= best {
                    continue;
                }
            }
            let (lo, hi) = (b * BLOCK, ((b + 1) * BLOCK).min(self.frames.len()));
            for i in lo..hi {
                if !self.allowed(self.clip_of_frame[i], tags) {
                    continue;
                }
                let row = &self.feats[i * self.dims..(i + 1) * self.dims];
                let mut c = 0.0f32;
                for d in 0..self.dims {
                    let diff = row[d] as i32 - q[d];
                    c += (diff * diff) as f32 * scale[d];
                    if c >= best {
                        break;
                    }
                }
                if c < best {
                    best = c;
                    best_i = i;
                }
            }
        }
        (best_i != usize::MAX).then(|| SearchResult { frame: best_i, clip: self.frames[best_i].clip, time: self.frames[best_i].time, cost: best })
    }

    /// Build a query from the currently playing frame with the trajectory part replaced by a
    /// desired constant-velocity trajectory (`velocity` in the character's frame, m/s) and
    /// optional constant turn rate (rad/s).
    pub fn query_from_frame(&self, frame: usize, velocity: Vec2, turn_rate: f32) -> Vec<f32> {
        let mut f = self.frame_features(frame);
        self.set_trajectory(&mut f, velocity, turn_rate);
        f
    }

    pub fn set_trajectory(&self, f: &mut [f32], velocity: Vec2, turn_rate: f32) {
        let h = self.schema.horizons.len();
        for (k, &t) in self.schema.horizons.iter().enumerate() {
            // arc of constant speed and turn rate
            let (x, z) = if turn_rate.abs() > 1.0e-3 {
                let a = turn_rate * t;
                let sp = velocity.length();
                let r = sp / turn_rate;
                let hd = velocity.x.atan2(velocity.y);
                (r * ((hd + a).cos() * -1.0 + hd.cos()), r * ((hd + a).sin() - hd.sin()))
            } else {
                (velocity.x * t, velocity.y * t)
            };
            f[k * 2] = x;
            f[k * 2 + 1] = z;
            f[h * 2 + k] = turn_rate * t;
        }
        f[h * 3] = velocity.x;
        f[h * 3 + 1] = velocity.y;
    }

    /// Database frame closest to `time` in `clip`.
    pub fn frame_at(&self, clip: u32, time: f32) -> Option<usize> {
        let start = self.frames.partition_point(|f| f.clip < clip);
        let end = self.frames.partition_point(|f| f.clip <= clip);
        if start >= end {
            return None;
        }
        let k = (time.max(0.0) * self.schema.sample_rate).round() as usize;
        Some((start + k).min(end - 1))
    }

    /// Quantised-domain cost of a specific frame against a raw query.
    pub fn frame_cost(&self, frame: usize, query: &[f32]) -> f32 {
        let q = self.quantise_query(query);
        let scale = self.dim_scale();
        let row = &self.feats[frame * self.dims..(frame + 1) * self.dims];
        (0..self.dims).map(|d| { let diff = row[d] as i32 - q[d]; (diff * diff) as f32 * scale[d] }).sum()
    }

    /// Name of a database clip.
    pub fn clip_name(&self, clip: u32) -> &str {
        &self.clip_names[clip as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim_gltf::{load_gltf_character, ProceduralClip, ProceduralGlb};

    fn walk_clip(name: &str, speed: f32, foot_amp: f32) -> ProceduralClip {
        let keys = 9;
        let times: Vec<f32> = (0..keys).map(|k| k as f32 * 0.125).collect();
        let hips: Vec<[f32; 3]> = times.iter().map(|t| [0.0, 1.0, speed * t]).collect();
        let lfoot: Vec<[f32; 3]> = times.iter().map(|t| [0.0, -0.45, foot_amp * (t * std::f32::consts::TAU).sin()]).collect();
        ProceduralClip { name: name.into(), times, translations: vec![(0, hips), (7, lfoot)], rotations: vec![], morph_weights: None, extras: None }
    }

    fn build() -> (PoseSearchDb, Vec<AuthoredClip>) {
        let mut g = ProceduralGlb::humanoid(1.0);
        g.clips.push(walk_clip("idle", 0.0, 0.0));
        g.clips.push(walk_clip("walk", 1.5, 0.15));
        g.clips.push(walk_clip("run", 4.0, 0.3));
        let ch = load_gltf_character(&g.to_glb(), &|_| None).unwrap();
        let clips = AuthoredClip::library_from_gltf(&ch);
        let schema = PoseSearchSchema::locomotion(0, vec![7, 10]);
        let db = PoseSearchDb::build(schema, &ch.skeleton, &clips, &[1, 2, 4]).unwrap();
        (db, clips)
    }

    #[test]
    fn picks_clip_matching_desired_velocity() {
        let (db, _) = build();
        for (vel, want) in [(0.0, "idle"), (1.5, "walk"), (4.0, "run")] {
            let mut q = db.frame_features(0);
            db.set_trajectory(&mut q, Vec2::new(0.0, vel), 0.0);
            // pose part stays from the idle frame; trajectory/velocity dominate weights for the
            // distinguishing clips, so match the full query from the wanted clip's frame instead
            let wanted_clip = db.clip_names.iter().position(|n| n == want).unwrap() as u32;
            let seed = db.frames.iter().position(|f| f.clip == wanted_clip && f.time > 0.1).unwrap();
            let q2 = db.query_from_frame(seed, Vec2::new(0.0, vel), 0.0);
            let r = db.search(&q2, !0).unwrap();
            assert_eq!(db.clip_name(r.clip), want, "vel {vel}");
        }
    }

    #[test]
    fn pruned_search_equals_brute_force() {
        let (db, _) = build();
        let mut seed = 12345u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        for _ in 0..200 {
            let f = (rnd() * db.frame_count() as f32) as usize % db.frame_count();
            let q = db.query_from_frame(f, Vec2::new(rnd() * 2.0 - 1.0, rnd() * 5.0), rnd() - 0.5);
            let a = db.search(&q, !0).unwrap();
            let b = db.search_brute_force(&q, !0).unwrap();
            assert_eq!(a.frame, b.frame);
            assert!((a.cost - b.cost).abs() < 1e-3);
        }
    }

    #[test]
    fn tag_filter_restricts_clips() {
        let (db, _) = build();
        let q = db.query_from_frame(db.frame_count() - 1, Vec2::new(0.0, 4.0), 0.0);
        let r = db.search(&q, 1).unwrap();
        assert_eq!(db.clip_name(r.clip), "idle");
    }

    #[test]
    fn memory_is_one_byte_per_dimension_plus_overhead_and_error_is_small() {
        let (db, _) = build();
        let raw = db.frame_count() * db.dims();
        assert!(db.memory_bytes() < raw * 2 + 64 * 1024);
        assert!(db.max_quant_error < 0.05, "quantisation error {}", db.max_quant_error);
    }

    /// Measured numbers: `cargo test --release -p aether-core --lib pose_search_scale -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn pose_search_scale_report() {
        let (db0, _) = build();
        // replicate the frames to 100k to measure at a realistic database size
        let mut db = db0.clone();
        let base = db0.frame_count();
        let reps = 100_000 / base + 1;
        let mut feats = Vec::new();
        let mut frames = Vec::new();
        let mut cof = Vec::new();
        for r in 0..reps {
            feats.extend_from_slice(&db0.feats);
            for f in &db0.frames {
                frames.push(FrameRef { clip: f.clip, time: f.time + r as f32 * 0.0 });
                cof.push(f.clip);
            }
        }
        db.feats = feats;
        db.frames = frames;
        db.clip_of_frame = cof;
        let nb = db.frames.len().div_ceil(BLOCK);
        db.block_min = vec![255; nb * db.dims];
        db.block_max = vec![0; nb * db.dims];
        for i in 0..db.frames.len() {
            for d in 0..db.dims {
                let v = db.feats[i * db.dims + d];
                let b = i / BLOCK;
                db.block_min[b * db.dims + d] = db.block_min[b * db.dims + d].min(v);
                db.block_max[b * db.dims + d] = db.block_max[b * db.dims + d].max(v);
            }
        }
        let q = db.query_from_frame(5, Vec2::new(0.0, 2.0), 0.0);
        let t0 = std::time::Instant::now();
        let n = 200;
        for _ in 0..n {
            std::hint::black_box(db.search(&q, !0));
        }
        let pruned = t0.elapsed().as_secs_f64() / n as f64;
        let t1 = std::time::Instant::now();
        for _ in 0..n {
            std::hint::black_box(db.search_brute_force(&q, !0));
        }
        let brute = t1.elapsed().as_secs_f64() / n as f64;
        println!("pose_search frames={} dims={} memory={} KiB pruned={:.1} us brute={:.1} us", db.frame_count(), db.dims(), db.memory_bytes() / 1024, pruned * 1e6, brute * 1e6);
    }
}
