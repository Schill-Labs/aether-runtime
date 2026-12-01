//! Local net foundation — lockstep, delta replica, predict/interp.
//! No sockets / BroadcastChannel; in-process only (honest foundation, not production netcode).

use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

#[derive(Debug, Clone)]
pub struct EntityPose {
    pub id: i32,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[derive(Debug, Clone)]
#[allow(dead_code)] // retained for lockstep audit parity with TS ledger
struct LockstepInput {
    tick: u32,
    peer: String,
    actions: Value,
}

#[derive(Debug)]
pub struct Lockstep {
    pub peer_id: String,
    pub tick: u32,
    inputs: BTreeMap<u32, Vec<LockstepInput>>,
    checksums: BTreeMap<u32, u32>,
}

impl Default for Lockstep {
    fn default() -> Self {
        Self::new("peer-native")
    }
}

impl Lockstep {
    pub fn new(peer_id: impl Into<String>) -> Self {
        Self {
            peer_id: peer_id.into(),
            tick: 0,
            inputs: BTreeMap::new(),
            checksums: BTreeMap::new(),
        }
    }

    pub fn submit(&mut self, actions: Value, tick: Option<u32>) -> (u32, String) {
        let tick = tick.unwrap_or(self.tick);
        let input = LockstepInput {
            tick,
            peer: self.peer_id.clone(),
            actions,
        };
        self.inputs.entry(tick).or_default().push(input);
        (tick, self.peer_id.clone())
    }

    /// FNV-1a over a world fingerprint string (TS Lockstep.commitChecksum parity).
    pub fn commit_checksum(&mut self, tick: u32, fingerprint: &str) -> u32 {
        let mut h: u32 = 2166136261;
        for b in fingerprint.bytes() {
            h ^= u32::from(b);
            h = h.wrapping_mul(16777619);
        }
        self.checksums.insert(tick, h);
        h
    }

    pub fn advance(&mut self) -> u32 {
        self.tick = self.tick.saturating_add(1);
        let keep = self.tick.saturating_sub(120);
        self.inputs.retain(|t, _| *t >= keep);
        self.checksums.retain(|t, _| *t >= keep);
        self.tick
    }

    pub fn snapshot(&self) -> Value {
        let last = self
            .tick
            .checked_sub(1)
            .and_then(|t| self.checksums.get(&t).copied());
        json!({
            "peerId": self.peer_id,
            "tick": self.tick,
            "buffered_ticks": self.inputs.len(),
            "last_checksum": last,
        })
    }
}

#[derive(Debug, Default)]
pub struct DeltaCodec {
    seq: u32,
    last: HashMap<i32, EntityPose>,
}

impl DeltaCodec {
    pub fn encode(&mut self, t: f32, entities: &[EntityPose], eps: f32) -> Value {
        self.seq = self.seq.saturating_add(1);
        let mut seen = HashSet::new();
        let mut upserts = Vec::new();
        for e in entities {
            seen.insert(e.id);
            let changed = match self.last.get(&e.id) {
                None => true,
                Some(prev) => {
                    (prev.x - e.x).abs() > eps
                        || (prev.y - e.y).abs() > eps
                        || (prev.z - e.z).abs() > eps
                        || prev.name != e.name
                }
            };
            if changed {
                upserts.push(e.clone());
                self.last.insert(e.id, e.clone());
            }
        }
        let mut removes = Vec::new();
        let stale: Vec<i32> = self
            .last
            .keys()
            .copied()
            .filter(|id| !seen.contains(id))
            .collect();
        for id in stale {
            removes.push(id);
            self.last.remove(&id);
        }
        json!({
            "seq": self.seq,
            "t": t,
            "baselined": self.seq == 1,
            "upserts": upserts.iter().map(pose_json).collect::<Vec<_>>(),
            "removes": removes,
        })
    }
}

fn pose_json(e: &EntityPose) -> Value {
    json!({ "id": e.id, "name": e.name, "x": e.x, "y": e.y, "z": e.z })
}

/// Distance interest filter (TS Interest.filterInterest parity).
pub fn filter_interest(
    entities: &[EntityPose],
    focus: (f32, f32, f32),
    radius: f32,
    max: usize,
) -> Vec<EntityPose> {
    let r2 = radius * radius;
    let (fx, fy, fz) = focus;
    let mut rows: Vec<(f32, &EntityPose)> = entities
        .iter()
        .filter_map(|e| {
            let dx = e.x - fx;
            let dy = e.y - fy;
            let dz = e.z - fz;
            let d2 = dx * dx + dy * dy + dz * dz;
            (d2 <= r2).then_some((d2, e))
        })
        .collect();
    rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    rows.into_iter()
        .take(max)
        .map(|(_, e)| e.clone())
        .collect()
}

#[derive(Debug, Clone)]
struct PoseSample {
    t: f32,
    x: f32,
    y: f32,
    z: f32,
}

#[derive(Debug)]
pub struct InterpBuffer {
    samples: VecDeque<PoseSample>,
    max: usize,
    delay: f32,
}

impl InterpBuffer {
    pub fn new(max: usize, delay: f32) -> Self {
        Self {
            samples: VecDeque::new(),
            max,
            delay,
        }
    }

    pub fn push(&mut self, t: f32, x: f32, y: f32, z: f32) {
        self.samples.push_back(PoseSample { t, x, y, z });
        while self.samples.len() > self.max {
            self.samples.pop_front();
        }
    }

    pub fn sample(&self, now: f32) -> Option<Value> {
        if self.samples.is_empty() {
            return None;
        }
        let target = now - self.delay;
        if self.samples.len() == 1 {
            let s = &self.samples[0];
            return Some(json!({ "t": s.t, "x": s.x, "y": s.y, "z": s.z }));
        }
        let mut a = self.samples[0].clone();
        let mut b = self.samples[self.samples.len() - 1].clone();
        for i in 0..self.samples.len() - 1 {
            let s0 = &self.samples[i];
            let s1 = &self.samples[i + 1];
            if s0.t <= target && s1.t >= target {
                a = s0.clone();
                b = s1.clone();
                break;
            }
            if s1.t < target {
                a = s1.clone();
                b = s1.clone();
            }
        }
        let dt = b.t - a.t;
        let u = if dt > 1e-6 { (target - a.t) / dt } else { 0.0 };
        let t = u.clamp(0.0, 1.0);
        Some(json!({
            "t": target,
            "x": a.x + (b.x - a.x) * t,
            "y": a.y + (b.y - a.y) * t,
            "z": a.z + (b.z - a.z) * t,
        }))
    }

    pub fn snapshot(&self) -> Value {
        json!({ "samples": self.samples.len(), "delay": self.delay })
    }
}

#[derive(Debug, Clone)]
struct PredPose {
    x: f32,
    y: f32,
    z: f32,
    vx: f32,
    vy: f32,
    vz: f32,
    t: f32,
}

#[derive(Debug, Default)]
pub struct PredictionClock {
    poses: HashMap<i32, PredPose>,
}

impl PredictionClock {
    pub fn correct(&mut self, id: i32, x: f32, y: f32, z: f32, t: f32) {
        if let Some(prev) = self.poses.get(&id) {
            if t > prev.t {
                let dt = (t - prev.t).max(1e-3);
                self.poses.insert(
                    id,
                    PredPose {
                        x,
                        y,
                        z,
                        vx: (x - prev.x) / dt,
                        vy: (y - prev.y) / dt,
                        vz: (z - prev.z) / dt,
                        t,
                    },
                );
                return;
            }
        }
        self.poses.insert(
            id,
            PredPose {
                x,
                y,
                z,
                vx: 0.0,
                vy: 0.0,
                vz: 0.0,
                t,
            },
        );
    }

    pub fn predict(&self, id: i32, now: f32) -> Option<Value> {
        let p = self.poses.get(&id)?;
        let dt = (now - p.t).max(0.0);
        Some(json!({
            "x": p.x + p.vx * dt,
            "y": p.y + p.vy * dt,
            "z": p.z + p.vz * dt,
        }))
    }

    pub fn snapshot(&self) -> Value {
        json!({ "tracked": self.poses.len() })
    }
}

/// In-process replica bus — Track A uses BroadcastChannel; native has no cross-tab transport.
#[derive(Debug, Default)]
pub struct ReplicaBus {
    pub last_delta: Option<Value>,
    pub last_snapshot: Option<Value>,
    pub publish_count: u32,
}

impl ReplicaBus {
    pub fn publish_delta(&mut self, ev: Value) {
        self.publish_count = self.publish_count.saturating_add(1);
        self.last_delta = Some(ev);
    }

    pub fn publish_snapshot(&mut self, ev: Value) {
        self.publish_count = self.publish_count.saturating_add(1);
        self.last_snapshot = Some(ev);
    }
}

/// Aggregate net state owned by ToolRuntime.
#[derive(Debug)]
pub struct NetState {
    pub lockstep: Lockstep,
    pub delta: DeltaCodec,
    pub prediction: PredictionClock,
    pub interp: HashMap<i32, InterpBuffer>,
    pub replica: ReplicaBus,
    /// Focus for interest filter until `set_camera` lands on native.
    pub focus: (f32, f32, f32),
}

impl Default for NetState {
    fn default() -> Self {
        Self {
            lockstep: Lockstep::default(),
            delta: DeltaCodec::default(),
            prediction: PredictionClock::default(),
            interp: HashMap::new(),
            replica: ReplicaBus::default(),
            focus: (0.0, 0.0, 0.0),
        }
    }
}

impl NetState {
    pub fn interp_push(&mut self, id: i32, x: f32, y: f32, z: f32, t: f32) {
        self.interp
            .entry(id)
            .or_insert_with(|| InterpBuffer::new(32, 0.1))
            .push(t, x, y, z);
    }
}
