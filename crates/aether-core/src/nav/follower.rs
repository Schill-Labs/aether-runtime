//! Path follower jobs — TS `PathFollower` port (entity id + XZ positions).

use super::grid::NavPoint;
use std::collections::HashMap;

#[derive(Clone, Debug)]
struct Follow {
    path: Vec<NavPoint>,
    index: usize,
    speed: f32,
}

#[derive(Clone, Debug, Default)]
pub struct PathFollower {
    jobs: HashMap<i32, Follow>,
}

impl PathFollower {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn follow(&mut self, entity_id: i32, path: Vec<NavPoint>, speed: f32) {
        if path.is_empty() {
            return;
        }
        self.jobs.insert(
            entity_id,
            Follow {
                path,
                index: 0,
                speed,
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
                continue;
            };
            let dx = target.x - pos.0;
            let dz = target.z - pos.1;
            let dist = dx.hypot(dz);
            if dist < 0.15 {
                job.index += 1;
                if job.index >= job.path.len() {
                    self.jobs.remove(&id);
                }
                continue;
            }
            let step = dist.min(job.speed * dt);
            let nx = pos.0 + (dx / dist) * step;
            let nz = pos.1 + (dz / dist) * step;
            let yaw = dx.atan2(dz);
            out.push((id, nx, nz, yaw));
        }
        out
    }
}
