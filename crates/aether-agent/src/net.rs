//! Agent-side determinism and replication checks.
//!
//! The game network protocol is ETAS (`aether_core::etas_net`) and nothing else. This module is
//! the agent's tooling around it, in two parts:
//!
//! 1. Command-Authoritative Lockstep (CAL): an in-process checker that fingerprints the agent's
//!    world after each command batch so two agent sessions can prove they replayed the same
//!    commands to the same state (`lockstep_tick`, `net_sync`, `replay_commands`). It is a
//!    determinism tool for agent workflows, not a game transport.
//! 2. [`run_etas_probe`]: pushes the agent's world poses through a real ETAS server and N real
//!    ETAS clients (encrypted handshake, relevancy, interpolation) over the in-memory transport and
//!    reports whether every client converged on the authoritative poses, plus bytes sent.

use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use aether_core::etas_net::{
    EtasClient, EtasClientConfig, EtasServer, EtasServerConfig, EtasTransport, InMemoryNetwork,
    InMemoryTransport,
};
use aether_core::net_crypto::random_bytes_32;
use aether_core::net_replication::ReplEntity;
use glam::Vec3;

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

pub fn pose_json(e: &EntityPose) -> Value {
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

/// Compact wire size of a JSON value (UTF-8). Used for bandwidth benches.
pub fn wire_bytes(v: &Value) -> usize {
    v.to_string().len()
}

/// Pack command-log rows into a CAL batch (tool+args only — no pose flood).
pub fn pack_command_batch(entries: &[Value]) -> Value {
    let rows: Vec<Value> = entries
        .iter()
        .map(|e| {
            json!({
                "seq": e.get("seq").cloned().unwrap_or(Value::Null),
                "tool": e.get("tool").cloned().unwrap_or(Value::Null),
                "args": e.get("args").cloned().unwrap_or_else(|| json!({})),
                "ok": e.get("ok").and_then(|v| v.as_bool()).unwrap_or(false),
            })
        })
        .collect();
    json!({ "kind": "cal_commands", "n": rows.len(), "rows": rows })
}

/// Full pose snapshot bytes for the same interest set (competitor-style baseline).
pub fn snapshot_wire_bytes(entities: &[EntityPose]) -> usize {
    let ents: Vec<Value> = entities.iter().map(pose_json).collect();
    wire_bytes(&json!({ "type": "snapshot", "entities": ents }))
}

/// Compact lockstep fingerprint: scene|count|centi-poses (no toFixed strings).
pub fn compact_fingerprint(scene: &str, count: usize, poses: &[(i32, f32, f32)]) -> String {
    let mut s = String::with_capacity(16 + poses.len() * 18);
    s.push_str(scene);
    s.push('|');
    s.push_str(&count.to_string());
    for &(id, x, z) in poses.iter().take(64) {
        let xi = (x * 100.0).round() as i32;
        let zi = (z * 100.0).round() as i32;
        s.push('|');
        s.push_str(&id.to_string());
        s.push(':');
        s.push_str(&xi.to_string());
        s.push(',');
        s.push_str(&zi.to_string());
    }
    s
}

/// Result of pushing agent-world poses through a real ETAS server and clients.
#[derive(Debug, Clone)]
pub struct EtasProbeReport {
    pub clients: usize,
    pub ticks: u32,
    pub entities: usize,
    /// Entities a client holds a pose for, averaged over clients.
    pub avg_entities_replicated: f64,
    /// Largest distance between an authoritative pose and the pose a client holds for it.
    pub max_error_m: f32,
    pub bytes_down_per_client: f64,
    pub server_tick_us_mean: f64,
}

impl EtasProbeReport {
    pub fn to_json(&self) -> Value {
        json!({
            "protocol": "etas",
            "clients": self.clients,
            "ticks": self.ticks,
            "entities": self.entities,
            "avg_entities_replicated": self.avg_entities_replicated,
            "max_error_m": self.max_error_m,
            "bytes_down_per_client": self.bytes_down_per_client,
            "server_tick_us_mean": self.server_tick_us_mean,
        })
    }
}

/// Replicate `poses` from a real ETAS server to `clients` real ETAS clients and compare what each
/// client ends up with against the authoritative values. Counted ticks only: deterministic.
pub fn run_etas_probe(
    poses: &[EntityPose],
    clients: usize,
    ticks: u32,
) -> Result<EtasProbeReport, String> {
    let clients = clients.clamp(1, 16);
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let st = net.add_endpoint();
    let server_peer = EtasTransport::local_peer_id(&st);
    let mut server = EtasServer::new(st, EtasServerConfig::dedicated(key));
    let mut sessions: Vec<EtasClient<InMemoryTransport>> = (0..clients)
        .map(|i| {
            EtasClient::connect(
                net.add_endpoint(),
                server_peer,
                EtasClientConfig {
                    session_key: key,
                    expected_server_pub: None,
                    player_name: format!("probe{i}"),
                    resume_token: None,
                },
            )
        })
        .collect();
    let mut expected: BTreeMap<u32, Vec3> = BTreeMap::new();
    for p in poses {
        let id = u32::try_from(p.id).unwrap_or(0).max(1);
        let pos = Vec3::new(p.x, p.y, p.z);
        server.world.entities.insert(id, ReplEntity::new(id, 0, pos));
        expected.insert(id, pos);
    }
    for _ in 0..2000 {
        server.pump_network_only();
        for c in &mut sessions {
            c.poll();
        }
        if sessions.iter().all(EtasClient::is_connected) && server.all_clients_idle() {
            break;
        }
    }
    if !sessions.iter().all(EtasClient::is_connected) {
        return Err("ETAS clients did not finish the handshake".to_string());
    }
    let base_tx = server.bandwidth_stats().bytes_tx;
    let mut tick_us = 0.0f64;
    for _ in 0..ticks {
        let t0 = std::time::Instant::now();
        server.tick_once();
        tick_us += t0.elapsed().as_secs_f64() * 1.0e6;
        for c in &mut sessions {
            c.poll();
            c.advance_view(1.0 / 60.0);
        }
    }
    let mut max_error = 0.0f32;
    let mut replicated = 0usize;
    for c in &sessions {
        for (id, want) in &expected {
            if let Some((got, _)) = c.entity_pose(*id) {
                replicated += 1;
                max_error = max_error.max(got.distance(*want));
            }
        }
    }
    let tx = server.bandwidth_stats().bytes_tx - base_tx;
    Ok(EtasProbeReport {
        clients,
        ticks,
        entities: expected.len(),
        avg_entities_replicated: replicated as f64 / clients as f64,
        max_error_m: max_error,
        bytes_down_per_client: tx as f64 / clients as f64,
        server_tick_us_mean: tick_us / f64::from(ticks.max(1)),
    })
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
    /// Last command_log seq acked into a CAL batch (exclusive).
    pub last_cmd_seq: u32,
    /// Last measured CAL sync metrics (for scorecard / observe).
    pub last_sync: Option<Value>,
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
            last_cmd_seq: 0,
            last_sync: None,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_batch_smaller_than_snapshot() {
        let poses: Vec<EntityPose> = (0..64)
            .map(|i| EntityPose {
                id: i,
                name: "orb".into(),
                x: i as f32,
                y: 0.0,
                z: i as f32 * 0.5,
            })
            .collect();
        let cmds: Vec<Value> = (0..8)
            .map(|i| {
                json!({
                    "seq": i + 1,
                    "tool": "set_transform",
                    "args": { "id": i, "x": i },
                    "ok": true,
                })
            })
            .collect();
        let batch = pack_command_batch(&cmds);
        let cmd_bytes = wire_bytes(&batch);
        let snap_bytes = snapshot_wire_bytes(&poses);
        assert!(cmd_bytes < snap_bytes, "cmd={cmd_bytes} snap={snap_bytes}");
    }

    #[test]
    fn etas_probe_replicates_agent_poses_to_every_client() {
        let poses: Vec<EntityPose> = (1..=60)
            .map(|i| EntityPose {
                id: i,
                name: format!("e{i}"),
                x: (i % 10) as f32 * 4.0 - 20.0,
                y: 0.0,
                z: (i / 10) as f32 * 4.0 - 10.0,
            })
            .collect();
        let report = run_etas_probe(&poses, 3, 240).expect("probe");
        assert_eq!(report.clients, 3);
        assert_eq!(report.entities, 60);
        assert!(
            (report.avg_entities_replicated - 60.0).abs() < 1e-9,
            "every client holds every pose: {}",
            report.avg_entities_replicated
        );
        assert!(report.max_error_m < 0.01, "poses match: {}", report.max_error_m);
        assert!(report.bytes_down_per_client > 0.0);
    }
}
