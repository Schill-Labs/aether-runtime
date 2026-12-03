//! Schema-min observe digests + delta track (TS ObserveDigest parity).

use serde_json::{json, Value};
use std::collections::HashMap;

const EPS: f32 = 0.001;

#[derive(Debug, Clone)]
struct Pose {
    name: String,
    x: f32,
    z: f32,
}

/// Tracks last digest rows for delta observe.
#[derive(Debug, Default)]
pub struct ObserveDeltaTrack {
    seq: u32,
    last: HashMap<i32, Pose>,
}

pub type ObserveRow = (i32, String, f32, f32);
pub type ObserveDelta = (u32, Vec<ObserveRow>, Vec<i32>);

impl ObserveDeltaTrack {
    pub fn baseline(&mut self, rows: &[(i32, String, f32, f32)]) -> u32 {
        self.seq = 1;
        self.last.clear();
        for (id, name, x, z) in rows {
            self.last.insert(
                *id,
                Pose {
                    name: name.clone(),
                    x: *x,
                    z: *z,
                },
            );
        }
        self.seq
    }

    pub fn encode(
        &mut self,
        rows: &[ObserveRow],
    ) -> ObserveDelta {
        self.seq = self.seq.saturating_add(1);
        let mut seen = std::collections::HashSet::new();
        let mut upserts = Vec::new();
        for row in rows {
            let (id, name, x, z) = row;
            seen.insert(*id);
            let changed = match self.last.get(id) {
                None => true,
                Some(prev) => {
                    prev.name != *name || (prev.x - x).abs() > EPS || (prev.z - z).abs() > EPS
                }
            };
            if changed {
                upserts.push(row.clone());
                self.last.insert(
                    *id,
                    Pose {
                        name: name.clone(),
                        x: *x,
                        z: *z,
                    },
                );
            }
        }
        let removes: Vec<i32> = self
            .last
            .keys()
            .copied()
            .filter(|id| !seen.contains(id))
            .collect();
        for id in &removes {
            self.last.remove(id);
        }
        (self.seq, upserts, removes)
    }
}

pub fn pack_digest(
    t: f32,
    fps: f32,
    n: usize,
    scene: &str,
    mood: &str,
    hash: &str,
    rows: &[(i32, String, f32, f32)],
) -> Value {
    let e: Vec<Value> = rows
        .iter()
        .map(|(id, name, x, z)| json!([id, name, x, z]))
        .collect();
    json!({
        "v": 1,
        "t": t,
        "f": fps,
        "n": n,
        "s": scene,
        "m": mood,
        "h": hash,
        "e": e,
    })
}

pub fn pack_delta(
    seq: u32,
    t: f32,
    n: usize,
    hash: &str,
    upserts: &[(i32, String, f32, f32)],
    removes: &[i32],
) -> Value {
    let u: Vec<Value> = upserts
        .iter()
        .map(|(id, name, x, z)| json!([id, name, x, z]))
        .collect();
    json!({
        "v": 1,
        "d": seq,
        "t": t,
        "n": n,
        "h": hash,
        "u": u,
        "r": removes,
    })
}
