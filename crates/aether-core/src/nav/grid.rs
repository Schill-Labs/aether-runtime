//! Uniform grid A* on XZ — TS `GridNav` port (not Recast).

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NavPoint {
    pub x: f32,
    pub z: f32,
}

impl NavPoint {
    pub fn new(x: f32, z: f32) -> Self {
        Self { x, z }
    }
}

const NEIGHBORS: [(i32, i32); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
];

#[derive(Clone, Debug)]
pub struct GridNav {
    pub size: usize,
    pub cell: f32,
    blocked: Vec<u8>,
}

impl Default for GridNav {
    fn default() -> Self {
        Self::new(64, 1.0)
    }
}

impl GridNav {
    pub fn new(size: usize, cell: f32) -> Self {
        Self {
            size,
            cell,
            blocked: vec![0; size * size],
        }
    }

    pub fn clear(&mut self) {
        self.blocked.fill(0);
    }

    pub fn is_blocked_cell(&self, cx: i32, cz: i32) -> bool {
        if cx < 0 || cz < 0 || cx as usize >= self.size || cz as usize >= self.size {
            return true;
        }
        self.blocked[cz as usize * self.size + cx as usize] == 1
    }

    pub fn is_blocked_index(&self, i: usize) -> bool {
        self.blocked.get(i).copied().unwrap_or(1) == 1
    }

    pub fn world_to_cell(&self, x: f32, z: f32) -> (usize, usize) {
        let half = (self.size as f32 * self.cell) / 2.0;
        let cx = ((x + half) / self.cell).floor() as i32;
        let cz = ((z + half) / self.cell).floor() as i32;
        (
            cx.clamp(0, self.size as i32 - 1) as usize,
            cz.clamp(0, self.size as i32 - 1) as usize,
        )
    }

    pub fn cell_to_world(&self, cx: usize, cz: usize) -> NavPoint {
        let half = (self.size as f32 * self.cell) / 2.0;
        NavPoint {
            x: -half + (cx as f32 + 0.5) * self.cell,
            z: -half + (cz as f32 + 0.5) * self.cell,
        }
    }

    pub fn block_world(&mut self, x: f32, z: f32, radius: f32) {
        let r = (radius / self.cell).ceil() as i32;
        let (cx, cz) = self.world_to_cell(x, z);
        for dz in -r..=r {
            for dx in -r..=r {
                let x2 = cx as i32 + dx;
                let z2 = cz as i32 + dz;
                if x2 < 0 || z2 < 0 || x2 as usize >= self.size || z2 as usize >= self.size {
                    continue;
                }
                self.blocked[z2 as usize * self.size + x2 as usize] = 1;
            }
        }
    }

    pub fn path(&self, from: NavPoint, to: NavPoint, max_steps: u32) -> Option<Vec<NavPoint>> {
        let (acx, acz) = self.world_to_cell(from.x, from.z);
        let (bcx, bcz) = self.world_to_cell(to.x, to.z);
        let start = acz * self.size + acx;
        let goal = bcz * self.size + bcx;
        if self.blocked[goal] == 1 {
            return None;
        }

        let n = self.size * self.size;
        let mut open = vec![start];
        let mut came = vec![-1i32; n];
        let mut g_score = vec![f32::INFINITY; n];
        let mut f_score = vec![f32::INFINITY; n];
        g_score[start] = 0.0;
        f_score[start] = heuristic(acx as i32, acz as i32, bcx as i32, bcz as i32);

        let mut steps = 0u32;
        while !open.is_empty() && steps < max_steps {
            steps += 1;
            let mut bi = 0usize;
            for i in 1..open.len() {
                if f_score[open[i]] < f_score[open[bi]] {
                    bi = i;
                }
            }
            let current = open.remove(bi);
            if current == goal {
                let raw = reconstruct(&came, current, self);
                return Some(self.smooth(&raw));
            }

            let cx = (current % self.size) as i32;
            let cz = (current / self.size) as i32;
            for &(dx, dz) in &NEIGHBORS {
                let nx = cx + dx;
                let nz = cz + dz;
                if nx < 0 || nz < 0 || nx as usize >= self.size || nz as usize >= self.size {
                    continue;
                }
                let ni = nz as usize * self.size + nx as usize;
                if self.blocked[ni] == 1 {
                    continue;
                }
                let tent = g_score[current] + hypot(dx as f32, dz as f32);
                if tent >= g_score[ni] {
                    continue;
                }
                came[ni] = current as i32;
                g_score[ni] = tent;
                f_score[ni] = tent + heuristic(nx, nz, bcx as i32, bcz as i32);
                if !open.contains(&ni) {
                    open.push(ni);
                }
            }
        }
        None
    }

    pub fn smooth(&self, path: &[NavPoint]) -> Vec<NavPoint> {
        if path.len() <= 2 {
            return path.to_vec();
        }
        let mut out = vec![path[0]];
        let mut i = 0;
        while i < path.len() - 1 {
            let mut furthest = i + 1;
            for j in (i + 2)..path.len() {
                if self.line_clear(path[i], path[j]) {
                    furthest = j;
                } else {
                    break;
                }
            }
            out.push(path[furthest]);
            i = furthest;
        }
        out
    }

    pub fn line_clear(&self, a: NavPoint, b: NavPoint) -> bool {
        let steps = ((hypot(b.x - a.x, b.z - a.z) / (self.cell * 0.5)).ceil() as usize).max(2);
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            let x = a.x + (b.x - a.x) * t;
            let z = a.z + (b.z - a.z) * t;
            let (cx, cz) = self.world_to_cell(x, z);
            if self.blocked[cz * self.size + cx] == 1 {
                return false;
            }
        }
        true
    }
}

fn hypot(a: f32, b: f32) -> f32 {
    (a * a + b * b).sqrt()
}

fn heuristic(ax: i32, ay: i32, bx: i32, by: i32) -> f32 {
    hypot((ax - bx) as f32, (ay - by) as f32)
}

fn reconstruct(came: &[i32], mut current: usize, nav: &GridNav) -> Vec<NavPoint> {
    let mut cells = vec![current];
    while came[current] >= 0 {
        current = came[current] as usize;
        cells.push(current);
    }
    cells.reverse();
    cells
        .into_iter()
        .map(|i| nav.cell_to_world(i % nav.size, i / nav.size))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_grid_paths() {
        let nav = GridNav::new(32, 1.0);
        let path = nav
            .path(NavPoint::new(-5.0, -5.0), NavPoint::new(5.0, 5.0), 4000)
            .expect("path");
        assert!(path.len() >= 2);
    }

    #[test]
    fn blocked_goal_fails() {
        let mut nav = GridNav::new(16, 1.0);
        nav.block_world(4.0, 4.0, 2.0);
        assert!(nav
            .path(NavPoint::new(-4.0, -4.0), NavPoint::new(4.0, 4.0), 4000)
            .is_none());
    }
}
