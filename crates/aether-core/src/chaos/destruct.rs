//! Runtime destruction: bond damage, strain propagation, incremental structural support,
//! chunk bodies and replication state.

use super::fracture::{leaf_inertia_unit, FractureAsset};
use super::material::{FractureBehavior, MaterialParams};
use super::pool::{Handle, StateHasher};
use super::debris::{DebrisBodies, DebrisMeta, NONE};
use super::solver::ExtPoint;
use super::scene::{ChaosEvent, DebrisParticle, Sinks};
use crate::physics_parry::ParryPhysicsWorld;
use glam::{Mat3, Quat, Vec3};
use std::collections::VecDeque;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeafState {
    /// Still part of the static structure.
    Attached,
    /// Disconnected from every anchor; waiting in the fall queue (still collides).
    Unsupported,
    /// Part of a free rigid chunk body.
    Body,
    /// Gone (removed, or emitted as a particle).
    Removed,
}

#[derive(Clone, Copy, Debug)]
pub struct DestructibleConfig {
    /// Cluster level that falls as one body when support is lost (`1` = coarsest). `None`
    /// uses level 1 if the asset has a hierarchy, otherwise single leaves.
    pub fall_level: Option<u8>,
    /// Scale applied to proxy-box half extents (the proxy over-bounds Voronoi pieces).
    pub proxy_shrink: f32,
    /// Multiplier from collision impulse to bond damage.
    pub impact_gain: f32,
    /// Pieces smaller than this fraction of the mean leaf volume become particles.
    pub min_body_volume_frac: f32,
    /// Spawn the whole asset as one free rigid body instead of a static structure.
    /// `None` = free when the asset has no anchors.
    pub free: Option<bool>,
    pub emit_events: bool,
}

impl Default for DestructibleConfig {
    fn default() -> Self {
        Self {
            fall_level: None,
            proxy_shrink: 0.94,
            impact_gain: 8.0,
            min_body_volume_frac: 0.12,
            free: None,
            emit_events: true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum DamageShape {
    /// Hits the leaf nearest to `pos`.
    Point { pos: [f32; 3] },
    Radial { center: [f32; 3], radius: f32 },
    Line { a: [f32; 3], b: [f32; 3], radius: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Falloff {
    None,
    Linear,
    Quadratic,
}

#[derive(Clone, Copy, Debug)]
pub struct DamageSpec {
    pub shape: DamageShape,
    /// Impulse-equivalent (N*s) applied at full strength.
    pub amount: f32,
    pub falloff: Falloff,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct StepBudget {
    pub breaks: u32,
    pub spawns: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DestructStats {
    pub leaves: u32,
    pub attached: u32,
    pub unsupported: u32,
    pub in_bodies: u32,
    pub removed: u32,
    pub bonds: u32,
    pub bonds_broken: u32,
    pub pending_breaks: u32,
    pub pending_falls: u32,
    pub breaks_last_step: u32,
    pub bodies_spawned_last_step: u32,
    pub particles_emitted: u32,
    pub bodies_dropped: u32,
}

enum Source {
    Static,
    Body { pos: Vec3, rot: Quat, lin: Vec3, ang: Vec3 },
}

pub struct Destructible {
    asset: Arc<FractureAsset>,
    handle: Handle,
    pub cfg: DestructibleConfig,
    pub pos: Vec3,
    pub rot: Quat,
    pub mat: MaterialParams,
    n: usize,
    nlevels: usize,
    state: Vec<LeafState>,
    leaf_comp: Vec<u32>,
    leaf_body: Vec<Handle>,
    leaf_off: Vec<Vec3>,
    next_leaf: Vec<u32>,
    leaf_bend: Vec<Vec3>,
    leaf_mass: Vec<f32>,
    leaf_radius: Vec<f32>,
    leaf_anchor: Vec<bool>,
    bond_cap: Vec<f32>,
    bond_damage: Vec<f32>,
    bond_plastic: Vec<f32>,
    bond_broken: Vec<bool>,
    bond_queued: Vec<bool>,
    bond_hops: Vec<u8>,
    adj_start: Vec<u32>,
    adj: Vec<(u32, u32)>,
    comp_anchors: Vec<i32>,
    comp_free: Vec<u32>,
    mark_a: Vec<u32>,
    mark_b: Vec<u32>,
    epoch: u32,
    qa: Vec<u32>,
    qb: Vec<u32>,
    scratch: Vec<u32>,
    group_mark: Vec<u32>,
    group_epoch: u32,
    break_queue: VecDeque<u32>,
    fall_queue: VecDeque<u32>,
    // Static spatial grid over attached leaves (local space).
    grid_min: Vec3,
    grid_cs: f32,
    grid_dims: [i32; 3],
    grid_head: Vec<u32>,
    entry_leaf: Vec<u32>,
    entry_next: Vec<u32>,
    stamp: Vec<u32>,
    stamp_epoch: u32,
    cand: Vec<u32>,
    world_min: Vec3,
    world_max: Vec3,
    mean_volume: f32,
    pub stats: DestructStats,
    attached_count: u32,
    proxy_id: Option<u32>,
    proxy_attached: u32,
    proxy_age: u32,
}

#[inline]
fn bit_leaf(v: &mut Vec<u32>, n: usize) {
    v.clear();
    v.resize(n, 0);
}

impl Destructible {
    pub fn new(
        asset: Arc<FractureAsset>,
        handle: Handle,
        pos: Vec3,
        rot: Quat,
        cfg: DestructibleConfig,
    ) -> Result<Self, String> {
        asset.validate()?;
        if !pos.is_finite() || !rot.is_finite() {
            return Err("destructible transform must be finite".into());
        }
        let rot = rot.normalize();
        let n = asset.leaves.len();
        let nb = asset.bonds.len();
        let mat = asset.material.params();
        let nlevels = asset.cluster_of.len();

        let mut deg = vec![0u32; n + 1];
        for b in &asset.bonds {
            deg[b.a as usize] += 1;
            deg[b.b as usize] += 1;
        }
        let mut adj_start = vec![0u32; n + 1];
        for i in 0..n {
            adj_start[i + 1] = adj_start[i] + deg[i];
        }
        let mut fill = adj_start.clone();
        let mut adj = vec![(0u32, 0u32); adj_start[n] as usize];
        for (bi, b) in asset.bonds.iter().enumerate() {
            adj[fill[b.a as usize] as usize] = (b.b, bi as u32);
            fill[b.a as usize] += 1;
            adj[fill[b.b as usize] as usize] = (b.a, bi as u32);
            fill[b.b as usize] += 1;
        }

        let leaf_mass: Vec<f32> = asset.leaves.iter().map(|l| l.volume * mat.density).collect();
        let leaf_radius: Vec<f32> = asset
            .leaves
            .iter()
            .map(|l| l.verts.iter().map(|v| Vec3::from_array(*v).length()).fold(0.0, f32::max))
            .collect();
        let bond_cap: Vec<f32> = asset
            .bonds
            .iter()
            .map(|b| {
                (mat.bond_strength * b.area * mat.orientation_factor(Vec3::from_array(b.normal))).max(1.0e-3)
            })
            .collect();
        let mut leaf_anchor = vec![false; n];
        for a in &asset.anchors {
            leaf_anchor[*a as usize] = true;
        }
        let mean_volume = asset.leaves.iter().map(|l| l.volume).sum::<f32>() / n as f32;

        // Grid over local bounds.
        let bmin = Vec3::from_array(asset.bounds_min);
        let bmax = Vec3::from_array(asset.bounds_max);
        let mut mean_ext = 0.0;
        for l in &asset.leaves {
            mean_ext += Vec3::from_array(l.aabb_half).max_element() * 2.0;
        }
        mean_ext /= n as f32;
        let cs = (mean_ext * 1.5).max(1.0e-3);
        let ext = (bmax - bmin).max(Vec3::splat(1.0e-3));
        let dims = [
            ((ext.x / cs).ceil() as i32).clamp(1, 256),
            ((ext.y / cs).ceil() as i32).clamp(1, 256),
            ((ext.z / cs).ceil() as i32).clamp(1, 256),
        ];
        let cs = cs.max(ext.x / dims[0] as f32).max(ext.y / dims[1] as f32).max(ext.z / dims[2] as f32);
        let ncell = (dims[0] * dims[1] * dims[2]) as usize;
        let mut grid_head = vec![NONE; ncell];
        let mut entry_leaf = Vec::new();
        let mut entry_next = Vec::new();
        let cl = |v: f32, a: usize, dims: &[i32; 3]| (((v - bmin[a]) / cs).floor() as i32).clamp(0, dims[a] - 1);
        for (i, l) in asset.leaves.iter().enumerate() {
            let c = Vec3::from_array(l.center) + Vec3::from_array(l.aabb_center);
            let h = Vec3::from_array(l.aabb_half);
            let (lo, hi) = (c - h, c + h);
            for z in cl(lo.z, 2, &dims)..=cl(hi.z, 2, &dims) {
                for y in cl(lo.y, 1, &dims)..=cl(hi.y, 1, &dims) {
                    for x in cl(lo.x, 0, &dims)..=cl(hi.x, 0, &dims) {
                        let cell = (x + dims[0] * (y + dims[1] * z)) as usize;
                        entry_leaf.push(i as u32);
                        entry_next.push(grid_head[cell]);
                        grid_head[cell] = (entry_leaf.len() - 1) as u32;
                    }
                }
            }
        }

        // World-space bounds of the intact structure.
        let mut wmin = Vec3::splat(f32::MAX);
        let mut wmax = Vec3::splat(f32::MIN);
        for i in 0..8 {
            let c = Vec3::new(
                if i & 1 == 0 { bmin.x } else { bmax.x },
                if i & 2 == 0 { bmin.y } else { bmax.y },
                if i & 4 == 0 { bmin.z } else { bmax.z },
            );
            let w = pos + rot * c;
            wmin = wmin.min(w);
            wmax = wmax.max(w);
        }

        let mut d = Self {
            asset,
            handle,
            cfg,
            pos,
            rot,
            mat,
            n,
            nlevels,
            state: vec![LeafState::Attached; n],
            leaf_comp: vec![0; n],
            leaf_body: vec![Handle::INVALID; n],
            leaf_off: vec![Vec3::ZERO; n],
            next_leaf: vec![NONE; n],
            leaf_bend: vec![Vec3::ZERO; n],
            leaf_mass,
            leaf_radius,
            leaf_anchor,
            bond_cap,
            bond_damage: vec![0.0; nb],
            bond_plastic: vec![0.0; nb],
            bond_broken: vec![false; nb],
            bond_queued: vec![false; nb],
            bond_hops: vec![0; nb],
            adj_start,
            adj,
            comp_anchors: Vec::new(),
            comp_free: Vec::new(),
            mark_a: vec![0; n],
            mark_b: vec![0; n],
            epoch: 0,
            qa: Vec::with_capacity(n),
            qb: Vec::with_capacity(n),
            scratch: Vec::with_capacity(n),
            group_mark: vec![0; n],
            group_epoch: 0,
            break_queue: VecDeque::with_capacity(nb.max(1)),
            fall_queue: VecDeque::with_capacity(n),
            grid_min: bmin,
            grid_cs: cs,
            grid_dims: dims,
            grid_head,
            entry_leaf,
            entry_next,
            stamp: vec![0; n],
            stamp_epoch: 0,
            cand: Vec::with_capacity(64),
            world_min: wmin,
            world_max: wmax,
            mean_volume,
            stats: DestructStats::default(),
            attached_count: n as u32,
            proxy_id: None,
            proxy_attached: n as u32,
            proxy_age: 0,
        };
        d.init_components();
        d.refresh_stats();
        Ok(d)
    }

    pub fn handle(&self) -> Handle {
        self.handle
    }

    pub fn asset(&self) -> &Arc<FractureAsset> {
        &self.asset
    }

    pub fn leaf_count(&self) -> usize {
        self.n
    }

    pub fn leaf_state(&self, leaf: usize) -> Option<LeafState> {
        self.state.get(leaf).copied()
    }

    pub fn bond_count(&self) -> usize {
        self.bond_broken.len()
    }

    pub fn bond_is_broken(&self, b: usize) -> bool {
        self.bond_broken.get(b).copied().unwrap_or(false)
    }

    pub fn bond_damage(&self, b: usize) -> f32 {
        self.bond_damage.get(b).copied().unwrap_or(0.0)
    }

    pub fn bond_plastic(&self, b: usize) -> f32 {
        self.bond_plastic.get(b).copied().unwrap_or(0.0)
    }

    pub fn bond_capacity(&self, b: usize) -> f32 {
        self.bond_cap.get(b).copied().unwrap_or(0.0)
    }

    pub fn leaf_bend(&self, leaf: usize) -> Vec3 {
        self.leaf_bend.get(leaf).copied().unwrap_or(Vec3::ZERO)
    }

    pub fn is_free(&self) -> bool {
        self.cfg.free.unwrap_or(self.asset.anchors.is_empty())
    }

    pub fn set_material(&mut self, preset: super::material::MaterialPreset) {
        self.mat = preset.params();
        for (i, b) in self.asset.bonds.iter().enumerate() {
            self.bond_cap[i] = (self.mat.bond_strength
                * b.area
                * self.mat.orientation_factor(Vec3::from_array(b.normal)))
            .max(1.0e-3);
        }
        for (i, l) in self.asset.leaves.iter().enumerate() {
            self.leaf_mass[i] = l.volume * self.mat.density;
        }
    }

    pub fn overlaps_sphere(&self, p: Vec3, r: f32) -> bool {
        let rr = Vec3::splat(r);
        !(p.x + rr.x < self.world_min.x
            || p.y + rr.y < self.world_min.y
            || p.z + rr.z < self.world_min.z
            || p.x - rr.x > self.world_max.x
            || p.y - rr.y > self.world_max.y
            || p.z - rr.z > self.world_max.z)
    }

    pub fn world_bounds(&self) -> (Vec3, Vec3) {
        (self.world_min, self.world_max)
    }

    fn leaf_world_center(&self, leaf: usize) -> Vec3 {
        let l = &self.asset.leaves[leaf];
        self.pos + self.rot * (Vec3::from_array(l.center) + self.leaf_bend[leaf])
    }

    fn bond_world_center(&self, b: usize) -> Vec3 {
        self.pos + self.rot * Vec3::from_array(self.asset.bonds[b].center)
    }

    // ----------------------------------------------------------------- components

    fn alloc_comp(&mut self) -> u32 {
        if let Some(c) = self.comp_free.pop() {
            c
        } else {
            self.comp_anchors.push(0);
            (self.comp_anchors.len() - 1) as u32
        }
    }

    fn init_components(&mut self) {
        self.comp_anchors = Vec::with_capacity(self.n + 1);
        self.comp_free = Vec::new();
        let mut seen = vec![false; self.n];
        let mut stack: Vec<u32> = Vec::new();
        let mut unsupported: Vec<u32> = Vec::new();
        for s in 0..self.n {
            if seen[s] {
                continue;
            }
            let c = self.alloc_comp();
            let mut anchors = 0;
            let mut members: Vec<u32> = Vec::new();
            seen[s] = true;
            stack.push(s as u32);
            while let Some(x) = stack.pop() {
                self.leaf_comp[x as usize] = c;
                members.push(x);
                if self.leaf_anchor[x as usize] {
                    anchors += 1;
                }
                let (a0, a1) = (self.adj_start[x as usize] as usize, self.adj_start[x as usize + 1] as usize);
                for k in a0..a1 {
                    let (o, bnd) = self.adj[k];
                    if !self.bond_broken[bnd as usize] && !seen[o as usize] {
                        seen[o as usize] = true;
                        stack.push(o);
                    }
                }
            }
            self.comp_anchors[c as usize] = anchors;
            if anchors == 0 && !self.is_free() {
                unsupported.extend_from_slice(&members);
            }
        }
        for l in unsupported {
            self.state[l as usize] = LeafState::Unsupported;
            self.fall_queue.push_back(l);
        }
    }

    /// For a free destructible (a prop): turn the whole asset into one rigid body.
    pub fn spawn_free(&mut self, rigid: &mut DebrisBodies, sinks: &mut Sinks, vel: Vec3) {
        if !self.is_free() {
            return;
        }
        let mut group: Vec<u32> = (0..self.n as u32).collect();
        for l in &group {
            self.state[*l as usize] = LeafState::Unsupported;
        }
        self.spawn_group(&mut group, Source::Static, 0, rigid, sinks);
        if let Some(h) = self.leaf_body.first().copied() {
            if rigid.contains(h) {
                rigid.set_velocity(h, vel, Vec3::ZERO);
            }
        }
        self.fall_queue.clear();
    }

    // ------------------------------------------------------------------- damage

    fn add_bond_damage(&mut self, b: usize, frac: f32, hops: u8) {
        if self.bond_broken[b] || !frac.is_finite() || frac <= 0.0 {
            return;
        }
        let mut will_break = false;
        match self.mat.behavior {
            FractureBehavior::Ductile => {
                let y = self.mat.yield_fraction;
                let d = self.bond_damage[b] + frac;
                if d > y {
                    let excess = d - self.bond_damage[b].max(y);
                    self.bond_plastic[b] += excess;
                    self.bond_damage[b] = y;
                    let bd = self.asset.bonds[b];
                    let n = Vec3::from_array(bd.normal);
                    let la = bd.a as usize;
                    let lb = bd.b as usize;
                    let ha = Vec3::from_array(self.asset.leaves[la].aabb_half).min_element();
                    let hb = Vec3::from_array(self.asset.leaves[lb].aabb_half).min_element();
                    let amt = excess.min(1.0) * 0.1;
                    self.leaf_bend[la] = (self.leaf_bend[la] - n * (amt * ha)).clamp_length_max(ha * 0.6);
                    self.leaf_bend[lb] = (self.leaf_bend[lb] + n * (amt * hb)).clamp_length_max(hb * 0.6);
                } else {
                    self.bond_damage[b] = d;
                }
                if self.bond_plastic[b] >= self.mat.plastic_limit {
                    will_break = true;
                }
            }
            _ => {
                self.bond_damage[b] += frac;
                if self.bond_damage[b] >= 1.0 {
                    will_break = true;
                }
            }
        }
        if will_break && !self.bond_queued[b] {
            self.bond_queued[b] = true;
            self.bond_hops[b] = hops;
            self.break_queue.push_back(b as u32);
        }
    }

    /// Distribute an impact impulse over the intact bonds of `leaf`.
    pub fn apply_leaf_impact(&mut self, leaf: usize, point: Vec3, impulse: f32) {
        if leaf >= self.n || !impulse.is_finite() || impulse <= 0.0 {
            return;
        }
        let j = impulse * self.cfg.impact_gain;
        let (a0, a1) = (self.adj_start[leaf] as usize, self.adj_start[leaf + 1] as usize);
        let mut wsum = 0.0f32;
        for k in a0..a1 {
            let (_, b) = self.adj[k];
            if self.bond_broken[b as usize] {
                continue;
            }
            let d2 = point.distance_squared(self.bond_world_center(b as usize));
            wsum += 1.0 / (0.02 + d2);
        }
        if wsum <= 0.0 {
            return;
        }
        let hops = self.mat.propagation_hops;
        for k in a0..a1 {
            let (_, b) = self.adj[k];
            let bu = b as usize;
            if self.bond_broken[bu] {
                continue;
            }
            let d2 = point.distance_squared(self.bond_world_center(bu));
            let w = (1.0 / (0.02 + d2)) / wsum;
            let frac = j * w / self.bond_cap[bu];
            self.add_bond_damage(bu, frac, hops);
        }
    }

    /// Explicit damage API (point / radial / line with falloff).
    pub fn apply_damage(&mut self, spec: &DamageSpec) -> usize {
        if !spec.amount.is_finite() || spec.amount <= 0.0 {
            return 0;
        }
        let hops = self.mat.propagation_hops;
        match spec.shape {
            DamageShape::Point { pos } => {
                let p = Vec3::from_array(pos);
                let mut best = usize::MAX;
                let mut bd = f32::MAX;
                for i in 0..self.n {
                    if !matches!(self.state[i], LeafState::Attached | LeafState::Unsupported) {
                        continue;
                    }
                    let d = self.leaf_world_center(i).distance_squared(p);
                    if d < bd {
                        bd = d;
                        best = i;
                    }
                }
                if best == usize::MAX {
                    return 0;
                }
                let j = spec.amount / self.cfg.impact_gain.max(1.0e-3);
                self.apply_leaf_impact(best, p, j);
                1
            }
            DamageShape::Radial { center, radius } => {
                let c = Vec3::from_array(center);
                self.damage_bonds(spec, hops, |s, bc| bc.distance(c) / radius.max(1.0e-4) * (s * 0.0 + 1.0))
            }
            DamageShape::Line { a, b, radius } => {
                let (a, b) = (Vec3::from_array(a), Vec3::from_array(b));
                let ab = b - a;
                let l2 = ab.length_squared().max(1.0e-12);
                self.damage_bonds(spec, hops, move |_, bc| {
                    let t = ((bc - a).dot(ab) / l2).clamp(0.0, 1.0);
                    bc.distance(a + ab * t) / radius.max(1.0e-4)
                })
            }
        }
    }

    fn damage_bonds(&mut self, spec: &DamageSpec, hops: u8, norm_dist: impl Fn(f32, Vec3) -> f32) -> usize {
        let mut hit = 0;
        for b in 0..self.bond_broken.len() {
            if self.bond_broken[b] {
                continue;
            }
            let bd = self.asset.bonds[b];
            if !matches!(self.state[bd.a as usize], LeafState::Attached | LeafState::Unsupported) {
                continue;
            }
            let t = norm_dist(0.0, self.bond_world_center(b));
            if t >= 1.0 {
                continue;
            }
            let w = match spec.falloff {
                Falloff::None => 1.0,
                Falloff::Linear => 1.0 - t,
                Falloff::Quadratic => (1.0 - t) * (1.0 - t),
            };
            self.add_bond_damage(b, spec.amount * w / self.bond_cap[b], hops);
            hit += 1;
        }
        hit
    }

    /// Remove the anchor flag of every anchored leaf within `radius` of `center` (support
    /// removal: the structure above loses its connection to the ground).
    pub fn remove_support(&mut self, center: Vec3, radius: f32) -> usize {
        let mut cnt = 0;
        for i in 0..self.n {
            if self.leaf_anchor[i] && self.leaf_world_center(i).distance(center) <= radius {
                self.set_anchor(i, false);
                cnt += 1;
            }
        }
        cnt
    }

    pub fn set_anchor(&mut self, leaf: usize, anchored: bool) {
        if leaf >= self.n || self.leaf_anchor[leaf] == anchored {
            return;
        }
        self.leaf_anchor[leaf] = anchored;
        if self.state[leaf] != LeafState::Attached {
            return;
        }
        let c = self.leaf_comp[leaf] as usize;
        self.comp_anchors[c] += if anchored { 1 } else { -1 };
        if self.comp_anchors[c] <= 0 && !self.is_free() {
            self.collapse_component(leaf as u32);
        }
    }

    /// Mark every attached leaf connected to `start` as unsupported and queue the fall.
    fn collapse_component(&mut self, start: u32) {
        self.epoch = self.epoch.wrapping_add(1).max(1);
        let e = self.epoch;
        self.qa.clear();
        self.qa.push(start);
        self.mark_a[start as usize] = e;
        let mut i = 0;
        while i < self.qa.len() {
            let x = self.qa[i] as usize;
            i += 1;
            let (a0, a1) = (self.adj_start[x] as usize, self.adj_start[x + 1] as usize);
            for k in a0..a1 {
                let (o, b) = self.adj[k];
                if self.bond_broken[b as usize] || self.state[o as usize] != LeafState::Attached {
                    continue;
                }
                if self.mark_a[o as usize] != e {
                    self.mark_a[o as usize] = e;
                    self.qa.push(o);
                }
            }
        }
        let list = std::mem::take(&mut self.qa);
        self.mark_unsupported(&list);
        self.qa = list;
    }

    fn mark_unsupported(&mut self, list: &[u32]) {
        for &l in list {
            if self.state[l as usize] == LeafState::Attached {
                self.state[l as usize] = LeafState::Unsupported;
                self.attached_count -= 1;
                self.fall_queue.push_back(l);
            }
        }
    }

    /// Break bond `b`. `silent` skips events, propagation and connectivity (used when a
    /// chunk is severed from its neighbours).
    fn break_bond(&mut self, b: usize, silent: bool, sinks: &mut Sinks) {
        if self.bond_broken[b] {
            return;
        }
        self.bond_broken[b] = true;
        self.bond_damage[b] = self.bond_damage[b].max(1.0);
        if !silent {
            self.stats.breaks_last_step += 1;
        }
        let bd = self.asset.bonds[b];
        if self.cfg.emit_events {
            sinks.push_event(ChaosEvent::BondBroken {
                dest: self.handle,
                bond: b as u32,
                pos: self.bond_world_center(b).to_array(),
                impulse: self.bond_cap[b],
                material: self.mat.preset,
            });
        }
        if silent {
            return;
        }
        let hops = self.bond_hops[b];
        if hops > 0 && self.mat.propagation > 0.0 {
            let energy = self.mat.propagation * self.bond_cap[b];
            for leaf in [bd.a as usize, bd.b as usize] {
                let (a0, a1) = (self.adj_start[leaf] as usize, self.adj_start[leaf + 1] as usize);
                for k in a0..a1 {
                    let (_, nb) = self.adj[k];
                    let nbu = nb as usize;
                    if self.bond_broken[nbu] {
                        continue;
                    }
                    let frac = energy / self.bond_cap[nbu];
                    self.add_bond_damage(nbu, frac, hops - 1);
                }
            }
        }
        if self.state[bd.a as usize] == LeafState::Attached && self.state[bd.b as usize] == LeafState::Attached {
            self.split_check(bd.a, bd.b, sinks);
        }
    }

    /// After bond `(u, v)` broke: did the component split, and is a side now unsupported?
    /// Lock-step BFS from both ends; cost is bounded by the smaller side.
    fn split_check(&mut self, u: u32, v: u32, sinks: &mut Sinks) {
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.mark_a.iter_mut().for_each(|m| *m = 0);
            self.mark_b.iter_mut().for_each(|m| *m = 0);
            self.epoch = 1;
        }
        let e = self.epoch;
        self.qa.clear();
        self.qb.clear();
        self.qa.push(u);
        self.qb.push(v);
        self.mark_a[u as usize] = e;
        self.mark_b[v as usize] = e;
        let (mut ia, mut ib) = (0usize, 0usize);
        let small_is_a;
        loop {
            if ia >= self.qa.len() {
                small_is_a = true;
                break;
            }
            let x = self.qa[ia] as usize;
            ia += 1;
            let (a0, a1) = (self.adj_start[x] as usize, self.adj_start[x + 1] as usize);
            for k in a0..a1 {
                let (o, b) = self.adj[k];
                if self.bond_broken[b as usize] || self.state[o as usize] != LeafState::Attached {
                    continue;
                }
                if self.mark_b[o as usize] == e {
                    return; // still connected
                }
                if self.mark_a[o as usize] != e {
                    self.mark_a[o as usize] = e;
                    self.qa.push(o);
                }
            }
            if ib >= self.qb.len() {
                small_is_a = false;
                break;
            }
            let x = self.qb[ib] as usize;
            ib += 1;
            let (a0, a1) = (self.adj_start[x] as usize, self.adj_start[x + 1] as usize);
            for k in a0..a1 {
                let (o, b) = self.adj[k];
                if self.bond_broken[b as usize] || self.state[o as usize] != LeafState::Attached {
                    continue;
                }
                if self.mark_a[o as usize] == e {
                    return;
                }
                if self.mark_b[o as usize] != e {
                    self.mark_b[o as usize] = e;
                    self.qb.push(o);
                }
            }
        }
        // Separated. The exhausted side is complete; the other side keeps the old component.
        let (small, other_seed) = if small_is_a {
            (std::mem::take(&mut self.qa), v)
        } else {
            (std::mem::take(&mut self.qb), u)
        };
        let old = self.leaf_comp[other_seed as usize] as usize;
        let newc = self.alloc_comp();
        let mut anchors = 0;
        for &l in &small {
            self.leaf_comp[l as usize] = newc;
            if self.leaf_anchor[l as usize] {
                anchors += 1;
            }
        }
        self.comp_anchors[newc as usize] = anchors;
        self.comp_anchors[old] -= anchors;
        let small_count = small.len();
        if anchors == 0 {
            self.mark_unsupported(&small);
            self.emit_collapse(small_count, &small, sinks);
        }
        if small_is_a {
            self.qa = small;
        } else {
            self.qb = small;
        }
        if self.comp_anchors[old] <= 0 && !self.is_free() {
            // The big side lost its only anchors to the small side.
            self.collapse_component(other_seed);
            let list = std::mem::take(&mut self.qa);
            let cnt = list.len();
            self.emit_collapse(cnt, &list, sinks);
            self.qa = list;
        }
    }

    fn emit_collapse(&self, count: usize, leaves: &[u32], sinks: &mut Sinks) {
        if !self.cfg.emit_events || leaves.is_empty() {
            return;
        }
        let mut c = Vec3::ZERO;
        for &l in leaves {
            c += self.leaf_world_center(l as usize);
        }
        c /= leaves.len() as f32;
        sinks.push_event(ChaosEvent::Collapse {
            dest: self.handle,
            leaves: count as u32,
            pos: c.to_array(),
            material: self.mat.preset,
        });
    }

    // ------------------------------------------------------------------ stepping

    /// Process queued breaks and falls within the step budget.
    pub fn process(&mut self, mut budget: StepBudget, rigid: &mut DebrisBodies, sinks: &mut Sinks) {
        self.stats.breaks_last_step = 0;
        self.stats.bodies_spawned_last_step = 0;
        while budget.breaks > 0 {
            let Some(b) = self.break_queue.pop_front() else { break };
            self.bond_queued[b as usize] = false;
            if self.bond_broken[b as usize] {
                continue;
            }
            self.break_bond(b as usize, false, sinks);
            budget.breaks -= 1;
        }
        while budget.spawns > 0 {
            let Some(leaf) = self.fall_queue.pop_front() else { break };
            if self.state[leaf as usize] != LeafState::Unsupported {
                continue;
            }
            let mut group = std::mem::take(&mut self.scratch);
            self.gather_group(leaf, &mut group);
            let level = self.fall_body_level();
            self.spawn_group(&mut group, Source::Static, level, rigid, sinks);
            self.scratch = group;
            budget.spawns -= 1;
            self.stats.bodies_spawned_last_step += 1;
        }
        self.refresh_stats();
    }

    fn fall_body_level(&self) -> u8 {
        if self.nlevels == 0 {
            return 1; // leaf level (nlevels + 1)
        }
        match self.cfg.fall_level {
            Some(l) if l as usize <= self.nlevels && l >= 1 => l,
            Some(_) => (self.nlevels + 1) as u8,
            None => 1,
        }
    }

    fn gather_group(&mut self, start: u32, out: &mut Vec<u32>) {
        out.clear();
        let level = self.fall_body_level() as usize;
        if level > self.nlevels {
            out.push(start);
            return;
        }
        let cid = self.asset.cluster_of[level - 1][start as usize];
        self.group_epoch = self.group_epoch.wrapping_add(1).max(1);
        let ge = self.group_epoch;
        out.push(start);
        self.group_mark[start as usize] = ge;
        let mut i = 0;
        while i < out.len() {
            let x = out[i] as usize;
            i += 1;
            let (a0, a1) = (self.adj_start[x] as usize, self.adj_start[x + 1] as usize);
            for k in a0..a1 {
                let (o, b) = self.adj[k];
                let ou = o as usize;
                if self.bond_broken[b as usize]
                    || self.state[ou] != LeafState::Unsupported
                    || self.group_mark[ou] == ge
                    || self.asset.cluster_of[level - 1][ou] != cid
                {
                    continue;
                }
                self.group_mark[ou] = ge;
                out.push(o);
            }
        }
    }

    /// Create a rigid body (or a particle) from `group`. Bonds leaving the group are broken.
    #[allow(clippy::ptr_arg)]
    fn spawn_group(
        &mut self,
        group: &mut Vec<u32>,
        src: Source,
        level: u8,
        rigid: &mut DebrisBodies,
        sinks: &mut Sinks,
    ) {
        if group.is_empty() {
            return;
        }
        // Sever bonds to everything outside the group.
        self.group_epoch = self.group_epoch.wrapping_add(1).max(1);
        let ge = self.group_epoch;
        for &l in group.iter() {
            self.group_mark[l as usize] = ge;
        }
        #[allow(clippy::needless_range_loop)]
        for gi in 0..group.len() {
            let x = group[gi] as usize;
            let (a0, a1) = (self.adj_start[x] as usize, self.adj_start[x + 1] as usize);
            for k in a0..a1 {
                let (o, b) = self.adj[k];
                if !self.bond_broken[b as usize] && self.group_mark[o as usize] != ge {
                    self.break_bond(b as usize, true, sinks);
                }
            }
        }

        // World positions of the members and total mass.
        let mut mass = 0.0f32;
        let mut com = Vec3::ZERO;
        let mut volume = 0.0f32;
        let (src_rot, src_lin, src_ang, src_pos) = match src {
            Source::Static => (self.rot, Vec3::ZERO, Vec3::ZERO, self.pos),
            Source::Body { pos, rot, lin, ang } => (rot, lin, ang, pos),
        };
        for &l in group.iter() {
            let lu = l as usize;
            let wp = match src {
                Source::Static => self.leaf_world_center(lu),
                Source::Body { .. } => src_pos + src_rot * self.leaf_off[lu],
            };
            self.leaf_off[lu] = wp; // temporarily world position
            mass += self.leaf_mass[lu];
            com += wp * self.leaf_mass[lu];
            volume += self.asset.leaves[lu].volume;
        }
        com /= mass.max(1.0e-9);
        let vel_at = |p: Vec3| src_lin + src_ang.cross(p - src_pos);

        let tiny = volume < self.mean_volume * self.cfg.min_body_volume_frac;
        if tiny {
            for &l in group.iter() {
                self.state[l as usize] = LeafState::Removed;
                self.leaf_off[l as usize] = Vec3::ZERO;
                if self.state[l as usize] != LeafState::Attached {
                    // attached_count already adjusted when marked unsupported
                }
            }
            sinks.push_particle(DebrisParticle {
                position: com.to_array(),
                velocity: vel_at(com).to_array(),
                volume,
                mass,
                material: self.mat.preset,
            });
            self.stats.particles_emitted += 1;
            return;
        }

        let inv_rot = src_rot.conjugate();
        let mut inertia = Mat3::ZERO;
        let mut bmin = Vec3::splat(f32::MAX);
        let mut bmax = Vec3::splat(f32::MIN);
        let mut radius = 0.0f32;
        let mut prev = NONE;
        let mut head = NONE;
        for &l in group.iter() {
            let lu = l as usize;
            let wp = self.leaf_off[lu];
            let off = inv_rot * (wp - com);
            self.leaf_off[lu] = off;
            let leaf = &self.asset.leaves[lu];
            let m = self.leaf_mass[lu];
            inertia += leaf_inertia_unit(leaf) * self.mat.density;
            let d2 = off.length_squared();
            inertia += (Mat3::IDENTITY * d2 - Mat3::from_cols(off * off.x, off * off.y, off * off.z)) * m;
            let c = Vec3::from_array(leaf.aabb_center);
            let hh = Vec3::from_array(leaf.aabb_half);
            let lo = off + c - hh;
            let hi = off + c + hh;
            bmin = bmin.min(lo);
            bmax = bmax.max(hi);
            for v in &leaf.verts {
                radius = radius.max((off + Vec3::from_array(*v)).length());
            }
            self.next_leaf[lu] = NONE;
            if prev != NONE {
                self.next_leaf[prev as usize] = l;
            } else {
                head = l;
            }
            prev = l;
        }
        if inertia.determinant().abs() <= 1.0e-12 {
            inertia = Mat3::IDENTITY * mass.max(1.0e-6);
        }
        let shrink = self.cfg.proxy_shrink.clamp(0.5, 1.0);
        let meta = DebrisMeta {
            dest: self.handle,
            head_leaf: head,
            leaf_count: group.len() as u32,
            level,
            material: self.mat.preset.id(),
            break_speed: self.mat.chunk_break_speed,
            ..Default::default()
        };
        let _ = radius;
        let spawned = rigid.spawn_box(
            com,
            src_rot,
            vel_at(com),
            src_ang,
            mass.max(1.0e-6),
            inertia,
            (bmin + bmax) * 0.5,
            ((bmax - bmin) * 0.5 * shrink).max(Vec3::splat(1.0e-3)),
            self.mat.friction,
            self.mat.restitution,
            meta,
        );
        let handle = match spawned {
            Ok(h) => h,
            Err(_) => {
                // Pool exhausted: the piece degrades to a particle rather than blocking.
                for &l in group.iter() {
                    self.state[l as usize] = LeafState::Removed;
                }
                sinks.push_particle(DebrisParticle {
                    position: com.to_array(),
                    velocity: vel_at(com).to_array(),
                    volume,
                    mass,
                    material: self.mat.preset,
                });
                self.stats.bodies_dropped += 1;
                return;
            }
        };
        for &l in group.iter() {
            self.state[l as usize] = LeafState::Body;
            self.leaf_body[l as usize] = handle;
        }
        if self.cfg.emit_events {
            sinks.push_event(ChaosEvent::Break {
                dest: self.handle,
                leaves: group.len() as u32,
                pos: com.to_array(),
                impulse: mass * vel_at(com).length(),
                material: self.mat.preset,
            });
        }
    }

    /// Split a chunk body into its child clusters (or leaves). Returns the number of bodies
    /// created.
    pub fn split_body(&mut self, bh: Handle, rigid: &mut DebrisBodies, sinks: &mut Sinks) -> u32 {
        let Some(b) = rigid.get(bh) else { return 0 };
        if b.meta.leaf_count <= 1 || b.meta.dest != self.handle {
            return 0;
        }
        let src = Source::Body {
            pos: b.pos,
            rot: b.rot,
            lin: b.lin_vel,
            ang: b.ang_vel,
        };
        let child_level = b.meta.level as usize + 1;
        let mut head = b.meta.head_leaf;
        let mut keyed: Vec<(u32, u32)> = Vec::with_capacity(b.meta.leaf_count as usize);
        while head != NONE {
            let key = if child_level <= self.nlevels {
                self.asset.cluster_of[child_level - 1][head as usize]
            } else {
                head
            };
            keyed.push((key, head));
            head = self.next_leaf[head as usize];
        }
        keyed.sort_unstable();
        rigid.remove(bh);
        let mut created = 0;
        let mut i = 0;
        let mut group: Vec<u32> = Vec::new();
        let (spos, srot, slin, sang) = match src {
            Source::Body { pos, rot, lin, ang } => (pos, rot, lin, ang),
            Source::Static => unreachable!(),
        };
        while i < keyed.len() {
            let mut j = i;
            group.clear();
            while j < keyed.len() && keyed[j].0 == keyed[i].0 {
                group.push(keyed[j].1);
                j += 1;
            }
            // Parent offsets are still in leaf_off (relative to the parent COM).
            self.spawn_group(
                &mut group,
                Source::Body { pos: spos, rot: srot, lin: slin, ang: sang },
                child_level as u8,
                rigid,
                sinks,
            );
            created += 1;
            i = j;
        }
        created
    }

    /// Forget a body that the rigid pool removed (fade-out / eviction): its leaves are gone.
    pub fn on_body_removed(&mut self, head: u32) {
        let mut l = head;
        while l != NONE {
            self.state[l as usize] = LeafState::Removed;
            let n = self.next_leaf[l as usize];
            self.next_leaf[l as usize] = NONE;
            l = n;
        }
    }

    fn refresh_stats(&mut self) {
        let mut s = DestructStats {
            leaves: self.n as u32,
            bonds: self.bond_broken.len() as u32,
            breaks_last_step: self.stats.breaks_last_step,
            bodies_spawned_last_step: self.stats.bodies_spawned_last_step,
            particles_emitted: self.stats.particles_emitted,
            bodies_dropped: self.stats.bodies_dropped,
            pending_breaks: self.break_queue.len() as u32,
            pending_falls: self.fall_queue.len() as u32,
            ..Default::default()
        };
        for st in &self.state {
            match st {
                LeafState::Attached => s.attached += 1,
                LeafState::Unsupported => s.unsupported += 1,
                LeafState::Body => s.in_bodies += 1,
                LeafState::Removed => s.removed += 1,
            }
        }
        s.bonds_broken = self.bond_broken.iter().filter(|b| **b).count() as u32;
        self.attached_count = s.attached;
        self.stats = s;
    }

    // ---------------------------------------------------------------- collision

    fn query_leaves(&mut self, c_local: Vec3, r: f32) {
        self.cand.clear();
        self.stamp_epoch = self.stamp_epoch.wrapping_add(1);
        if self.stamp_epoch == 0 {
            self.stamp.iter_mut().for_each(|s| *s = 0);
            self.stamp_epoch = 1;
        }
        let se = self.stamp_epoch;
        let cs = self.grid_cs;
        let d = self.grid_dims;
        let cl = |v: f32, a: usize| (((v - self.grid_min[a]) / cs).floor() as i32).clamp(0, d[a] - 1);
        let (lo, hi) = (c_local - Vec3::splat(r), c_local + Vec3::splat(r));
        for z in cl(lo.z, 2)..=cl(hi.z, 2) {
            for y in cl(lo.y, 1)..=cl(hi.y, 1) {
                for x in cl(lo.x, 0)..=cl(hi.x, 0) {
                    let mut e = self.grid_head[(x + d[0] * (y + d[1] * z)) as usize];
                    while e != NONE {
                        let l = self.entry_leaf[e as usize];
                        if self.stamp[l as usize] != se {
                            self.stamp[l as usize] = se;
                            self.cand.push(l);
                        }
                        e = self.entry_next[e as usize];
                    }
                }
            }
        }
    }

    /// Contact points of a debris proxy box (shape centre `bpos`, rotation `brot`, half
    /// extents `bh`) against the attached pieces of this destructible: box corners inside
    /// (or within `spec` of) a piece hull, and hull vertices inside the box. `key_base` is
    /// or-ed with the leaf index to form the contact key.
    #[allow(clippy::too_many_arguments)]
    pub fn contact_points(
        &mut self,
        key_base: u32,
        bpos: Vec3,
        brot: Quat,
        bh: Vec3,
        spec: f32,
        out: &mut Vec<ExtPoint>,
    ) {
        if self.attached_count == 0 && self.stats.unsupported == 0 {
            return;
        }
        let br = bh.length() + spec;
        let inv_drot = self.rot.conjugate();
        let c_local = inv_drot * (bpos - self.pos);
        self.query_leaves(c_local, br);
        let cand = std::mem::take(&mut self.cand);
        let brot_inv = brot.conjugate();
        let mu = self.mat.friction;
        let e = self.mat.restitution;
        for &leaf in &cand {
            let lu = leaf as usize;
            if !matches!(self.state[lu], LeafState::Attached | LeafState::Unsupported) {
                continue;
            }
            let lp = &self.asset.leaves[lu];
            let lc = Vec3::from_array(lp.center) + self.leaf_bend[lu];
            if c_local.distance(lc) > br + self.leaf_radius[lu] {
                continue;
            }
            let key = key_base | (leaf & 0xF_FFFF);
            // Body corners inside the leaf hull.
            for corner in 0..8u32 {
                let s = Vec3::new(
                    if corner & 1 == 0 { -1.0 } else { 1.0 },
                    if corner & 2 == 0 { -1.0 } else { 1.0 },
                    if corner & 4 == 0 { -1.0 } else { 1.0 },
                );
                let pw = bpos + brot * (bh * s);
                let q = inv_drot * (pw - self.pos) - lc;
                let mut best = f32::MIN;
                let mut bn = Vec3::ZERO;
                for pl in &lp.planes {
                    let n = Vec3::new(pl[0], pl[1], pl[2]);
                    let sd = n.dot(q) - pl[3];
                    if sd > best {
                        best = sd;
                        bn = n;
                    }
                }
                if best <= spec && best > -bh.min_element() * 2.0 - 0.05 {
                    let nw = self.rot * bn; // hull outward, towards the body
                    out.push(ExtPoint {
                        key,
                        feature: corner,
                        point: pw - nw * (0.5 * best),
                        normal: -nw,
                        separation: best,
                        friction: mu,
                        restitution: e,
                    });
                }
            }
            // Leaf hull vertices inside (or just outside a face of) the body box.
            for (vi, v) in lp.verts.iter().enumerate() {
                let pw = self.pos + self.rot * (lc + Vec3::from_array(*v));
                let q = brot_inv * (pw - bpos);
                let pen = bh - q.abs();
                if pen.min_element() < -spec {
                    continue;
                }
                let negatives = (pen.x < 0.0) as u32 + (pen.y < 0.0) as u32 + (pen.z < 0.0) as u32;
                let axis = if negatives == 0 {
                    if pen.x <= pen.y && pen.x <= pen.z {
                        0
                    } else if pen.y <= pen.z {
                        1
                    } else {
                        2
                    }
                } else if negatives == 1 {
                    if pen.x < 0.0 {
                        0
                    } else if pen.y < 0.0 {
                        1
                    } else {
                        2
                    }
                } else {
                    continue;
                };
                let mut nl = Vec3::ZERO;
                nl[axis] = if q[axis] >= 0.0 { 1.0 } else { -1.0 };
                let n = brot * nl; // out of the box towards the vertex
                let sep = -pen[axis];
                out.push(ExtPoint {
                    key,
                    feature: 8 + vi as u32,
                    point: pw - n * (0.5 * sep),
                    normal: n,
                    separation: sep,
                    friction: mu,
                    restitution: e,
                });
            }
        }
        let mut cand = cand;
        cand.clear();
        self.cand = cand;
    }

    /// Sphere (a world body) striking attached pieces. `vel` is the pre-step velocity; the
    /// sphere is advanced by one step for look-ahead. Returns the impulse applied as damage.
    pub fn collide_sphere(&mut self, center: Vec3, vel: Vec3, radius: f32, mass: f32, dt: f32) -> f32 {
        if self.attached_count == 0 {
            return 0.0;
        }
        let next = center + vel * dt;
        let reach = radius + vel.length() * dt;
        if !self.overlaps_sphere(center, reach) && !self.overlaps_sphere(next, radius) {
            return 0.0;
        }
        let inv_drot = self.rot.conjugate();
        let c_local = inv_drot * (next - self.pos);
        self.query_leaves(c_local, radius + 0.05);
        let mut cand = std::mem::take(&mut self.cand);
        let mut hits: Vec<(u32, Vec3, f32)> = Vec::new();
        for &leaf in &cand {
            let lu = leaf as usize;
            if self.state[lu] != LeafState::Attached {
                continue;
            }
            let lp = &self.asset.leaves[lu];
            let lc = Vec3::from_array(lp.center) + self.leaf_bend[lu];
            let q = c_local - lc;
            let mut best = f32::MIN;
            let mut bn = Vec3::ZERO;
            for pl in &lp.planes {
                let n = Vec3::new(pl[0], pl[1], pl[2]);
                let sd = n.dot(q) - pl[3];
                if sd > best {
                    best = sd;
                    bn = n;
                }
            }
            if best < radius {
                let nw = self.rot * bn;
                let closing = -vel.dot(nw);
                if closing > 0.3 {
                    hits.push((leaf, next - nw * best, closing));
                }
            }
        }
        cand.clear();
        self.cand = cand;
        if hits.is_empty() {
            return 0.0;
        }
        hits.truncate(8);
        let share = 1.0 / hits.len() as f32;
        let mut total = 0.0;
        for (leaf, pt, closing) in hits {
            let j = mass * closing * 1.2 * share;
            self.apply_leaf_impact(leaf as usize, pt, j);
            total += j;
        }
        total
    }

    // ----------------------------------------------------------------- accessors

    /// World transform of a leaf piece (for rendering). `None` when removed.
    pub fn leaf_transform(&self, leaf: usize, rigid: &DebrisBodies) -> Option<(Vec3, Quat)> {
        match self.state.get(leaf)? {
            LeafState::Attached | LeafState::Unsupported => Some((self.leaf_world_center(leaf), self.rot)),
            LeafState::Body => {
                let b = rigid.get(self.leaf_body[leaf])?;
                Some((b.pos + b.rot * self.leaf_off[leaf], b.rot))
            }
            LeafState::Removed => None,
        }
    }

    /// Fade factor for a leaf (1 = opaque) while its body is being removed.
    pub fn leaf_alpha(&self, leaf: usize, rigid: &DebrisBodies) -> f32 {
        match self.state.get(leaf) {
            Some(LeafState::Body) => rigid
                .get(self.leaf_body[leaf])
                .map(|b| b.meta.fade.clamp(0.0, 1.0))
                .unwrap_or(0.0),
            Some(LeafState::Removed) | None => 0.0,
            _ => 1.0,
        }
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.u32(self.n as u32);
        for s in &self.state {
            h.u8(match s {
                LeafState::Attached => 0,
                LeafState::Unsupported => 1,
                LeafState::Body => 2,
                LeafState::Removed => 3,
            });
        }
        for (i, b) in self.bond_broken.iter().enumerate() {
            h.u8(*b as u8);
            h.f32(self.bond_damage[i]);
            h.f32(self.bond_plastic[i]);
        }
        h.u32(self.break_queue.len() as u32);
        h.u32(self.fall_queue.len() as u32);
    }

    /// Keep the host world's collision proxy for the intact structure in sync (a single
    /// static box around the attached pieces, so characters and world bodies collide with the
    /// standing part). Rebuilt at most every `period` calls and only after meaningful change.
    pub fn sync_world_proxy(&mut self, world: &mut ParryPhysicsWorld, period: u32) {
        self.proxy_age += 1;
        if self.proxy_age < period {
            return;
        }
        let changed = self.attached_count.abs_diff(self.proxy_attached);
        let need_first = self.proxy_id.is_none() && self.attached_count > 0;
        if !need_first && (changed as f32) < (self.n as f32 * 0.05).max(1.0) {
            return;
        }
        self.proxy_age = 0;
        if let Some(id) = self.proxy_id.take() {
            world.remove_body(id);
        }
        self.proxy_attached = self.attached_count;
        if self.attached_count == 0 {
            return;
        }
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for i in 0..self.n {
            if self.state[i] != LeafState::Attached {
                continue;
            }
            let l = &self.asset.leaves[i];
            let c = self.leaf_world_center(i) + self.rot * Vec3::from_array(l.aabb_center);
            let hh = Vec3::from_array(l.aabb_half);
            let rm = Mat3::from_quat(self.rot);
            let he = Vec3::new(
                rm.x_axis.x.abs() * hh.x + rm.y_axis.x.abs() * hh.y + rm.z_axis.x.abs() * hh.z,
                rm.x_axis.y.abs() * hh.x + rm.y_axis.y.abs() * hh.y + rm.z_axis.y.abs() * hh.z,
                rm.x_axis.z.abs() * hh.x + rm.y_axis.z.abs() * hh.y + rm.z_axis.z.abs() * hh.z,
            );
            lo = lo.min(c - he);
            hi = hi.max(c + he);
        }
        let center = (lo + hi) * 0.5;
        let half = ((hi - lo) * 0.5).max(Vec3::splat(0.01));
        if let Ok(id) = world.add_entity_box(None, "chaos_proxy", center.to_array(), half.to_array(), 0.0, true) {
            self.proxy_id = Some(id);
        }
    }

    pub fn release_world_proxy(&mut self, world: &mut ParryPhysicsWorld) {
        if let Some(id) = self.proxy_id.take() {
            world.remove_body(id);
        }
    }

    /// Diagnostic: recompute support from scratch and check it agrees with the incremental
    /// bookkeeping (every `Attached` leaf is reachable from an anchored `Attached` leaf, and
    /// no `Unsupported` leaf is).
    pub fn verify_support_invariant(&self) -> bool {
        if self.is_free() {
            return true;
        }
        let mut reach = vec![false; self.n];
        let mut stack: Vec<usize> = Vec::new();
        #[allow(clippy::needless_range_loop)]
        for i in 0..self.n {
            if self.leaf_anchor[i] && self.state[i] == LeafState::Attached {
                reach[i] = true;
                stack.push(i);
            }
        }
        while let Some(x) = stack.pop() {
            let (a0, a1) = (self.adj_start[x] as usize, self.adj_start[x + 1] as usize);
            for k in a0..a1 {
                let (o, b) = self.adj[k];
                let ou = o as usize;
                if !self.bond_broken[b as usize] && self.state[ou] == LeafState::Attached && !reach[ou] {
                    reach[ou] = true;
                    stack.push(ou);
                }
            }
        }
        (0..self.n).all(|i| self.state[i] != LeafState::Attached || reach[i])
    }

    /// Break one bond immediately (authoring / replication / tests); runs the normal
    /// connectivity and support update.
    pub fn break_bond_now(&mut self, bond: usize, sinks: &mut Sinks) -> bool {
        if bond >= self.bond_broken.len() || self.bond_broken[bond] {
            return false;
        }
        self.bond_hops[bond] = 0;
        self.break_bond(bond, false, sinks);
        self.refresh_stats();
        true
    }

    // --------------------------------------------------------------- replication

    /// Sorted ids of every broken bond.
    pub fn broken_bonds(&self) -> Vec<u32> {
        self.bond_broken
            .iter()
            .enumerate()
            .filter(|(_, b)| **b)
            .map(|(i, _)| i as u32)
            .collect()
    }

    /// Compact state: magic, topology hash, count, then LEB128 deltas of the sorted ids.
    pub fn encode_state(&self) -> Vec<u8> {
        let ids = self.broken_bonds();
        let mut out = Vec::with_capacity(16 + ids.len() * 2);
        out.extend_from_slice(b"CDS1");
        out.extend_from_slice(&self.asset.topology_hash().to_le_bytes());
        put_varint(&mut out, ids.len() as u64);
        let mut prev = 0u32;
        for id in ids {
            put_varint(&mut out, u64::from(id - prev));
            prev = id;
        }
        out
    }

    /// Apply a state produced by [`encode_state`]. Bonds are broken through the normal path,
    /// so structural support and chunk creation follow; events are emitted as for local
    /// breaks. Returns how many bonds changed.
    pub fn apply_state(&mut self, bytes: &[u8], sinks: &mut Sinks) -> Result<usize, String> {
        let ids = decode_state(bytes, self.asset.topology_hash(), self.bond_broken.len())?;
        let mut changed = 0;
        for id in ids {
            let b = id as usize;
            if !self.bond_broken[b] {
                self.bond_hops[b] = 0;
                self.bond_damage[b] = 1.0;
                self.break_bond(b, false, sinks);
                changed += 1;
            }
        }
        self.refresh_stats();
        Ok(changed)
    }
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn get_varint(b: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut v = 0u64;
    let mut shift = 0;
    loop {
        let byte = *b.get(*pos).ok_or("truncated state")?;
        *pos += 1;
        v |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(v);
        }
        shift += 7;
        if shift > 35 {
            return Err("varint too long".into());
        }
    }
}

/// Decode and validate a replication payload; returns ascending bond ids.
pub fn decode_state(bytes: &[u8], expect_topology: u64, bond_count: usize) -> Result<Vec<u32>, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"CDS1" {
        return Err("bad destruction state header".into());
    }
    let topo = u64::from_le_bytes(bytes[4..12].try_into().map_err(|_| "bad header")?);
    if topo != expect_topology {
        return Err("destruction state is for a different asset".into());
    }
    let mut pos = 12;
    let count = get_varint(bytes, &mut pos)? as usize;
    if count > bond_count {
        return Err("more broken bonds than the asset has".into());
    }
    let mut ids = Vec::with_capacity(count);
    let mut prev = 0u64;
    for i in 0..count {
        let d = get_varint(bytes, &mut pos)?;
        if i > 0 && d == 0 {
            return Err("bond ids not strictly ascending".into());
        }
        prev += d;
        if prev >= bond_count as u64 {
            return Err("bond id out of range".into());
        }
        ids.push(prev as u32);
    }
    if pos != bytes.len() {
        return Err("trailing bytes in destruction state".into());
    }
    Ok(ids)
}

#[allow(dead_code)]
fn _keep(_: fn(Quat, Vec3) -> Quat) {
    let _ = bit_leaf;
}
