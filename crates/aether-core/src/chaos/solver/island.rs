//! Islands (union-find over touching contacts) and per-island sleeping.
//!
//! Islands are rebuilt every step over the awake set only; when every body of an island has
//! been slow for `time_to_sleep`, the whole island goes to sleep and is remembered as a
//! member list so that a touch on any member wakes all of them together.

use super::body::{Bodies, BodyKind, NONE};

#[derive(Default)]
pub struct UnionFind {
    parent: Vec<u32>,
}

impl UnionFind {
    pub fn reset(&mut self, n: usize) {
        self.parent.clear();
        self.parent.extend(0..n as u32);
    }

    #[inline]
    pub fn find(&mut self, mut x: u32) -> u32 {
        while self.parent[x as usize] != x {
            let p = self.parent[x as usize];
            self.parent[x as usize] = self.parent[p as usize];
            x = p;
        }
        x
    }

    /// Union by smaller root index so the representative is deterministic.
    #[inline]
    pub fn union(&mut self, a: u32, b: u32) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
            self.parent[hi as usize] = lo;
        }
    }
}

/// Sleeping islands: member lists indexed by island id.
#[derive(Default)]
pub struct SleepIslands {
    members: Vec<Vec<u32>>,
    free: Vec<u32>,
    pub live: usize,
}

impl SleepIslands {
    pub fn create(&mut self, members: &[u32]) -> u32 {
        let id = if let Some(id) = self.free.pop() {
            id
        } else {
            self.members.push(Vec::new());
            (self.members.len() - 1) as u32
        };
        let m = &mut self.members[id as usize];
        m.clear();
        m.extend_from_slice(members);
        self.live += 1;
        id
    }

    /// Wake every live member of island `id` (appended to the awake list in member order).
    pub fn wake(&mut self, id: u32, bodies: &mut Bodies) {
        if id as usize >= self.members.len() {
            return;
        }
        let members = std::mem::take(&mut self.members[id as usize]);
        for &i in &members {
            let i = i as usize;
            if bodies.alive[i] && bodies.sleep_island[i] == id {
                bodies.sleep_island[i] = NONE;
                bodies.sleep_time[i] = 0.0;
                if bodies.kind[i] == BodyKind::Dynamic {
                    bodies.push_awake(i);
                }
            }
        }
        let mut members = members;
        members.clear();
        self.members[id as usize] = members;
        self.free.push(id);
        self.live -= 1;
    }
}

/// Wake body `i` (and its island if it sleeps in one).
pub fn wake_body(i: usize, bodies: &mut Bodies, islands: &mut SleepIslands) {
    if !bodies.alive[i] || bodies.kind[i] != BodyKind::Dynamic || bodies.is_awake(i) {
        if bodies.alive[i] {
            bodies.sleep_time[i] = 0.0;
        }
        return;
    }
    let id = bodies.sleep_island[i];
    if id != NONE {
        islands.wake(id, bodies);
    } else {
        bodies.sleep_time[i] = 0.0;
        bodies.push_awake(i);
    }
}
