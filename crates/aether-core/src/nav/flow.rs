//! Dijkstra integration field — TS `FlowField` port.

use super::grid::{GridNav, NavPoint};

#[derive(Clone, Debug)]
pub struct FlowField {
    pub size: usize,
    cost: Vec<f32>,
    dir_x: Vec<f32>,
    dir_z: Vec<f32>,
    pub goal: Option<NavPoint>,
}

impl FlowField {
    pub fn new(nav: &GridNav) -> Self {
        let n = nav.size * nav.size;
        Self {
            size: nav.size,
            cost: vec![f32::INFINITY; n],
            dir_x: vec![0.0; n],
            dir_z: vec![0.0; n],
            goal: None,
        }
    }

    pub fn resize_to(&mut self, nav: &GridNav) {
        if self.size != nav.size {
            let n = nav.size * nav.size;
            self.size = nav.size;
            self.cost = vec![f32::INFINITY; n];
            self.dir_x = vec![0.0; n];
            self.dir_z = vec![0.0; n];
        }
    }

    pub fn build(&mut self, nav: &GridNav, goal: NavPoint) -> bool {
        self.resize_to(nav);
        self.goal = Some(goal);
        let (cx, cz) = nav.world_to_cell(goal.x, goal.z);
        let goal_idx = cz * self.size + cx;
        self.cost.fill(f32::INFINITY);
        self.dir_x.fill(0.0);
        self.dir_z.fill(0.0);
        if nav.is_blocked_index(goal_idx) {
            return false;
        }

        self.cost[goal_idx] = 0.0;
        let mut open = vec![goal_idx];
        let neigh: [(i32, i32); 8] = [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
        ];

        while !open.is_empty() {
            let mut bi = 0usize;
            for i in 1..open.len() {
                if self.cost[open[i]] < self.cost[open[bi]] {
                    bi = i;
                }
            }
            let cur = open.remove(bi);
            let x = (cur % self.size) as i32;
            let z = (cur / self.size) as i32;
            for &(dx, dz) in &neigh {
                let nx = x + dx;
                let nz = z + dz;
                if nx < 0 || nz < 0 || nx as usize >= self.size || nz as usize >= self.size {
                    continue;
                }
                let ni = nz as usize * self.size + nx as usize;
                if nav.is_blocked_index(ni) {
                    continue;
                }
                let step = (dx as f32).hypot(dz as f32);
                let tent = self.cost[cur] + step;
                if tent >= self.cost[ni] {
                    continue;
                }
                self.cost[ni] = tent;
                open.push(ni);
            }
        }

        for z in 0..self.size {
            for x in 0..self.size {
                let i = z * self.size + x;
                if !self.cost[i].is_finite() {
                    continue;
                }
                let mut best = self.cost[i];
                let mut bdx = 0i32;
                let mut bdz = 0i32;
                for &(dx, dz) in &neigh {
                    let nx = x as i32 + dx;
                    let nz = z as i32 + dz;
                    if nx < 0 || nz < 0 || nx as usize >= self.size || nz as usize >= self.size {
                        continue;
                    }
                    let ni = nz as usize * self.size + nx as usize;
                    let c = self.cost[ni];
                    if c < best {
                        best = c;
                        bdx = dx;
                        bdz = dz;
                    }
                }
                let len = (bdx as f32).hypot(bdz as f32).max(1.0);
                self.dir_x[i] = bdx as f32 / len;
                self.dir_z[i] = bdz as f32 / len;
            }
        }
        true
    }

    pub fn sample(&self, nav: &GridNav, x: f32, z: f32) -> Option<(f32, f32, f32)> {
        let (cx, cz) = nav.world_to_cell(x, z);
        let i = cz * self.size + cx;
        let c = self.cost[i];
        if !c.is_finite() {
            return None;
        }
        Some((self.dir_x[i], self.dir_z[i], c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nav::GridNav;

    #[test]
    fn builds_toward_goal() {
        let nav = GridNav::new(16, 1.0);
        let mut flow = FlowField::new(&nav);
        assert!(flow.build(&nav, NavPoint::new(0.0, 0.0)));
        let s = flow.sample(&nav, 3.0, 0.0).expect("sample");
        assert!(s.2.is_finite());
    }
}
