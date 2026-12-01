//! Path follower jobs — TS `PathFollower` port with arrive/stuck contracts.

use super::grid::NavPoint;
use std::collections::HashMap;

#[derive(Clone, Debug)]
struct Follow {
    path: Vec<NavPoint>,
    index: usize,
    speed: f32,
    idle: u32,
    last_x: f32,
    last_z: f32,
}

#[derive(Clone, Debug, Default)]
pub struct PathFollower {
    jobs: HashMap<i32, Follow>,
    arrived_total: u32,
    stuck_total: u32,
}

impl PathFollower {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn follow(&mut self, entity_id: i32, path: Vec<NavPoint>, speed: f32) {
        if path.is_empty() {
            return;
        }
        let start = path[0];
        self.jobs.insert(
            entity_id,
            Follow {
                path,
                index: 0,
                speed,
                idle: 0,
                last_x: start.x,
                last_z: start.z,
            },
        );
    }

    pub fn clear(&mut self, entity_id: Option<i32>) {
        match entity_id {
            Some(id) => {
                self.jobs.remove(&id);
            }
            None => self.jobs.clear(),
        }
    }

    pub fn active(&self) -> usize {
        self.jobs.len()
    }

    pub fn following(&self, entity_id: i32) -> bool {
        self.jobs.contains_key(&entity_id)
    }

    pub fn contract(&self) -> (usize, u32, u32, f64) {
        let done = self.arrived_total + self.stuck_total;
        let rate = if done == 0 {
            1.0
        } else {
            self.arrived_total as f64 / done as f64
        };
        (self.jobs.len(), self.arrived_total, self.stuck_total, rate)
    }

    /// Advance followers; returns (id, x, z, yaw) updates for the host world.
    pub fn tick(
        &mut self,
        dt: f32,
        positions: &HashMap<i32, (f32, f32)>,
    ) -> Vec<(i32, f32, f32, f32)> {
        let mut out = Vec::new();
        let ids: Vec<i32> = self.jobs.keys().copied().collect();
        for id in ids {
            let Some(pos) = positions.get(&id).copied() else {
                self.jobs.remove(&id);
                continue;
            };
            let Some(job) = self.jobs.get_mut(&id) else {
                continue;
            };
            let Some(target) = job.path.get(job.index).copied() else {
                self.jobs.remove(&id);
                self.arrived_total += 1;
                continue;
            };
            let dx = target.x - pos.0;
            let dz = target.z - pos.1;
            let dist = dx.hypot(dz);
            if dist < 0.15 {
                job.index += 1;
                job.idle = 0;
                if job.index >= job.path.len() {
                    self.jobs.remove(&id);
                    self.arrived_total += 1;
                }
                continue;
            }
            let step = dist.min(job.speed * dt);
            let nx = pos.0 + (dx / dist) * step;
            let nz = pos.1 + (dz / dist) * step;
            let yaw = dx.atan2(dz);
            let moved = (nx - job.last_x).hypot(nz - job.last_z);
            job.last_x = nx;
            job.last_z = nz;
            if moved < 1e-4 {
                job.idle += 1;
            } else {
                job.idle = 0;
            }
            if job.idle > 45 {
                self.jobs.remove(&id);
                self.stuck_total += 1;
                continue;
            }
            out.push((id, nx, nz, yaw));
        }
        out
    }
}
