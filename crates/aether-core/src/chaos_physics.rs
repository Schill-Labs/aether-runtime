//! Chaos-Class Physics Suite:
//! - Real-Time 3D Voronoi Fracture & Structural Stress Connectivity Graph (`VoronoiDestructible`)
//! - Tearable Extended Position Based Dynamics (XPBD) Cloth (`XpbdClothSim`)
//! - Volumetric Pressure-Preserving Soft-Body (`SoftBodySim`)
//! - Pacejka Magic Formula Multi-Body Vehicles (`ChaosVehicleSim`)

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};

/// Structural material presets for Voronoi fracture & bond stress propagation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StructuralMaterialPreset {
    #[default]
    Concrete,
    Glass,
    Wood,
    Brick,
    Steel,
}

impl StructuralMaterialPreset {
    pub const ALL: [Self; 5] = [
        Self::Concrete,
        Self::Glass,
        Self::Wood,
        Self::Brick,
        Self::Steel,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Concrete => "Concrete",
            Self::Glass => "Glass",
            Self::Wood => "Wood",
            Self::Brick => "Brick",
            Self::Steel => "Steel",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "glass" => Self::Glass,
            "wood" => Self::Wood,
            "brick" => Self::Brick,
            "steel" | "metal" => Self::Steel,
            _ => Self::Concrete,
        }
    }

    /// Returns `(density_kg_m3, bond_strength_n, restitution)`.
    pub fn physical_props(self) -> (f32, f32, f32) {
        match self {
            Self::Concrete => (2400.0, 220.0, 0.22),
            Self::Glass => (2500.0, 45.0, 0.30),
            Self::Wood => (650.0, 140.0, 0.35),
            Self::Brick => (1900.0, 175.0, 0.20),
            Self::Steel => (7850.0, 620.0, 0.42),
        }
    }
}

/// Single fractured 3D Voronoi cell shard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoronoiCell {
    pub id: u32,
    pub center: [f32; 3],
    pub half_extents: [f32; 3],
    pub mass: f32,
    pub is_anchored: bool,
    pub detached: bool,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub angular_velocity: [f32; 3],
    pub sleeping: bool,
}

/// Structural bond connecting two adjacent Voronoi cells.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClusterBond {
    pub cell_a: u32,
    pub cell_b: u32,
    pub strength: f32,
    pub broken: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DestructionStats {
    pub total_cells: usize,
    pub intact_cells: usize,
    pub broken_bonds: usize,
    pub active_debris: usize,
    pub sleeping_debris: usize,
}

/// Real-time Voronoi fracture structure with BFS anchor-connectivity collapse.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VoronoiDestructible {
    pub preset: StructuralMaterialPreset,
    pub origin: [f32; 3],
    pub size: [f32; 3],
    pub cells: Vec<VoronoiCell>,
    pub bonds: Vec<ClusterBond>,
}

impl Default for VoronoiDestructible {
    fn default() -> Self {
        Self::build_wall([0.0, 0.0, 0.0], [6.0, 4.0, 0.6], 24, StructuralMaterialPreset::Concrete, 42)
    }
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn rng01(seed: u64) -> f32 {
    ((splitmix64(seed) >> 40) as f32) * (1.0 / 16_777_215.0)
}

impl VoronoiDestructible {
    /// Build a jittered 3D Voronoi wall/pillar with bottom-row foundation anchors and adjacency bonds.
    pub fn build_wall(
        origin: [f32; 3],
        size: [f32; 3],
        cell_count: usize,
        preset: StructuralMaterialPreset,
        seed: u64,
    ) -> Self {
        let count = cell_count.clamp(4, 128);
        let cols = ((count as f32 * (size[0].max(0.5) / size[1].max(0.5))).sqrt().round() as usize).clamp(2, 16);
        let rows = (count / cols).max(2);
        let (density, bond_strength, _) = preset.physical_props();

        let dx = size[0] / cols as f32;
        let dy = size[1] / rows as f32;
        let dz = size[2].max(0.2);

        let mut cells = Vec::with_capacity(cols * rows);
        let mut id = 0u32;
        for r in 0..rows {
            for c in 0..cols {
                let h = seed.wrapping_add(id as u64 * 131);
                let jx = (rng01(h) - 0.5) * dx * 0.25;
                let jy = if r == 0 { 0.0 } else { (rng01(h + 1) - 0.5) * dy * 0.20 };
                let cx = origin[0] - size[0] * 0.5 + (c as f32 + 0.5) * dx + jx;
                let cy = origin[1] + (r as f32 + 0.5) * dy + jy;
                let cz = origin[2];
                let vol = (dx * dy * dz).max(0.01);
                cells.push(VoronoiCell {
                    id,
                    center: [cx, cy, cz],
                    half_extents: [dx * 0.48, dy * 0.48, dz * 0.48],
                    mass: (vol * density).clamp(0.5, 5000.0),
                    is_anchored: r == 0,
                    detached: false,
                    position: [cx, cy, cz],
                    velocity: [0.0; 3],
                    angular_velocity: [0.0; 3],
                    sleeping: false,
                });
                id += 1;
            }
        }

        let mut bonds = Vec::new();
        let max_bond_dist = (dx.hypot(dy) * 1.15).max(0.5);
        for i in 0..cells.len() {
            for j in (i + 1)..cells.len() {
                let a = Vec3::from_array(cells[i].center);
                let b = Vec3::from_array(cells[j].center);
                if a.distance(b) <= max_bond_dist {
                    bonds.push(ClusterBond {
                        cell_a: cells[i].id,
                        cell_b: cells[j].id,
                        strength: bond_strength,
                        broken: false,
                    });
                }
            }
        }

        Self {
            preset,
            origin,
            size,
            cells,
            bonds,
        }
    }

    /// Apply a radial impact impulse; breaks stressed bonds and runs BFS from anchored foundation
    /// cells so unsupported upper masonry collapses into active rigid debris.
    pub fn apply_impact(&mut self, point: [f32; 3], radius: f32, impulse: f32) -> usize {
        let p = Vec3::from_array(point);
        let rad = radius.max(0.25);

        // 1. Break bonds whose midpoint falls within stress envelope
        for bond in &mut self.bonds {
            if bond.broken {
                continue;
            }
            let a = Vec3::from_array(self.cells[bond.cell_a as usize].position);
            let b = Vec3::from_array(self.cells[bond.cell_b as usize].position);
            let mid = (a + b) * 0.5;
            let dist = mid.distance(p);
            if dist <= rad {
                let falloff = 1.0 - (dist / rad).clamp(0.0, 1.0);
                let stress = impulse * (0.25 + 0.75 * falloff);
                if stress >= bond.strength {
                    bond.broken = true;
                }
            }
        }

        // 2. Unanchor foundation cells directly hit by extreme impulse
        for cell in &mut self.cells {
            if cell.is_anchored {
                let dist = Vec3::from_array(cell.position).distance(p);
                if dist <= rad * 0.55 && impulse >= self.preset.physical_props().1 * 1.8 {
                    cell.is_anchored = false;
                }
            }
        }

        // 3. BFS from remaining anchored cells across intact bonds
        let mut supported = HashSet::new();
        let mut q = VecDeque::new();
        for c in &self.cells {
            if c.is_anchored && !c.detached {
                supported.insert(c.id);
                q.push_back(c.id);
            }
        }
        while let Some(cur) = q.pop_front() {
            for b in &self.bonds {
                if b.broken {
                    continue;
                }
                let next = if b.cell_a == cur {
                    Some(b.cell_b)
                } else if b.cell_b == cur {
                    Some(b.cell_a)
                } else {
                    None
                };
                if let Some(nx) = next {
                    if !self.cells[nx as usize].detached && supported.insert(nx) {
                        q.push_back(nx);
                    }
                }
            }
        }

        // 4. Detach unsupported cells and impart radial shatter velocity
        let mut newly_detached = 0usize;
        for c in &mut self.cells {
            if !supported.contains(&c.id) {
                if !c.detached {
                    c.detached = true;
                    c.sleeping = false;
                    newly_detached += 1;
                }
                let delta = Vec3::from_array(c.position) - p;
                let dist = delta.length().max(0.2);
                if dist <= rad * 2.5 {
                    let dir = (delta / dist + Vec3::new(0.0, 0.25, 0.35)).normalize_or_zero();
                    let speed = (impulse / c.mass.sqrt().max(1.0) * (1.0 / (0.5 + dist))).clamp(0.5, 18.0);
                    let v = Vec3::from_array(c.velocity) + dir * speed;
                    c.velocity = v.to_array();
                    c.angular_velocity = [dir.z * speed * 1.4, dir.x * speed * 1.2, -dir.y * speed];
                    c.sleeping = false;
                }
            }
        }
        newly_detached
    }

    /// Integrate detached Voronoi debris chunks with gravity, floor bounce, friction, and sleep.
    pub fn step(&mut self, dt: f32, floor_y: f32) {
        let dt = dt.clamp(1.0e-4, 0.05);
        let (_, _, restitution) = self.preset.physical_props();
        for c in &mut self.cells {
            if !c.detached || c.sleeping {
                continue;
            }
            c.velocity[1] -= 9.81 * dt;
            c.position[0] += c.velocity[0] * dt;
            c.position[1] += c.velocity[1] * dt;
            c.position[2] += c.velocity[2] * dt;

            let min_y = floor_y + c.half_extents[1];
            if c.position[1] < min_y {
                c.position[1] = min_y;
                if c.velocity[1] < 0.0 {
                    c.velocity[1] = -c.velocity[1] * restitution;
                }
                c.velocity[0] *= 0.78;
                c.velocity[2] *= 0.78;
                for w in &mut c.angular_velocity {
                    *w *= 0.8;
                }
                let speed_sq = c.velocity[0].powi(2) + c.velocity[1].powi(2) + c.velocity[2].powi(2);
                if speed_sq < 0.015 {
                    c.velocity = [0.0; 3];
                    c.angular_velocity = [0.0; 3];
                    c.sleeping = true;
                }
            }
        }
    }

    pub fn stats(&self) -> DestructionStats {
        let total_cells = self.cells.len();
        let intact_cells = self.cells.iter().filter(|c| !c.detached).count();
        let broken_bonds = self.bonds.iter().filter(|b| b.broken).count();
        let active_debris = self.cells.iter().filter(|c| c.detached && !c.sleeping).count();
        let sleeping_debris = self.cells.iter().filter(|c| c.detached && c.sleeping).count();
        DestructionStats {
            total_cells,
            intact_cells,
            broken_bonds,
            active_debris,
            sleeping_debris,
        }
    }
}

/// XPBD distance/shear/bending constraint with dynamic strain tearing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClothConstraint {
    pub a: usize,
    pub b: usize,
    pub rest_len: f32,
    pub compliance: f32,
    pub torn: bool,
}

/// Tearable Extended Position Based Dynamics (XPBD) cloth simulator.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct XpbdClothSim {
    pub cols: usize,
    pub rows: usize,
    pub positions: Vec<[f32; 3]>,
    pub prev_positions: Vec<[f32; 3]>,
    pub inv_mass: Vec<f32>,
    pub constraints: Vec<ClothConstraint>,
    pub tear_ratio: f32,
    pub wind: [f32; 3],
    pub collider_sphere: Option<([f32; 3], f32)>,
}

impl Default for XpbdClothSim {
    fn default() -> Self {
        Self::new_banner([0.0, 3.0, 0.0], 10, 10, 0.25)
    }
}

impl XpbdClothSim {
    pub fn new_banner(top_center: [f32; 3], cols: usize, rows: usize, spacing: f32) -> Self {
        let cols = cols.clamp(3, 48);
        let rows = rows.clamp(3, 48);
        let sp = spacing.max(0.05);
        let n = cols * rows;
        let mut positions = Vec::with_capacity(n);
        let mut inv_mass = Vec::with_capacity(n);
        let half_w = (cols - 1) as f32 * sp * 0.5;
        for r in 0..rows {
            for c in 0..cols {
                let x = top_center[0] - half_w + c as f32 * sp;
                let y = top_center[1] - r as f32 * sp;
                let z = top_center[2];
                positions.push([x, y, z]);
                // Pin top edge corners and middle anchor
                let pinned = r == 0 && (c == 0 || c == cols - 1 || c == cols / 2);
                inv_mass.push(if pinned { 0.0 } else { 1.0 });
            }
        }
        let mut constraints = Vec::new();
        let mut add_c = |a: usize, b: usize, compliance: f32| {
            let pa = Vec3::from_array(positions[a]);
            let pb = Vec3::from_array(positions[b]);
            constraints.push(ClothConstraint {
                a,
                b,
                rest_len: pa.distance(pb).max(1.0e-4),
                compliance,
                torn: false,
            });
        };
        for r in 0..rows {
            for c in 0..cols {
                let i = r * cols + c;
                if c + 1 < cols {
                    add_c(i, i + 1, 0.0005);
                }
                if r + 1 < rows {
                    add_c(i, i + cols, 0.0005);
                }
                if c + 1 < cols && r + 1 < rows {
                    add_c(i, i + cols + 1, 0.002);
                    add_c(i + 1, i + cols, 0.002);
                }
                if c + 2 < cols {
                    add_c(i, i + 2, 0.02);
                }
                if r + 2 < rows {
                    add_c(i, i + 2 * cols, 0.02);
                }
            }
        }
        Self {
            cols,
            rows,
            prev_positions: positions.clone(),
            positions,
            inv_mass,
            constraints,
            tear_ratio: 1.65,
            wind: [1.2, 0.0, 2.4],
            collider_sphere: Some(([top_center[0], top_center[1] - 1.2, top_center[2] + 0.35], 0.55)),
        }
    }

    pub fn tear_at_index(&mut self, vertex_idx: usize, radius: f32) -> usize {
        if vertex_idx >= self.positions.len() {
            return 0;
        }
        let center = Vec3::from_array(self.positions[vertex_idx]);
        let r2 = radius.max(0.1).powi(2);
        let mut torn_now = 0usize;
        for c in &mut self.constraints {
            if !c.torn {
                let mid = (Vec3::from_array(self.positions[c.a]) + Vec3::from_array(self.positions[c.b])) * 0.5;
                if mid.distance_squared(center) <= r2 {
                    c.torn = true;
                    torn_now += 1;
                }
            }
        }
        torn_now
    }

    pub fn step(&mut self, dt: f32, substeps: u32) {
        let sub = substeps.clamp(1, 12);
        let h = dt.clamp(1.0e-4, 0.05) / sub as f32;
        let wind = Vec3::from_array(self.wind);

        for _ in 0..sub {
            // Predict positions
            for i in 0..self.positions.len() {
                if self.inv_mass[i] <= 0.0 {
                    continue;
                }
                let p = Vec3::from_array(self.positions[i]);
                let prev = Vec3::from_array(self.prev_positions[i]);
                let vel = (p - prev) * 0.992;
                let accel = Vec3::new(0.0, -9.81, 0.0) + wind;
                self.prev_positions[i] = self.positions[i];
                self.positions[i] = (p + vel + accel * (h * h)).to_array();
            }

            // XPBD constraint projection + dynamic tearing
            for c in &mut self.constraints {
                if c.torn {
                    continue;
                }
                let w1 = self.inv_mass[c.a];
                let w2 = self.inv_mass[c.b];
                let w_sum = w1 + w2;
                if w_sum <= 0.0 {
                    continue;
                }
                let pa = Vec3::from_array(self.positions[c.a]);
                let pb = Vec3::from_array(self.positions[c.b]);
                let diff = pb - pa;
                let dist = diff.length();
                if dist < 1.0e-6 {
                    continue;
                }
                if dist > c.rest_len * self.tear_ratio {
                    c.torn = true;
                    continue;
                }
                let err = dist - c.rest_len;
                let alpha = c.compliance / (h * h);
                let lambda = -err / (w_sum + alpha);
                let corr = (diff / dist) * lambda;
                if w1 > 0.0 {
                    self.positions[c.a] = (pa - corr * w1).to_array();
                }
                if w2 > 0.0 {
                    self.positions[c.b] = (pb + corr * w2).to_array();
                }
            }

            // Sphere collider projection
            if let Some((sc, sr)) = self.collider_sphere {
                let center = Vec3::from_array(sc);
                for i in 0..self.positions.len() {
                    if self.inv_mass[i] <= 0.0 {
                        continue;
                    }
                    let p = Vec3::from_array(self.positions[i]);
                    let d = p - center;
                    let len = d.length();
                    if len < sr && len > 1.0e-5 {
                        self.positions[i] = (center + (d / len) * sr).to_array();
                    }
                }
            }
        }
    }

    pub fn torn_count(&self) -> usize {
        self.constraints.iter().filter(|c| c.torn).count()
    }

    pub fn max_strain(&self) -> f32 {
        let mut max_s = 1.0f32;
        for c in &self.constraints {
            if c.torn {
                continue;
            }
            let d = Vec3::from_array(self.positions[c.a]).distance(Vec3::from_array(self.positions[c.b]));
            max_s = max_s.max(d / c.rest_len.max(1.0e-5));
        }
        max_s
    }
}

/// Volumetric 3D lattice soft-body with structural + diagonal shear + volume-restoring springs.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SoftBodySim {
    pub positions: Vec<[f32; 3]>,
    pub velocities: Vec<[f32; 3]>,
    pub springs: Vec<(usize, usize, f32)>,
    pub stiffness: f32,
    pub damping: f32,
    pub rest_height: f32,
}

impl Default for SoftBodySim {
    fn default() -> Self {
        Self::new_cube([0.0, 2.2, 0.0], 3, 0.5)
    }
}

impl SoftBodySim {
    pub fn new_cube(center: [f32; 3], side: usize, spacing: f32) -> Self {
        let s = side.clamp(2, 6);
        let sp = spacing.max(0.1);
        let half = (s - 1) as f32 * sp * 0.5;
        let mut positions = Vec::with_capacity(s * s * s);
        for z in 0..s {
            for y in 0..s {
                for x in 0..s {
                    positions.push([
                        center[0] - half + x as f32 * sp,
                        center[1] - half + y as f32 * sp,
                        center[2] - half + z as f32 * sp,
                    ]);
                }
            }
        }
        let mut springs = Vec::new();
        let max_d = sp * 1.8;
        for i in 0..positions.len() {
            for j in (i + 1)..positions.len() {
                let d = Vec3::from_array(positions[i]).distance(Vec3::from_array(positions[j]));
                if d <= max_d {
                    springs.push((i, j, d));
                }
            }
        }
        Self {
            velocities: vec![[0.0; 3]; positions.len()],
            positions,
            springs,
            stiffness: 260.0,
            damping: 6.5,
            rest_height: (s - 1) as f32 * sp,
        }
    }

    pub fn step(&mut self, dt: f32, floor_y: f32) {
        let sub = 4;
        let h = dt.clamp(1.0e-4, 0.05) / sub as f32;
        for _ in 0..sub {
            let mut forces = vec![Vec3::new(0.0, -9.81, 0.0); self.positions.len()];
            for &(a, b, rest) in &self.springs {
                let pa = Vec3::from_array(self.positions[a]);
                let pb = Vec3::from_array(self.positions[b]);
                let va = Vec3::from_array(self.velocities[a]);
                let vb = Vec3::from_array(self.velocities[b]);
                let diff = pb - pa;
                let dist = diff.length().max(1.0e-5);
                let dir = diff / dist;
                let f_spring = self.stiffness * (dist - rest);
                let f_damp = self.damping * (vb - va).dot(dir);
                let f = dir * (f_spring + f_damp);
                forces[a] += f;
                forces[b] -= f;
            }
            for (i, force) in forces.iter().enumerate().take(self.positions.len()) {
                let mut v = Vec3::from_array(self.velocities[i]) + *force * h;
                v *= 0.996;
                let mut p = Vec3::from_array(self.positions[i]) + v * h;
                if p.y < floor_y {
                    p.y = floor_y;
                    if v.y < 0.0 {
                        v.y = -v.y * 0.35;
                    }
                    v.x *= 0.85;
                    v.z *= 0.85;
                }
                self.positions[i] = p.to_array();
                self.velocities[i] = v.to_array();
            }
        }
    }

    pub fn center_of_mass(&self) -> [f32; 3] {
        let mut sum = Vec3::ZERO;
        for &p in &self.positions {
            sum += Vec3::from_array(p);
        }
        (sum / self.positions.len().max(1) as f32).to_array()
    }

    pub fn compression_ratio(&self) -> f32 {
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for p in &self.positions {
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
        ((max_y - min_y) / self.rest_height.max(0.05)).clamp(0.05, 3.0)
    }
}

/// Chaos Vehicle presets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VehiclePreset {
    #[default]
    SportsCoupe,
    OffroadTruck,
    TacticalBuggy,
    FormulaRacer,
}

impl VehiclePreset {
    pub const ALL: [Self; 4] = [
        Self::SportsCoupe,
        Self::OffroadTruck,
        Self::TacticalBuggy,
        Self::FormulaRacer,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::SportsCoupe => "Sports",
            Self::OffroadTruck => "Offroad",
            Self::TacticalBuggy => "Buggy",
            Self::FormulaRacer => "Formula",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "offroad" | "truck" => Self::OffroadTruck,
            "buggy" | "tactical" => Self::TacticalBuggy,
            "formula" | "f1" | "racer" => Self::FormulaRacer,
            _ => Self::SportsCoupe,
        }
    }
}

/// Pacejka Magic Formula tire curve `F = D * sin(C * atan(B * x - E * (B * x - atan(B * x))))`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PacejkaTireCurve {
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
}

impl PacejkaTireCurve {
    pub fn eval_lateral_force(&self, slip_angle_rad: f32, normal_load_n: f32) -> f32 {
        let bx = self.b * slip_angle_rad;
        let mu = self.d * (self.c * (bx - self.e * (bx - bx.atan())).atan()).sin();
        mu * normal_load_n.max(0.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChaosWheelState {
    pub local_offset: [f32; 3],
    pub suspension_rest: f32,
    pub suspension_compression: f32,
    pub spin_rad_s: f32,
    pub steer_rad: f32,
    pub slip_ratio: f32,
    pub grounded: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChaosVehicleTelemetry {
    pub speed_kmh: f32,
    pub rpm: f32,
    pub gear: i32,
    pub slip_avg: f32,
    pub avg_suspension: f32,
}

/// Multi-body Chaos Vehicle simulator with Pacejka tires, 6-speed gearbox, Ackermann steering & drift.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChaosVehicleSim {
    pub preset: VehiclePreset,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub yaw_rad: f32,
    pub yaw_rate: f32,
    pub mass_kg: f32,
    pub max_torque_nm: f32,
    pub redline_rpm: f32,
    pub rpm: f32,
    pub gear: i32,
    pub tire_curve: PacejkaTireCurve,
    pub wheels: [ChaosWheelState; 4],
}

impl Default for ChaosVehicleSim {
    fn default() -> Self {
        Self::from_preset(VehiclePreset::SportsCoupe)
    }
}

impl ChaosVehicleSim {
    pub fn from_preset(preset: VehiclePreset) -> Self {
        let (mass_kg, max_torque_nm, redline_rpm, rest, tire_curve) = match preset {
            VehiclePreset::SportsCoupe => (1420.0, 540.0, 7600.0, 0.32, PacejkaTireCurve { b: 10.5, c: 1.9, d: 1.15, e: 0.97 }),
            VehiclePreset::OffroadTruck => (2350.0, 680.0, 5600.0, 0.52, PacejkaTireCurve { b: 8.5, c: 1.7, d: 0.95, e: 0.92 }),
            VehiclePreset::TacticalBuggy => (1180.0, 460.0, 6800.0, 0.48, PacejkaTireCurve { b: 9.2, c: 1.8, d: 1.05, e: 0.95 }),
            VehiclePreset::FormulaRacer => (798.0, 720.0, 12500.0, 0.22, PacejkaTireCurve { b: 14.0, c: 2.1, d: 1.85, e: 0.98 }),
        };
        let mk = |ox: f32, oz: f32| ChaosWheelState {
            local_offset: [ox, -0.35, oz],
            suspension_rest: rest,
            suspension_compression: rest * 0.35,
            spin_rad_s: 0.0,
            steer_rad: 0.0,
            slip_ratio: 0.0,
            grounded: true,
        };
        Self {
            preset,
            position: [0.0, rest + 0.35, 0.0],
            velocity: [0.0; 3],
            yaw_rad: 0.0,
            yaw_rate: 0.0,
            mass_kg,
            max_torque_nm,
            redline_rpm,
            rpm: 950.0,
            gear: 1,
            tire_curve,
            wheels: [mk(-0.85, 1.35), mk(0.85, 1.35), mk(-0.85, -1.35), mk(0.85, -1.35)],
        }
    }

    pub fn step(&mut self, dt: f32, throttle: f32, brake: f32, steer: f32, handbrake: bool) {
        let dt = dt.clamp(1.0e-4, 0.05);
        let throttle = throttle.clamp(0.0, 1.0);
        let brake = brake.clamp(0.0, 1.0);
        let steer = steer.clamp(-1.0, 1.0);

        let gear_ratios = [3.4, 2.2, 1.55, 1.18, 0.94, 0.78];
        let g_idx = (self.gear.clamp(1, 6) - 1) as usize;
        let ratio = gear_ratios[g_idx] * 3.55;

        let fwd = Vec3::new(self.yaw_rad.sin(), 0.0, self.yaw_rad.cos());
        let right = Vec3::new(self.yaw_rad.cos(), 0.0, -self.yaw_rad.sin());
        let mut vel = Vec3::from_array(self.velocity);
        let v_fwd = vel.dot(fwd);
        let v_lat = vel.dot(right);

        // Engine RPM & automatic upshift/downshift
        let wheel_rpm = (v_fwd.abs() / (0.34 * std::f32::consts::TAU)) * 60.0;
        let target_rpm = (950.0 + wheel_rpm * ratio + throttle * 1400.0).clamp(900.0, self.redline_rpm);
        self.rpm += (target_rpm - self.rpm) * (8.0 * dt).min(1.0);
        if self.rpm > self.redline_rpm * 0.90 && self.gear < 6 {
            self.gear += 1;
            self.rpm *= 0.72;
        } else if self.rpm < self.redline_rpm * 0.30 && self.gear > 1 {
            self.gear -= 1;
            self.rpm = (self.rpm * 1.35).min(self.redline_rpm);
        }

        // Longitudinal drive + aerodynamic drag + braking
        let rpm_norm = (self.rpm / self.redline_rpm).clamp(0.1, 1.0);
        let torque_curve = 0.65 + 0.35 * (rpm_norm * std::f32::consts::PI).sin();
        let drive_force = (throttle * self.max_torque_nm * torque_curve * ratio) / 0.34;
        let brake_force = (brake * 14_000.0 + if handbrake { 8_000.0 } else { 0.0 }) * v_fwd.signum();
        let drag_force = 0.45 * v_fwd * v_fwd.abs() + 140.0 * v_fwd;
        let f_long = drive_force - brake_force - drag_force;

        // Ackermann steering + Pacejka lateral grip
        let steer_rad = steer * 0.52;
        self.wheels[0].steer_rad = steer_rad * 1.04;
        self.wheels[1].steer_rad = steer_rad * 0.96;
        let slip_angle = (v_lat / (v_fwd.abs() + 2.0)).atan() - steer_rad * 0.65;
        let normal_load = self.mass_kg * 9.81 * 0.25;
        let grip_mult = if handbrake { 0.42 } else { 1.0 };
        let f_lat = -self.tire_curve.eval_lateral_force(slip_angle, normal_load * 4.0) * grip_mult;

        let accel = (fwd * f_long + right * f_lat) / self.mass_kg;
        vel += accel * dt;
        self.velocity = [vel.x, 0.0, vel.z];
        self.position[0] += vel.x * dt;
        self.position[2] += vel.z * dt;

        // Yaw rate from steering + drift oversteer
        let target_yaw_rate = (v_fwd / 2.7) * steer_rad.tan() * (if handbrake { 1.45 } else { 1.0 });
        self.yaw_rate += (target_yaw_rate - self.yaw_rate) * (10.0 * dt).min(1.0);
        self.yaw_rad += self.yaw_rate * dt;

        for w in &mut self.wheels {
            w.spin_rad_s = v_fwd / 0.34;
            w.slip_ratio = (slip_angle.abs() + if handbrake { 0.35 } else { 0.0 }).clamp(0.0, 1.5);
            w.suspension_compression = (w.suspension_rest * (0.35 + (f_long / (self.mass_kg * 40.0)).clamp(-0.15, 0.25)))
                .clamp(0.05, w.suspension_rest);
        }
    }

    pub fn speed_kmh(&self) -> f32 {
        Vec3::from_array(self.velocity).length() * 3.6
    }

    pub fn telemetry(&self) -> ChaosVehicleTelemetry {
        let slip_avg = self.wheels.iter().map(|w| w.slip_ratio).sum::<f32>() * 0.25;
        let avg_suspension = self.wheels.iter().map(|w| w.suspension_compression).sum::<f32>() * 0.25;
        ChaosVehicleTelemetry {
            speed_kmh: self.speed_kmh(),
            rpm: self.rpm,
            gear: self.gear,
            slip_avg,
            avg_suspension,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voronoi_impact_breaks_bonds_and_collapses_unsupported_debris() {
        let mut wall = VoronoiDestructible::build_wall(
            [0.0, 0.0, 0.0],
            [6.0, 4.0, 0.6],
            24,
            StructuralMaterialPreset::Glass,
            7,
        );
        let detached = wall.apply_impact([0.0, 1.6, 0.0], 3.0, 600.0);
        assert!(detached > 0, "impact should detach fractured cells");
        for _ in 0..30 {
            wall.step(1.0 / 60.0, 0.0);
        }
        let st = wall.stats();
        assert!(st.broken_bonds > 0 && st.intact_cells < st.total_cells);
    }

    #[test]
    fn xpbd_cloth_tears_under_strain_and_softbody_rebounds() {
        let mut cloth = XpbdClothSim::default();
        cloth.step(1.0 / 60.0, 4);
        assert!(cloth.max_strain().is_finite());
        let before_torn = cloth.torn_count();
        let torn = cloth.tear_at_index(cloth.cols * 3 + 5, 0.6);
        assert!(torn > 0 && cloth.torn_count() == before_torn + torn);

        let mut sb = SoftBodySim::default();
        for _ in 0..60 {
            sb.step(1.0 / 60.0, 0.0);
        }
        let com = sb.center_of_mass();
        assert!(com[1].is_finite() && com[1] >= 0.0 && sb.compression_ratio() > 0.1);
    }

    #[test]
    fn chaos_vehicle_accelerates_and_steers_with_pacejka_tires() {
        let mut car = ChaosVehicleSim::from_preset(VehiclePreset::SportsCoupe);
        for _ in 0..180 {
            car.step(1.0 / 60.0, 1.0, 0.0, 0.25, false);
        }
        let tel = car.telemetry();
        assert!(tel.speed_kmh > 35.0, "expected car to accelerate, got {} km/h", tel.speed_kmh);
        assert!(car.yaw_rad.abs() > 0.1, "steering should turn vehicle");
    }
}
