//! Dense SoA body store — Rust port of TS `SoaStore` hot path.

pub mod nav;

use glam::Vec3;

pub use nav::{FlowField, GridNav, NavMesh, NavPoint, PathFollower};

pub const MAX_BODIES: usize = 4096;

#[derive(Clone, Debug)]
pub struct SoaStore {
    alive: Vec<u8>,
    entity_id: Vec<i32>,
    px: Vec<f32>,
    py: Vec<f32>,
    pz: Vec<f32>,
    vx: Vec<f32>,
    vy: Vec<f32>,
    vz: Vec<f32>,
    radius: Vec<f32>,
    inv_mass: Vec<f32>,
    count: usize,
    free: Vec<usize>,
    cell_heads: Vec<i32>,
    cell_next: Vec<i32>,
    cell_stamp: Vec<i32>,
    stamp: i32,
}

impl Default for SoaStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SoaStore {
    pub fn new() -> Self {
        Self {
            alive: vec![0; MAX_BODIES],
            entity_id: vec![0; MAX_BODIES],
            px: vec![0.0; MAX_BODIES],
            py: vec![0.0; MAX_BODIES],
            pz: vec![0.0; MAX_BODIES],
            vx: vec![0.0; MAX_BODIES],
            vy: vec![0.0; MAX_BODIES],
            vz: vec![0.0; MAX_BODIES],
            radius: vec![0.0; MAX_BODIES],
            inv_mass: vec![0.0; MAX_BODIES],
            count: 0,
            free: Vec::new(),
            cell_heads: vec![-1; 4096],
            cell_next: vec![-1; MAX_BODIES],
            cell_stamp: vec![0; 4096],
            stamp: 1,
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn clear(&mut self) {
        self.alive.fill(0);
        self.count = 0;
        self.free.clear();
    }

    pub fn index_of(&self, entity_id: i32) -> Option<usize> {
        (0..self.count).find(|&i| self.alive[i] != 0 && self.entity_id[i] == entity_id)
    }

    pub fn free_entity(&mut self, entity_id: i32) {
        if let Some(i) = self.index_of(entity_id) {
            self.alive[i] = 0;
            self.free.push(i);
        }
    }

    pub fn alloc(
        &mut self,
        entity_id: i32,
        pos: Vec3,
        radius: f32,
        mass: f32,
    ) -> Result<usize, &'static str> {
        let i = self.free.pop().unwrap_or_else(|| {
            let i = self.count;
            self.count += 1;
            i
        });
        if i >= MAX_BODIES {
            return Err("SoaStore full");
        }
        self.alive[i] = 1;
        self.entity_id[i] = entity_id;
        self.px[i] = pos.x;
        self.py[i] = pos.y;
        self.pz[i] = pos.z;
        self.vx[i] = 0.0;
        self.vy[i] = 0.0;
        self.vz[i] = 0.0;
        self.radius[i] = radius;
        self.inv_mass[i] = if mass > 0.0 { 1.0 / mass } else { 0.0 };
        Ok(i)
    }

    pub fn impulse(&mut self, entity_id: i32, ix: f32, iy: f32, iz: f32) -> bool {
        let Some(i) = self.index_of(entity_id) else {
            return false;
        };
        let im = self.inv_mass[i];
        self.vx[i] += ix * im;
        self.vy[i] += iy * im;
        self.vz[i] += iz * im;
        true
    }

    pub fn pos(&self, i: usize) -> Vec3 {
        Vec3::new(self.px[i], self.py[i], self.pz[i])
    }

    /// Visit alive bodies as (entity_id, x, y, z).
    pub fn for_each_alive(&self, mut f: impl FnMut(i32, f32, f32, f32)) {
        for i in 0..self.count {
            if self.alive[i] != 0 {
                f(self.entity_id[i], self.px[i], self.py[i], self.pz[i]);
            }
        }
    }

    pub fn alive_count(&self) -> usize {
        (0..self.count).filter(|&i| self.alive[i] != 0).count()
    }

    /// Gravity + integrate + ground + hashed grid broadphase. Returns contact checks.
    pub fn step(
        &mut self,
        dt: f32,
        gravity: f32,
        bounce: f32,
        damping: f32,
        cell: f32,
    ) -> u32 {
        let n = self.count;
        let inv_cell = 1.0 / cell;
        for i in 0..n {
            if self.alive[i] == 0 || self.inv_mass[i] == 0.0 {
                continue;
            }
            self.vy[i] += gravity * dt;
            self.px[i] += self.vx[i] * dt;
            self.py[i] += self.vy[i] * dt;
            self.pz[i] += self.vz[i] * dt;
            let r = self.radius[i];
            if self.py[i] < r {
                self.py[i] = r;
                if self.vy[i] < 0.0 {
                    self.vy[i] *= -bounce;
                }
                self.vx[i] *= 1.0 - damping;
                self.vz[i] *= 1.0 - damping;
            }
        }

        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.cell_stamp.fill(0);
            self.stamp = 1;
        }
        let stamp = self.stamp;
        for i in 0..n {
            if self.alive[i] == 0 {
                continue;
            }
            let h = hash_cell(
                (self.px[i] * inv_cell).floor() as i32,
                (self.pz[i] * inv_cell).floor() as i32,
            ) & 4095;
            if self.cell_stamp[h as usize] != stamp {
                self.cell_stamp[h as usize] = stamp;
                self.cell_heads[h as usize] = -1;
            }
            self.cell_next[i] = self.cell_heads[h as usize];
            self.cell_heads[h as usize] = i as i32;
        }

        let mut checks = 0u32;
        for i in 0..n {
            if self.alive[i] == 0 {
                continue;
            }
            let cx = (self.px[i] * inv_cell).floor() as i32;
            let cz = (self.pz[i] * inv_cell).floor() as i32;
            for oz in -1..=1 {
                for ox in -1..=1 {
                    let h = hash_cell(cx + ox, cz + oz) & 4095;
                    if self.cell_stamp[h as usize] != stamp {
                        continue;
                    }
                    let mut j = self.cell_heads[h as usize];
                    while j >= 0 {
                        let ju = j as usize;
                        if ju > i && self.alive[ju] != 0 {
                            checks += 1;
                            let dx = self.px[i] - self.px[ju];
                            let dz = self.pz[i] - self.pz[ju];
                            let rr = self.radius[i] + self.radius[ju];
                            if dx * dx + dz * dz < rr * rr {
                                let dy = self.py[i] - self.py[ju];
                                if dy.abs() < rr {
                                    // soft separate on XZ
                                    let sep = (rr - (dx * dx + dz * dz).sqrt().max(1e-4)) * 0.5;
                                    let inv = 1.0 / (dx * dx + dz * dz).sqrt().max(1e-4);
                                    let nx = dx * inv * sep;
                                    let nz = dz * inv * sep;
                                    if self.inv_mass[i] > 0.0 {
                                        self.px[i] += nx;
                                        self.pz[i] += nz;
                                    }
                                    if self.inv_mass[ju] > 0.0 {
                                        self.px[ju] -= nx;
                                        self.pz[ju] -= nz;
                                    }
                                }
                            }
                        }
                        j = self.cell_next[ju];
                    }
                }
            }
        }
        checks
    }
}

#[inline]
fn hash_cell(cx: i32, cz: i32) -> i32 {
    let mut h = (cx.wrapping_mul(73856093)) ^ (cz.wrapping_mul(19349663));
    h = (h ^ (h >> 16)).wrapping_mul(0x45d9f3b);
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alloc_and_step() {
        let mut s = SoaStore::new();
        s.alloc(1, Vec3::new(0.0, 2.0, 0.0), 0.5, 1.0).unwrap();
        s.alloc(2, Vec3::new(1.0, 2.0, 0.0), 0.5, 1.0).unwrap();
        let _ = s.step(1.0 / 60.0, -18.0, 0.35, 0.12, 2.5);
        assert!(s.pos(0).y <= 2.0);
        assert_eq!(s.count(), 2);
    }
}
