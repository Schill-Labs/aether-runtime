//! Crowd animation: shared evaluation and vertex animation baking
//! (`anim.animation_sharing`, `anim.crowds_vat`).
//!
//! * [`SharedAnimGroup`] evaluates a few leader instances (each in a different gait/phase) and
//!   lets any number of followers borrow the leader's skin matrices, so a crowd of thousands
//!   costs a handful of graph evaluations plus a copy per visible character.
//! * [`bake_vat`] bakes a clip into a vertex animation table (positions per vertex per frame)
//!   that a GPU vertex shader can sample without any skeleton work. The table is exported as
//!   16-bit normalised values with the bounds needed to decode them. The shader side is not part
//!   of this module.

use crate::anim_gltf::GltfSkinMesh;
use crate::anim_graph::CompiledGraph;
use crate::anim_graph_rt::{tick_batch, AnimGraphInstance};
use crate::animation::{AnimationClip, Skeleton};
use glam::{Mat4, Vec3};
use std::sync::Arc;

/// One shared leader: a parameter set and a start phase.
#[derive(Clone, Debug)]
pub struct LeaderSpec {
    pub params: Vec<(String, f32)>,
    /// Seconds to run before the first frame so leaders are out of step with each other.
    pub warmup_s: f32,
}

pub struct SharedAnimGroup {
    leaders: Vec<AnimGraphInstance>,
    specs: Vec<LeaderSpec>,
}

impl SharedAnimGroup {
    pub fn new(graph: Arc<CompiledGraph>, specs: Vec<LeaderSpec>) -> Self {
        let mut leaders: Vec<AnimGraphInstance> = specs.iter().map(|_| AnimGraphInstance::new(graph.clone())).collect();
        for (l, s) in leaders.iter_mut().zip(&specs) {
            for (n, v) in &s.params {
                l.set_float(n, *v);
            }
            let steps = (s.warmup_s * 60.0) as usize;
            for _ in 0..steps {
                l.tick(1.0 / 60.0);
            }
        }
        Self { leaders, specs }
    }

    pub fn leader_count(&self) -> usize {
        self.leaders.len()
    }

    /// Advance every leader (in parallel).
    pub fn tick(&mut self, dt: f32) {
        tick_batch(&mut self.leaders, dt);
    }

    /// The leader whose parameters are closest to `wanted` (sum of absolute differences), with
    /// `salt` choosing among equally close leaders so followers spread over them.
    pub fn pick(&self, wanted: &[(&str, f32)], salt: usize) -> usize {
        let cost = |s: &LeaderSpec| -> f32 { wanted.iter().map(|(n, v)| (s.params.iter().find(|p| p.0 == *n).map_or(0.0, |p| p.1) - v).abs()).sum() };
        let best = self.specs.iter().map(cost).fold(f32::MAX, f32::min);
        let ties: Vec<usize> = (0..self.specs.len()).filter(|&i| cost(&self.specs[i]) <= best + 1.0e-4).collect();
        ties[salt % ties.len()]
    }

    pub fn skin(&self, leader: usize) -> &[[[f32; 4]; 4]] {
        self.leaders[leader].skin_matrices()
    }

    pub fn morph(&self, leader: usize) -> &[f32; 52] {
        self.leaders[leader].morph_weights()
    }
}

/// A baked vertex animation table.
#[derive(Clone, Debug)]
pub struct VatBake {
    pub frames: usize,
    pub vertices: usize,
    pub fps: f32,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    /// Frame-major `[frame][vertex]` positions.
    pub positions: Vec<[f32; 3]>,
}

/// Bake `clip` over `mesh` with linear blend skinning at `fps` (loop-closed: the last frame is
/// not repeated).
pub fn bake_vat(skel: &Skeleton, mesh: &GltfSkinMesh, clip: &AnimationClip, fps: f32) -> VatBake {
    let fps = fps.max(1.0);
    let frames = ((clip.duration * fps).round() as usize).max(1);
    let n = mesh.positions.len();
    let mut positions = Vec::with_capacity(frames * n);
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for f in 0..frames {
        let t = f as f32 / fps;
        let world = skel.compute_world_matrices(&clip.sample(skel, t));
        let skin: Vec<Mat4> = world.iter().zip(&skel.inverse_bind_matrices).map(|(w, ibm)| *w * *ibm).collect();
        for v in 0..n {
            let p = Vec3::from_array(mesh.positions[v]);
            let mut out = Vec3::ZERO;
            for k in 0..4 {
                let w = mesh.weights[v][k];
                if w > 0.0 {
                    out += skin[(mesh.joints[v][k] as usize).min(skin.len() - 1)].transform_point3(p) * w;
                }
            }
            for a in 0..3 {
                lo[a] = lo[a].min(out[a]);
                hi[a] = hi[a].max(out[a]);
            }
            positions.push(out.to_array());
        }
    }
    VatBake { frames, vertices: n, fps, bounds_min: lo, bounds_max: hi, positions }
}

impl VatBake {
    /// Position of `vertex` at time `t` (looping, linear between baked frames).
    pub fn sample(&self, vertex: usize, t: f32) -> [f32; 3] {
        let f = (t * self.fps).rem_euclid(self.frames as f32);
        let (a, u) = (f.floor() as usize % self.frames, f.fract());
        let b = (a + 1) % self.frames;
        let (pa, pb) = (Vec3::from_array(self.positions[a * self.vertices + vertex]), Vec3::from_array(self.positions[b * self.vertices + vertex]));
        pa.lerp(pb, u).to_array()
    }

    /// 16-bit normalised RGBA texels (`[frame][vertex]`, alpha unused) plus the decode bounds.
    pub fn to_rgba16(&self) -> Vec<[u16; 4]> {
        let ext = [0, 1, 2].map(|a| (self.bounds_max[a] - self.bounds_min[a]).max(1.0e-9));
        self.positions.iter().map(|p| [0, 1, 2].map(|a| (((p[a] - self.bounds_min[a]) / ext[a]).clamp(0.0, 1.0) * 65535.0).round() as u16)).map(|c| [c[0], c[1], c[2], 65535]).collect()
    }

    pub fn decode_rgba16(&self, texel: [u16; 4]) -> [f32; 3] {
        [0, 1, 2].map(|a| self.bounds_min[a] + (self.bounds_max[a] - self.bounds_min[a]) * texel[a] as f32 / 65535.0)
    }

    pub fn memory_bytes(&self) -> usize {
        self.frames * self.vertices * 8
    }
}
