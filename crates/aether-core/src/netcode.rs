//! Authoritative multiplayer netcode (quantized delta compression, client-side prediction &
//! server rollback/replay, lag-compensation history rewind, spatial interest management) and
//! cinematic Sequencer (Catmull-Rom camera rail, transform tracks, weather/audio/event cues).

use crate::net_transport::{
    Channel, PeerStats, TransportError, TransportEvent, UdpMuxTransport, UdpPeerTransport,
    MAX_PAYLOAD_BYTES,
};
use glam::{Quat, Vec3};
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::SocketAddr;

// ============================================================================
// 1. NetSession (Replication, Delta Compression, Prediction/Reconcile, Lag Comp)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReplicatedEntity {
    pub id: u32,
    pub pos: Vec3,
    pub vel: Vec3,
    pub rot_yaw: f32,
    pub health: f32,
}

/// Fixed-point quantized entity delta (millimeter pos, cm/s vel, 1/100 rad yaw, 1/10 HP).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuantizedDelta {
    pub id: u32,
    pub dpos: [i16; 3],
    pub dvel: [i16; 3],
    pub dyaw: i16,
    pub dhealth: i16,
}

impl QuantizedDelta {
    pub fn encode(prev: &ReplicatedEntity, cur: &ReplicatedEntity) -> Self {
        let q = |v: f32, scale: f32| -> i16 {
            (v * scale).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16
        };
        let dp = cur.pos - prev.pos;
        let dv = cur.vel - prev.vel;
        Self {
            id: cur.id,
            dpos: [q(dp.x, 100.0), q(dp.y, 100.0), q(dp.z, 100.0)],
            dvel: [q(dv.x, 100.0), q(dv.y, 100.0), q(dv.z, 100.0)],
            dyaw: q(cur.rot_yaw - prev.rot_yaw, 1000.0),
            dhealth: q(cur.health - prev.health, 10.0),
        }
    }

    pub fn apply(&self, base: &ReplicatedEntity) -> ReplicatedEntity {
        ReplicatedEntity {
            id: self.id,
            pos: base.pos
                + Vec3::new(
                    self.dpos[0] as f32 / 100.0,
                    self.dpos[1] as f32 / 100.0,
                    self.dpos[2] as f32 / 100.0,
                ),
            vel: base.vel
                + Vec3::new(
                    self.dvel[0] as f32 / 100.0,
                    self.dvel[1] as f32 / 100.0,
                    self.dvel[2] as f32 / 100.0,
                ),
            rot_yaw: base.rot_yaw + self.dyaw as f32 / 1000.0,
            health: base.health + self.dhealth as f32 / 10.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClientInput {
    pub tick: u32,
    pub move_x: f32,
    pub move_z: f32,
    pub jump: bool,
}

// ============================================================================
// 1a. Pure-Rust Little-Endian Wire Codec (NetMessage)
// ============================================================================

#[derive(Clone, Debug, PartialEq)]
pub enum NetMessage {
    ClientHello {
        client_nonce: u64,
        requested_entity_id: u32,
    },
    ServerWelcome {
        assigned_entity_id: u32,
        server_tick: u32,
        tick_rate_hz: f32,
    },
    InputCmd {
        input: ClientInput,
        redundant: Vec<ClientInput>,
        last_received_server_tick: u32,
    },
    StateSnapshot {
        server_tick: u32,
        acked_input_tick: u32,
        chunk_idx: u16,
        chunk_count: u16,
        entities: Vec<ReplicatedEntity>,
    },
    DeltaSnapshot {
        server_tick: u32,
        base_tick: u32,
        acked_input_tick: u32,
        deltas: Vec<QuantizedDelta>,
        removed_ids: Vec<u32>,
    },
    EntityDespawn {
        server_tick: u32,
        entity_ids: Vec<u32>,
    },
    ClientAck {
        last_server_tick: u32,
    },
}

struct ByteReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> ByteReader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn read_u8(&mut self) -> Result<u8, &'static str> {
        let b = *self.buf.get(self.pos).ok_or("unexpected EOF")?;
        self.pos += 1;
        Ok(b)
    }

    fn read_u16(&mut self) -> Result<u16, &'static str> {
        let s = self
            .buf
            .get(self.pos..self.pos + 2)
            .ok_or("unexpected EOF")?;
        self.pos += 2;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }

    fn read_i16(&mut self) -> Result<i16, &'static str> {
        let s = self
            .buf
            .get(self.pos..self.pos + 2)
            .ok_or("unexpected EOF")?;
        self.pos += 2;
        Ok(i16::from_le_bytes([s[0], s[1]]))
    }

    fn read_u32(&mut self) -> Result<u32, &'static str> {
        let s = self
            .buf
            .get(self.pos..self.pos + 4)
            .ok_or("unexpected EOF")?;
        self.pos += 4;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn read_u64(&mut self) -> Result<u64, &'static str> {
        let s = self
            .buf
            .get(self.pos..self.pos + 8)
            .ok_or("unexpected EOF")?;
        self.pos += 8;
        Ok(u64::from_le_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    }

    fn read_f32(&mut self) -> Result<f32, &'static str> {
        let s = self
            .buf
            .get(self.pos..self.pos + 4)
            .ok_or("unexpected EOF")?;
        self.pos += 4;
        let v = f32::from_le_bytes([s[0], s[1], s[2], s[3]]);
        if !v.is_finite() {
            return Err("non-finite float in NetMessage");
        }
        Ok(v)
    }

    fn read_vec3(&mut self) -> Result<Vec3, &'static str> {
        Ok(Vec3::new(
            self.read_f32()?,
            self.read_f32()?,
            self.read_f32()?,
        ))
    }
}

fn write_vec3(out: &mut Vec<u8>, v: Vec3) {
    out.extend_from_slice(&v.x.to_le_bytes());
    out.extend_from_slice(&v.y.to_le_bytes());
    out.extend_from_slice(&v.z.to_le_bytes());
}

fn write_client_input(out: &mut Vec<u8>, inp: &ClientInput) {
    out.extend_from_slice(&inp.tick.to_le_bytes());
    out.extend_from_slice(&inp.move_x.to_le_bytes());
    out.extend_from_slice(&inp.move_z.to_le_bytes());
    out.push(u8::from(inp.jump));
}

fn read_client_input(r: &mut ByteReader<'_>) -> Result<ClientInput, &'static str> {
    Ok(ClientInput {
        tick: r.read_u32()?,
        move_x: r.read_f32()?,
        move_z: r.read_f32()?,
        jump: r.read_u8()? != 0,
    })
}

impl NetMessage {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        match self {
            Self::ClientHello {
                client_nonce,
                requested_entity_id,
            } => {
                out.push(1);
                out.extend_from_slice(&client_nonce.to_le_bytes());
                out.extend_from_slice(&requested_entity_id.to_le_bytes());
            }
            Self::ServerWelcome {
                assigned_entity_id,
                server_tick,
                tick_rate_hz,
            } => {
                out.push(2);
                out.extend_from_slice(&assigned_entity_id.to_le_bytes());
                out.extend_from_slice(&server_tick.to_le_bytes());
                out.extend_from_slice(&tick_rate_hz.to_le_bytes());
            }
            Self::InputCmd {
                input,
                redundant,
                last_received_server_tick,
            } => {
                out.push(3);
                write_client_input(&mut out, input);
                out.extend_from_slice(&last_received_server_tick.to_le_bytes());
                let count = redundant.len().min(8);
                out.push(count as u8);
                for r in &redundant[..count] {
                    write_client_input(&mut out, r);
                }
            }
            Self::StateSnapshot {
                server_tick,
                acked_input_tick,
                chunk_idx,
                chunk_count,
                entities,
            } => {
                out.push(4);
                out.extend_from_slice(&server_tick.to_le_bytes());
                out.extend_from_slice(&acked_input_tick.to_le_bytes());
                out.extend_from_slice(&chunk_idx.to_le_bytes());
                out.extend_from_slice(&chunk_count.to_le_bytes());
                let count = entities.len().min(u16::MAX as usize);
                out.extend_from_slice(&(count as u16).to_le_bytes());
                for ent in &entities[..count] {
                    out.extend_from_slice(&ent.id.to_le_bytes());
                    write_vec3(&mut out, ent.pos);
                    write_vec3(&mut out, ent.vel);
                    out.extend_from_slice(&ent.rot_yaw.to_le_bytes());
                    out.extend_from_slice(&ent.health.to_le_bytes());
                }
            }
            Self::DeltaSnapshot {
                server_tick,
                base_tick,
                acked_input_tick,
                deltas,
                removed_ids,
            } => {
                out.push(5);
                out.extend_from_slice(&server_tick.to_le_bytes());
                out.extend_from_slice(&base_tick.to_le_bytes());
                out.extend_from_slice(&acked_input_tick.to_le_bytes());
                let dc = deltas.len().min(u16::MAX as usize);
                let rc = removed_ids.len().min(u16::MAX as usize);
                out.extend_from_slice(&(dc as u16).to_le_bytes());
                out.extend_from_slice(&(rc as u16).to_le_bytes());
                for d in &deltas[..dc] {
                    out.extend_from_slice(&d.id.to_le_bytes());
                    for v in d.dpos {
                        out.extend_from_slice(&v.to_le_bytes());
                    }
                    for v in d.dvel {
                        out.extend_from_slice(&v.to_le_bytes());
                    }
                    out.extend_from_slice(&d.dyaw.to_le_bytes());
                    out.extend_from_slice(&d.dhealth.to_le_bytes());
                }
                for &id in &removed_ids[..rc] {
                    out.extend_from_slice(&id.to_le_bytes());
                }
            }
            Self::EntityDespawn {
                server_tick,
                entity_ids,
            } => {
                out.push(6);
                out.extend_from_slice(&server_tick.to_le_bytes());
                let count = entity_ids.len().min(u16::MAX as usize);
                out.extend_from_slice(&(count as u16).to_le_bytes());
                for &id in &entity_ids[..count] {
                    out.extend_from_slice(&id.to_le_bytes());
                }
            }
            Self::ClientAck { last_server_tick } => {
                out.push(7);
                out.extend_from_slice(&last_server_tick.to_le_bytes());
            }
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, &'static str> {
        let mut r = ByteReader::new(bytes);
        let tag = r.read_u8()?;
        let msg = match tag {
            1 => Self::ClientHello {
                client_nonce: r.read_u64()?,
                requested_entity_id: r.read_u32()?,
            },
            2 => Self::ServerWelcome {
                assigned_entity_id: r.read_u32()?,
                server_tick: r.read_u32()?,
                tick_rate_hz: r.read_f32()?,
            },
            3 => {
                let input = read_client_input(&mut r)?;
                let last_received_server_tick = r.read_u32()?;
                let count = usize::from(r.read_u8()?);
                if count > 16 {
                    return Err("excessive redundant inputs");
                }
                let mut redundant = Vec::with_capacity(count);
                for _ in 0..count {
                    redundant.push(read_client_input(&mut r)?);
                }
                Self::InputCmd {
                    input,
                    redundant,
                    last_received_server_tick,
                }
            }
            4 => {
                let server_tick = r.read_u32()?;
                let acked_input_tick = r.read_u32()?;
                let chunk_idx = r.read_u16()?;
                let chunk_count = r.read_u16()?;
                if chunk_count == 0 || chunk_idx >= chunk_count {
                    return Err("invalid StateSnapshot chunk framing");
                }
                let count = usize::from(r.read_u16()?);
                if count > 256 {
                    return Err("excessive entities in StateSnapshot");
                }
                let mut entities = Vec::with_capacity(count);
                for _ in 0..count {
                    entities.push(ReplicatedEntity {
                        id: r.read_u32()?,
                        pos: r.read_vec3()?,
                        vel: r.read_vec3()?,
                        rot_yaw: r.read_f32()?,
                        health: r.read_f32()?,
                    });
                }
                Self::StateSnapshot {
                    server_tick,
                    acked_input_tick,
                    chunk_idx,
                    chunk_count,
                    entities,
                }
            }
            5 => {
                let server_tick = r.read_u32()?;
                let base_tick = r.read_u32()?;
                let acked_input_tick = r.read_u32()?;
                let dc = usize::from(r.read_u16()?);
                let rc = usize::from(r.read_u16()?);
                if dc > 512 || rc > 512 {
                    return Err("excessive items in DeltaSnapshot");
                }
                let mut deltas = Vec::with_capacity(dc);
                for _ in 0..dc {
                    deltas.push(QuantizedDelta {
                        id: r.read_u32()?,
                        dpos: [r.read_i16()?, r.read_i16()?, r.read_i16()?],
                        dvel: [r.read_i16()?, r.read_i16()?, r.read_i16()?],
                        dyaw: r.read_i16()?,
                        dhealth: r.read_i16()?,
                    });
                }
                let mut removed_ids = Vec::with_capacity(rc);
                for _ in 0..rc {
                    removed_ids.push(r.read_u32()?);
                }
                Self::DeltaSnapshot {
                    server_tick,
                    base_tick,
                    acked_input_tick,
                    deltas,
                    removed_ids,
                }
            }
            6 => {
                let server_tick = r.read_u32()?;
                let count = usize::from(r.read_u16()?);
                if count > 512 {
                    return Err("excessive ids in EntityDespawn");
                }
                let mut entity_ids = Vec::with_capacity(count);
                for _ in 0..count {
                    entity_ids.push(r.read_u32()?);
                }
                Self::EntityDespawn {
                    server_tick,
                    entity_ids,
                }
            }
            7 => Self::ClientAck {
                last_server_tick: r.read_u32()?,
            },
            _ => return Err("unknown NetMessage tag"),
        };
        if r.pos != bytes.len() {
            return Err("trailing bytes in NetMessage");
        }
        Ok(msg)
    }
}

#[derive(Debug)]
pub struct NetSession {
    pub tick_dt: f32,
    pub move_speed: f32,
    pub local_entity_id: u32,
    pub entities: HashMap<u32, ReplicatedEntity>,
    input_history: VecDeque<ClientInput>,
    entity_history: HashMap<u32, VecDeque<(u32, ReplicatedEntity)>>,
    max_history: usize,
    transport: Option<UdpPeerTransport>,
    local_tick: u32,
    last_server_tick: u32,
    last_acked_input_tick: u32,
    connected: bool,
    auth_history: HashMap<u32, VecDeque<(u32, ReplicatedEntity)>>,
    despawned_at_tick: HashMap<u32, u32>,
    last_entity_server_tick: HashMap<u32, u32>,
    pending_state_chunks: HashMap<u32, (u16, HashSet<u16>)>,
}

impl Clone for NetSession {
    fn clone(&self) -> Self {
        Self {
            tick_dt: self.tick_dt,
            move_speed: self.move_speed,
            local_entity_id: self.local_entity_id,
            entities: self.entities.clone(),
            input_history: self.input_history.clone(),
            entity_history: self.entity_history.clone(),
            max_history: self.max_history,
            transport: None,
            local_tick: self.local_tick,
            last_server_tick: self.last_server_tick,
            last_acked_input_tick: self.last_acked_input_tick,
            connected: false,
            auth_history: self.auth_history.clone(),
            despawned_at_tick: self.despawned_at_tick.clone(),
            last_entity_server_tick: self.last_entity_server_tick.clone(),
            pending_state_chunks: HashMap::new(),
        }
    }
}

impl NetSession {
    pub fn new(local_entity_id: u32, tick_rate_hz: f32) -> Self {
        Self {
            tick_dt: 1.0 / tick_rate_hz.max(10.0),
            move_speed: 6.0,
            local_entity_id,
            entities: HashMap::new(),
            input_history: VecDeque::with_capacity(128),
            entity_history: HashMap::new(),
            max_history: 128,
            transport: None,
            local_tick: 0,
            last_server_tick: 0,
            last_acked_input_tick: 0,
            connected: false,
            auth_history: HashMap::new(),
            despawned_at_tick: HashMap::new(),
            last_entity_server_tick: HashMap::new(),
            pending_state_chunks: HashMap::new(),
        }
    }

    pub fn connect_udp(
        &mut self,
        bind_addr: SocketAddr,
        server_addr: SocketAddr,
    ) -> Result<(), TransportError> {
        let mut peer = UdpPeerTransport::connect(bind_addr, server_addr)?;
        let hello = NetMessage::ClientHello {
            client_nonce: u64::from(self.local_entity_id).wrapping_add(1),
            requested_entity_id: self.local_entity_id,
        };
        peer.send(Channel::ReliableOrdered, &hello.encode())?;
        self.transport = Some(peer);
        self.connected = false;
        self.last_server_tick = 0;
        self.last_acked_input_tick = 0;
        self.despawned_at_tick.clear();
        self.last_entity_server_tick.clear();
        self.pending_state_chunks.clear();
        Ok(())
    }

    pub fn local_addr(&self) -> Option<SocketAddr> {
        self.transport
            .as_ref()
            .and_then(|t| t.local_addr().ok())
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }

    pub fn peer_stats(&self) -> Option<PeerStats> {
        self.transport.as_ref().and_then(UdpPeerTransport::stats)
    }

    pub fn disconnect(&mut self) {
        if let Some(mut peer) = self.transport.take() {
            peer.disconnect();
        }
        self.connected = false;
        self.last_entity_server_tick.clear();
        self.pending_state_chunks.clear();
    }

    fn record_auth_state(&mut self, tick: u32, entity: ReplicatedEntity) {
        let hist = self.auth_history.entry(entity.id).or_default();
        if hist.back().is_some_and(|(t, _)| *t == tick) {
            if let Some(last) = hist.back_mut() {
                *last = (tick, entity);
            }
        } else if hist.back().is_some_and(|(t, _)| *t > tick) {
            if let Some(entry) = hist.iter_mut().find(|(t, _)| *t == tick) {
                *entry = (tick, entity);
            } else {
                let idx = hist.partition_point(|(t, _)| *t < tick);
                hist.insert(idx, (tick, entity));
            }
        } else {
            hist.push_back((tick, entity));
        }
        while hist.len() > self.max_history {
            hist.pop_front();
        }
    }

    fn auth_state_at(&self, entity_id: u32, tick: u32) -> Option<ReplicatedEntity> {
        let hist = self.auth_history.get(&entity_id)?;
        hist.iter()
            .rev()
            .find(|(t, _)| *t == tick)
            .map(|(_, e)| *e)
    }

    pub fn send_input(&mut self, input: ClientInput) -> Result<(), TransportError> {
        let redundant: Vec<ClientInput> = self.input_history.iter().rev().take(2).copied().collect();
        self.predict_local_input(input);
        self.local_tick = self.local_tick.max(input.tick);
        if let Some(peer) = self.transport.as_mut() {
            let msg = NetMessage::InputCmd {
                input,
                redundant,
                last_received_server_tick: self.last_server_tick,
            };
            peer.send(Channel::Unreliable, &msg.encode())?;
        }
        Ok(())
    }

    pub fn poll_network(&mut self) -> Result<usize, TransportError> {
        let Some(peer) = self.transport.as_mut() else {
            return Ok(0);
        };
        let events = peer.poll()?;
        let prev_server_tick = self.last_server_tick;
        let mut processed = 0usize;
        for ev in events {
            match ev {
                TransportEvent::PeerDisconnected { .. } => {
                    self.connected = false;
                }
                TransportEvent::Packet(pkt) => {
                    let Ok(msg) = NetMessage::decode(&pkt.payload) else {
                        continue;
                    };
                    processed += 1;
                    match msg {
                        NetMessage::ServerWelcome {
                            assigned_entity_id,
                            server_tick,
                            tick_rate_hz,
                        } => {
                            self.local_entity_id = assigned_entity_id;
                            self.tick_dt = 1.0 / tick_rate_hz.max(10.0);
                            self.last_server_tick = server_tick;
                            self.connected = true;
                        }
                        NetMessage::StateSnapshot {
                            server_tick,
                            acked_input_tick,
                            chunk_idx,
                            chunk_count,
                            entities,
                        } => {
                            if chunk_count == 0 || chunk_idx >= chunk_count {
                                continue;
                            }
                            self.last_acked_input_tick =
                                self.last_acked_input_tick.max(acked_input_tick);
                            for ent in entities {
                                if self
                                    .despawned_at_tick
                                    .get(&ent.id)
                                    .is_some_and(|&dt| dt >= server_tick)
                                {
                                    continue;
                                }
                                self.despawned_at_tick.remove(&ent.id);
                                self.record_auth_state(server_tick, ent);
                                let prev_tick = self
                                    .last_entity_server_tick
                                    .get(&ent.id)
                                    .copied()
                                    .unwrap_or(0);
                                if server_tick >= prev_tick {
                                    self.last_entity_server_tick.insert(ent.id, server_tick);
                                    if ent.id == self.local_entity_id {
                                        self.entities.entry(ent.id).or_insert(ent);
                                        let _ = self.reconcile_with_server(
                                            acked_input_tick,
                                            ent.pos,
                                            ent.vel,
                                        );
                                        if let Some(local_ent) = self.entities.get_mut(&ent.id) {
                                            local_ent.rot_yaw = ent.rot_yaw;
                                            local_ent.health = ent.health;
                                        }
                                    } else {
                                        self.upsert_entity(server_tick, ent);
                                    }
                                }
                            }
                            let complete = {
                                let entry = self
                                    .pending_state_chunks
                                    .entry(server_tick)
                                    .or_insert_with(|| {
                                        (
                                            chunk_count,
                                            HashSet::with_capacity(usize::from(chunk_count)),
                                        )
                                    });
                                if entry.0 != chunk_count {
                                    *entry = (
                                        chunk_count,
                                        HashSet::with_capacity(usize::from(chunk_count)),
                                    );
                                }
                                entry.1.insert(chunk_idx);
                                entry.1.len() >= usize::from(entry.0)
                            };
                            if complete {
                                self.pending_state_chunks.remove(&server_tick);
                                self.last_server_tick = self.last_server_tick.max(server_tick);
                            }
                            let min_keep_tick = self.last_server_tick.saturating_sub(64);
                            self.pending_state_chunks.retain(|&t, _| t >= min_keep_tick);
                        }
                        NetMessage::DeltaSnapshot {
                            server_tick,
                            base_tick,
                            acked_input_tick,
                            deltas,
                            removed_ids,
                        } => {
                            if server_tick < self.last_server_tick {
                                continue;
                            }
                            self.last_acked_input_tick =
                                self.last_acked_input_tick.max(acked_input_tick);
                            for id in removed_ids {
                                if id != self.local_entity_id {
                                    let latest = self
                                        .last_entity_server_tick
                                        .get(&id)
                                        .copied()
                                        .unwrap_or(0);
                                    if latest > server_tick {
                                        continue;
                                    }
                                    self.entities.remove(&id);
                                    self.entity_history.remove(&id);
                                    self.auth_history.remove(&id);
                                    self.last_entity_server_tick.remove(&id);
                                    let entry = self.despawned_at_tick.entry(id).or_insert(0);
                                    *entry = (*entry).max(server_tick);
                                }
                            }
                            let deltas_empty = deltas.is_empty();
                            let mut applied_any = false;
                            for d in deltas {
                                if self
                                    .despawned_at_tick
                                    .get(&d.id)
                                    .is_some_and(|&dt| dt >= server_tick)
                                {
                                    continue;
                                }
                                let Some(base) = self.auth_state_at(d.id, base_tick) else {
                                    continue;
                                };
                                self.despawned_at_tick.remove(&d.id);
                                applied_any = true;
                                let updated = d.apply(&base);
                                self.record_auth_state(server_tick, updated);
                                let prev_tick = self
                                    .last_entity_server_tick
                                    .get(&updated.id)
                                    .copied()
                                    .unwrap_or(0);
                                if server_tick >= prev_tick {
                                    self.last_entity_server_tick.insert(updated.id, server_tick);
                                    if updated.id == self.local_entity_id {
                                        self.entities.entry(updated.id).or_insert(updated);
                                        let _ = self.reconcile_with_server(
                                            acked_input_tick,
                                            updated.pos,
                                            updated.vel,
                                        );
                                        if let Some(local_ent) = self.entities.get_mut(&updated.id) {
                                            local_ent.rot_yaw = updated.rot_yaw;
                                            local_ent.health = updated.health;
                                        }
                                    } else {
                                        self.upsert_entity(server_tick, updated);
                                    }
                                }
                            }
                            if deltas_empty || applied_any {
                                self.last_server_tick = self.last_server_tick.max(server_tick);
                            }
                        }
                        NetMessage::EntityDespawn {
                            server_tick,
                            entity_ids,
                        } => {
                            for id in entity_ids {
                                let latest = self
                                    .last_entity_server_tick
                                    .get(&id)
                                    .copied()
                                    .unwrap_or(0);
                                if latest > server_tick {
                                    continue;
                                }
                                self.entities.remove(&id);
                                self.entity_history.remove(&id);
                                self.auth_history.remove(&id);
                                self.last_entity_server_tick.remove(&id);
                                let entry = self.despawned_at_tick.entry(id).or_insert(0);
                                *entry = (*entry).max(server_tick);
                            }
                        }
                        NetMessage::ClientHello { .. }
                        | NetMessage::InputCmd { .. }
                        | NetMessage::ClientAck { .. } => {}
                    }
                }
            }
        }
        if self.connected && self.last_server_tick > prev_server_tick {
            if let Some(peer) = self.transport.as_mut() {
                let ack = NetMessage::ClientAck {
                    last_server_tick: self.last_server_tick,
                };
                let _ = peer.send(Channel::Unreliable, &ack.encode());
            }
        }
        Ok(processed)
    }

    pub fn upsert_entity(&mut self, tick: u32, entity: ReplicatedEntity) {
        self.entities.insert(entity.id, entity);
        let hist = self.entity_history.entry(entity.id).or_default();
        hist.push_back((tick, entity));
        while hist.len() > self.max_history {
            hist.pop_front();
        }
    }

    fn simulate_input(pos: &mut Vec3, vel: &mut Vec3, input: &ClientInput, speed: f32, dt: f32) {
        vel.x = input.move_x.clamp(-1.0, 1.0) * speed;
        vel.z = input.move_z.clamp(-1.0, 1.0) * speed;
        if input.jump && pos.y <= 0.01 {
            vel.y = 6.5;
        }
        vel.y -= 9.81 * dt;
        *pos += *vel * dt;
        if pos.y < 0.0 {
            pos.y = 0.0;
            vel.y = 0.0;
        }
    }

    /// Apply local input immediately for zero-latency client-side prediction & record in ring buffer.
    pub fn predict_local_input(&mut self, input: ClientInput) {
        if self.input_history.len() >= self.max_history {
            self.input_history.pop_front();
        }
        self.input_history.push_back(input);
        if let Some(ent) = self.entities.get_mut(&self.local_entity_id) {
            Self::simulate_input(
                &mut ent.pos,
                &mut ent.vel,
                &input,
                self.move_speed,
                self.tick_dt,
            );
            let snap = *ent;
            let hist = self.entity_history.entry(snap.id).or_default();
            hist.push_back((input.tick, snap));
            while hist.len() > self.max_history {
                hist.pop_front();
            }
        }
    }

    /// Reconcile local entity with authoritative server snapshot by rolling back to `auth_tick`
    /// and replaying all unacknowledged inputs. Returns the number of replayed inputs.
    pub fn reconcile_with_server(
        &mut self,
        auth_tick: u32,
        auth_pos: Vec3,
        auth_vel: Vec3,
    ) -> usize {
        while self
            .input_history
            .front()
            .is_some_and(|i| i.tick <= auth_tick)
        {
            self.input_history.pop_front();
        }
        let mut pos = auth_pos;
        let mut vel = auth_vel;
        let mut replayed = 0usize;
        for inp in &self.input_history {
            Self::simulate_input(&mut pos, &mut vel, inp, self.move_speed, self.tick_dt);
            replayed += 1;
        }
        if let Some(ent) = self.entities.get_mut(&self.local_entity_id) {
            ent.pos = pos;
            ent.vel = vel;
        }
        replayed
    }

    /// Lag compensation: rewind any entity to its recorded state closest to `target_tick`.
    pub fn rewind_entity_to_tick(
        &self,
        entity_id: u32,
        target_tick: u32,
    ) -> Option<ReplicatedEntity> {
        let hist = self.entity_history.get(&entity_id)?;
        hist.iter()
            .min_by_key(|(t, _)| t.abs_diff(target_tick))
            .map(|(_, e)| *e)
    }

    /// Spatial interest management: return entity IDs within `radius` of `observer_pos`.
    pub fn relevant_entities(&self, observer_pos: Vec3, radius: f32) -> Vec<u32> {
        let r2 = radius * radius;
        let mut ids: Vec<u32> = self
            .entities
            .values()
            .filter(|e| (e.pos - observer_pos).length_squared() <= r2)
            .map(|e| e.id)
            .collect();
        ids.sort_unstable();
        ids
    }
}

// ============================================================================
// 1b. DedicatedServer (Authoritative Tick Loop, Interest Mgmt, Lag Comp)
// ============================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServerTickStats {
    pub server_tick: u32,
    pub connected_clients: usize,
    pub inputs_processed: usize,
    pub snapshots_sent: usize,
}

const MAX_SENT_BASELINES: usize = 64;

#[derive(Debug)]
struct ClientPeerState {
    entity_id: u32,
    last_input_tick: u32,
    pending_inputs: VecDeque<ClientInput>,
    confirmed_server_tick: u32,
    sent_baselines: VecDeque<(u32, HashMap<u32, ReplicatedEntity>)>,
    known_visible_ids: HashSet<u32>,
}

impl ClientPeerState {
    fn confirm_server_tick(&mut self, tick: u32, current_server_tick: u32) {
        if tick <= current_server_tick && tick > self.confirmed_server_tick {
            self.confirmed_server_tick = tick;
            while self
                .sent_baselines
                .front()
                .is_some_and(|(t, _)| *t < self.confirmed_server_tick)
            {
                self.sent_baselines.pop_front();
            }
        }
    }

    fn record_sent_baseline(&mut self, tick: u32, snapshot: HashMap<u32, ReplicatedEntity>) {
        if self.sent_baselines.back().is_some_and(|(t, _)| *t == tick) {
            if let Some(last) = self.sent_baselines.back_mut() {
                *last = (tick, snapshot);
            }
        } else {
            self.sent_baselines.push_back((tick, snapshot));
            while self.sent_baselines.len() > MAX_SENT_BASELINES {
                self.sent_baselines.pop_front();
            }
        }
    }

    fn confirmed_baseline(&self) -> Option<(u32, &HashMap<u32, ReplicatedEntity>)> {
        if self.confirmed_server_tick == 0 {
            return None;
        }
        self.sent_baselines
            .iter()
            .find(|(t, _)| *t == self.confirmed_server_tick)
            .map(|(t, m)| (*t, m))
    }
}

fn build_bounded_delta_packets(
    server_tick: u32,
    base_tick: u32,
    acked_input_tick: u32,
    deltas: &[QuantizedDelta],
    removed_ids: &[u32],
) -> Vec<NetMessage> {
    let mut out = Vec::new();
    let max_ids_only = (MAX_PAYLOAD_BYTES.saturating_sub(17)) / 4;
    let mut rem_idx = 0usize;
    let mut delta_idx = 0usize;

    if deltas.is_empty() && removed_ids.is_empty() {
        return out;
    }

    while delta_idx < deltas.len() || rem_idx < removed_ids.len() {
        let mut budget = MAX_PAYLOAD_BYTES.saturating_sub(17);
        let max_d = (budget / 20).min(deltas.len() - delta_idx);
        let d_slice = &deltas[delta_idx..delta_idx + max_d];
        delta_idx += max_d;
        budget = budget.saturating_sub(max_d * 20);

        let max_r = (budget / 4).min(removed_ids.len() - rem_idx).min(max_ids_only.max(1));
        let r_slice = &removed_ids[rem_idx..rem_idx + max_r];
        rem_idx += max_r;

        out.push(NetMessage::DeltaSnapshot {
            server_tick,
            base_tick,
            acked_input_tick,
            deltas: d_slice.to_vec(),
            removed_ids: r_slice.to_vec(),
        });
    }
    out
}

#[derive(Debug)]
pub struct DedicatedServer {
    transport: UdpMuxTransport,
    pub sim: NetSession,
    clients: HashMap<SocketAddr, ClientPeerState>,
    pub server_tick: u32,
    pub interest_radius: f32,
    next_entity_id: u32,
    keyframe_interval: u32,
}

impl DedicatedServer {
    pub fn bind(
        addr: SocketAddr,
        tick_rate_hz: f32,
        interest_radius: f32,
    ) -> Result<Self, TransportError> {
        let transport = UdpMuxTransport::bind(addr)?;
        Ok(Self {
            transport,
            sim: NetSession::new(0, tick_rate_hz),
            clients: HashMap::new(),
            server_tick: 0,
            interest_radius: interest_radius.max(1.0),
            next_entity_id: 1,
            keyframe_interval: 20,
        })
    }

    pub fn local_addr(&self) -> Result<SocketAddr, TransportError> {
        self.transport.local_addr()
    }

    pub fn spawn_entity(&mut self, entity: ReplicatedEntity) {
        self.sim.upsert_entity(self.server_tick, entity);
    }

    pub fn connected_client_count(&self) -> usize {
        self.clients.len()
    }

    fn alloc_entity_id(&mut self) -> u32 {
        while self.sim.entities.contains_key(&self.next_entity_id) {
            self.next_entity_id = self.next_entity_id.wrapping_add(1).max(1);
        }
        let id = self.next_entity_id;
        self.next_entity_id = self.next_entity_id.wrapping_add(1).max(1);
        id
    }

    pub fn tick_server(&mut self) -> Result<ServerTickStats, TransportError> {
        let events = self.transport.poll()?;
        let mut disconnected = Vec::new();

        for ev in events {
            match ev {
                TransportEvent::PeerDisconnected { addr, .. } => {
                    disconnected.push(addr);
                }
                TransportEvent::Packet(pkt) => {
                    let Ok(msg) = NetMessage::decode(&pkt.payload) else {
                        continue;
                    };
                    match msg {
                        NetMessage::ClientHello { .. } => {
                            if !self.clients.contains_key(&pkt.from) {
                                let ent_id = self.alloc_entity_id();
                                let ent = ReplicatedEntity {
                                    id: ent_id,
                                    pos: Vec3::ZERO,
                                    vel: Vec3::ZERO,
                                    rot_yaw: 0.0,
                                    health: 100.0,
                                };
                                self.sim.upsert_entity(self.server_tick, ent);
                                self.clients.insert(
                                    pkt.from,
                                    ClientPeerState {
                                        entity_id: ent_id,
                                        last_input_tick: 0,
                                        pending_inputs: VecDeque::new(),
                                        confirmed_server_tick: 0,
                                        sent_baselines: VecDeque::new(),
                                        known_visible_ids: HashSet::new(),
                                    },
                                );
                                let welcome = NetMessage::ServerWelcome {
                                    assigned_entity_id: ent_id,
                                    server_tick: self.server_tick,
                                    tick_rate_hz: 1.0 / self.sim.tick_dt,
                                };
                                let _ = self
                                    .transport
                                    .send(pkt.from, Channel::ReliableOrdered, &welcome.encode());
                            }
                        }
                        NetMessage::InputCmd {
                            input,
                            redundant,
                            last_received_server_tick,
                        } => {
                            if let Some(client) = self.clients.get_mut(&pkt.from) {
                                client.confirm_server_tick(
                                    last_received_server_tick,
                                    self.server_tick,
                                );
                                let mut batch = Vec::with_capacity(1 + redundant.len());
                                batch.extend(redundant);
                                batch.push(input);
                                batch.sort_by_key(|i| i.tick);
                                for inp in batch {
                                    if inp.tick > client.last_input_tick
                                        && !client
                                            .pending_inputs
                                            .iter()
                                            .any(|queued| queued.tick == inp.tick)
                                    {
                                        if client.pending_inputs.len() >= 32 {
                                            client.pending_inputs.pop_front();
                                        }
                                        client.pending_inputs.push_back(inp);
                                    }
                                }
                            }
                        }
                        NetMessage::ClientAck { last_server_tick } => {
                            if let Some(client) = self.clients.get_mut(&pkt.from) {
                                client.confirm_server_tick(last_server_tick, self.server_tick);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        self.server_tick += 1;

        let max_despawn_per_pkt = (MAX_PAYLOAD_BYTES.saturating_sub(9)) / 4;
        let mut despawned_ids = Vec::new();
        for addr in disconnected {
            if let Some(c) = self.clients.remove(&addr) {
                self.sim.entities.remove(&c.entity_id);
                despawned_ids.push(c.entity_id);
            }
        }
        if !despawned_ids.is_empty() {
            for client in self.clients.values_mut() {
                for id in &despawned_ids {
                    client.known_visible_ids.remove(id);
                }
            }
            for chunk in despawned_ids.chunks(max_despawn_per_pkt.max(1)) {
                let msg = NetMessage::EntityDespawn {
                    server_tick: self.server_tick,
                    entity_ids: chunk.to_vec(),
                };
                let encoded = msg.encode();
                for &addr in self.clients.keys() {
                    let _ = self
                        .transport
                        .send(addr, Channel::ReliableOrdered, &encoded);
                }
            }
        }

        let mut inputs_processed = 0usize;

        for client in self.clients.values_mut() {
            while let Some(inp) = client.pending_inputs.pop_front() {
                if inp.tick <= client.last_input_tick {
                    continue;
                }
                client.last_input_tick = inp.tick;
                if let Some(ent) = self.sim.entities.get_mut(&client.entity_id) {
                    NetSession::simulate_input(
                        &mut ent.pos,
                        &mut ent.vel,
                        &inp,
                        self.sim.move_speed,
                        self.sim.tick_dt,
                    );
                    inputs_processed += 1;
                }
            }
        }

        // Record authoritative history for all entities at this server_tick for lag compensation.
        let all_entities: Vec<ReplicatedEntity> = self.sim.entities.values().copied().collect();
        for ent in all_entities {
            self.sim.upsert_entity(self.server_tick, ent);
        }

        let mut snapshots_sent = 0usize;
        let max_state_per_pkt = (MAX_PAYLOAD_BYTES.saturating_sub(15)) / 36;

        let client_addrs: Vec<SocketAddr> = self.clients.keys().copied().collect();
        for addr in client_addrs {
            let Some(client) = self.clients.get_mut(&addr) else {
                continue;
            };
            let observer_pos = self
                .sim
                .entities
                .get(&client.entity_id)
                .map_or(Vec3::ZERO, |e| e.pos);
            let visible_ids = self.sim.relevant_entities(observer_pos, self.interest_radius);
            let visible_set: HashSet<u32> = visible_ids.iter().copied().collect();

            // Send AOI exits reliably on ReliableOrdered so zero permanent ghosts remain.
            let mut exited_ids = Vec::new();
            client.known_visible_ids.retain(|id| {
                if visible_set.contains(id) {
                    true
                } else {
                    exited_ids.push(*id);
                    false
                }
            });
            if !exited_ids.is_empty() {
                exited_ids.sort_unstable();
                for chunk in exited_ids.chunks(max_despawn_per_pkt.max(1)) {
                    let msg = NetMessage::EntityDespawn {
                        server_tick: self.server_tick,
                        entity_ids: chunk.to_vec(),
                    };
                    if self
                        .transport
                        .send(addr, Channel::ReliableOrdered, &msg.encode())
                        .is_ok()
                    {
                        snapshots_sent += 1;
                    }
                }
            }

            let mut current_snapshot = HashMap::with_capacity(visible_ids.len());
            for &id in &visible_ids {
                if let Some(&cur) = self.sim.entities.get(&id) {
                    current_snapshot.insert(id, cur);
                    client.known_visible_ids.insert(id);
                }
            }

            let acked_input_tick = client.last_input_tick;
            let send_keyframe = self.server_tick.is_multiple_of(self.keyframe_interval);
            let can_delta = !send_keyframe
                && client.confirmed_baseline().is_some_and(|(_, base_map)| {
                    visible_ids.iter().all(|id| {
                        let Some(prev) = base_map.get(id) else {
                            return false;
                        };
                        let Some(cur) = current_snapshot.get(id) else {
                            return false;
                        };
                        (cur.pos - prev.pos).abs().max_element() < 300.0
                            && (cur.vel - prev.vel).abs().max_element() < 300.0
                    })
                });

            if can_delta {
                if let Some((base_tick, base_map)) = client.confirmed_baseline() {
                    let mut deltas = Vec::with_capacity(visible_ids.len());
                    for &id in &visible_ids {
                        if let (Some(prev), Some(cur)) =
                            (base_map.get(&id), current_snapshot.get(&id))
                        {
                            deltas.push(QuantizedDelta::encode(prev, cur));
                        }
                    }
                    for msg in build_bounded_delta_packets(
                        self.server_tick,
                        base_tick,
                        acked_input_tick,
                        &deltas,
                        &[],
                    ) {
                        if self
                            .transport
                            .send(addr, Channel::Unreliable, &msg.encode())
                            .is_ok()
                        {
                            snapshots_sent += 1;
                        }
                    }
                }
            } else {
                let mut full_entities = Vec::with_capacity(visible_ids.len());
                for &id in &visible_ids {
                    if let Some(&cur) = current_snapshot.get(&id) {
                        full_entities.push(cur);
                    }
                }
                let chunk_size = max_state_per_pkt.max(1);
                if full_entities.is_empty() {
                    let msg = NetMessage::StateSnapshot {
                        server_tick: self.server_tick,
                        acked_input_tick,
                        chunk_idx: 0,
                        chunk_count: 1,
                        entities: Vec::new(),
                    };
                    if self
                        .transport
                        .send(addr, Channel::ReliableUnordered, &msg.encode())
                        .is_ok()
                    {
                        snapshots_sent += 1;
                    }
                } else {
                    let chunk_count = full_entities.chunks(chunk_size).len().max(1) as u16;
                    for (idx, chunk) in full_entities.chunks(chunk_size).enumerate() {
                        let msg = NetMessage::StateSnapshot {
                            server_tick: self.server_tick,
                            acked_input_tick,
                            chunk_idx: idx as u16,
                            chunk_count,
                            entities: chunk.to_vec(),
                        };
                        if self
                            .transport
                            .send(addr, Channel::ReliableUnordered, &msg.encode())
                            .is_ok()
                        {
                            snapshots_sent += 1;
                        }
                    }
                }
            }

            client.record_sent_baseline(self.server_tick, current_snapshot);
        }

        Ok(ServerTickStats {
            server_tick: self.server_tick,
            connected_clients: self.clients.len(),
            inputs_processed,
            snapshots_sent,
        })
    }

    pub fn rewind_for_client_hit(
        &self,
        shooter_addr: SocketAddr,
        target_entity_id: u32,
    ) -> Option<ReplicatedEntity> {
        let rtt_ms = self
            .transport
            .peer_stats(shooter_addr)
            .map_or(0.0, |s| s.rtt_ms);
        let tick_ms = (self.sim.tick_dt * 1000.0).max(1.0);
        let rtt_ticks = ((rtt_ms * 0.5) / tick_ms).round() as u32;
        let target_tick = self.server_tick.saturating_sub(rtt_ticks);
        self.sim.rewind_entity_to_tick(target_entity_id, target_tick)
    }

    pub fn shutdown(&mut self) {
        self.transport.disconnect_all();
        self.clients.clear();
    }
}

// ============================================================================
// 2. Cinematic Sequencer (Catmull-Rom Camera Rail + Tracks & Cues)
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub struct CameraKeyframe {
    pub time: f32,
    pub pos: Vec3,
    pub target: Vec3,
    pub fov_deg: f32,
    pub aperture: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct TransformKeyframe {
    pub time: f32,
    pub pos: Vec3,
    pub rot: Quat,
    pub scale: Vec3,
}

#[derive(Clone, Debug)]
pub struct TransformTrack {
    pub entity_id: u32,
    pub keyframes: Vec<TransformKeyframe>,
}

#[derive(Clone, Debug)]
pub struct WeatherCue {
    pub time: f32,
    pub preset: String,
}

#[derive(Clone, Debug)]
pub struct AudioCue {
    pub time: f32,
    pub clip: String,
    pub volume: f32,
}

#[derive(Clone, Debug)]
pub struct EventCue {
    pub time: f32,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct SequencerFrame {
    pub time: f32,
    pub camera_pos: Vec3,
    pub camera_target: Vec3,
    pub fov_deg: f32,
    pub aperture: f32,
    pub transforms: Vec<(u32, Vec3, Quat, Vec3)>,
    pub active_weather: Option<String>,
    pub audio_cues: Vec<String>,
    pub events: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Sequencer {
    pub camera_keys: Vec<CameraKeyframe>,
    pub transform_tracks: Vec<TransformTrack>,
    pub weather_cues: Vec<WeatherCue>,
    pub audio_cues: Vec<AudioCue>,
    pub event_cues: Vec<EventCue>,
}

fn catmull_rom(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f32) -> Vec3 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

impl Sequencer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn evaluate(&self, time: f32) -> SequencerFrame {
        let (camera_pos, camera_target, fov_deg, aperture) = self.eval_camera(time);

        let mut transforms = Vec::with_capacity(self.transform_tracks.len());
        for track in &self.transform_tracks {
            if track.keyframes.is_empty() {
                continue;
            }
            if track.keyframes.len() == 1 || time <= track.keyframes[0].time {
                let k = track.keyframes[0];
                transforms.push((track.entity_id, k.pos, k.rot, k.scale));
            } else if time >= track.keyframes.last().unwrap().time {
                let k = *track.keyframes.last().unwrap();
                transforms.push((track.entity_id, k.pos, k.rot, k.scale));
            } else {
                for w in track.keyframes.windows(2) {
                    if time >= w[0].time && time <= w[1].time {
                        let span = (w[1].time - w[0].time).max(1e-5);
                        let a = ((time - w[0].time) / span).clamp(0.0, 1.0);
                        transforms.push((
                            track.entity_id,
                            w[0].pos.lerp(w[1].pos, a),
                            w[0].rot.normalize().slerp(w[1].rot.normalize(), a),
                            w[0].scale.lerp(w[1].scale, a),
                        ));
                        break;
                    }
                }
            }
        }

        let active_weather = self
            .weather_cues
            .iter()
            .filter(|c| c.time <= time)
            .max_by(|a, b| a.time.total_cmp(&b.time))
            .map(|c| c.preset.clone());

        let audio_cues = self
            .audio_cues
            .iter()
            .filter(|c| (time - c.time).abs() <= 0.05)
            .map(|c| c.clip.clone())
            .collect();

        let events = self
            .event_cues
            .iter()
            .filter(|c| (time - c.time).abs() <= 0.05)
            .map(|c| c.name.clone())
            .collect();

        SequencerFrame {
            time,
            camera_pos,
            camera_target,
            fov_deg,
            aperture,
            transforms,
            active_weather,
            audio_cues,
            events,
        }
    }

    fn eval_camera(&self, time: f32) -> (Vec3, Vec3, f32, f32) {
        let keys = &self.camera_keys;
        if keys.is_empty() {
            return (Vec3::ZERO, Vec3::NEG_Z, 60.0, 2.8);
        }
        if keys.len() == 1 || time <= keys[0].time {
            let k = keys[0];
            return (k.pos, k.target, k.fov_deg, k.aperture);
        }
        let last = keys.len() - 1;
        if time >= keys[last].time {
            let k = keys[last];
            return (k.pos, k.target, k.fov_deg, k.aperture);
        }
        let mut seg = 0usize;
        for i in 0..last {
            if time >= keys[i].time && time <= keys[i + 1].time {
                seg = i;
                break;
            }
        }
        let k0 = keys[seg.saturating_sub(1)];
        let k1 = keys[seg];
        let k2 = keys[(seg + 1).min(last)];
        let k3 = keys[(seg + 2).min(last)];
        let span = (k2.time - k1.time).max(1e-5);
        let t = ((time - k1.time) / span).clamp(0.0, 1.0);

        let pos = catmull_rom(k0.pos, k1.pos, k2.pos, k3.pos, t);
        let target = catmull_rom(k0.target, k1.target, k2.target, k3.target, t);
        let fov = k1.fov_deg + (k2.fov_deg - k1.fov_deg) * t;
        let aperture = k1.aperture + (k2.aperture - k1.aperture) * t;
        (pos, target, fov, aperture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantized_delta_prediction_reconciliation_lag_comp_and_interest() {
        let e0 = ReplicatedEntity {
            id: 1,
            pos: Vec3::new(0.0, 0.0, 0.0),
            vel: Vec3::ZERO,
            rot_yaw: 0.0,
            health: 100.0,
        };
        let e1 = ReplicatedEntity {
            id: 1,
            pos: Vec3::new(1.25, 0.0, -0.5),
            vel: Vec3::new(2.0, 0.0, 0.0),
            rot_yaw: 0.75,
            health: 85.5,
        };
        let delta = QuantizedDelta::encode(&e0, &e1);
        let recon = delta.apply(&e0);
        assert!((recon.pos - e1.pos).length() < 0.02);
        assert!((recon.health - e1.health).abs() < 0.2);

        let mut net = NetSession::new(1, 60.0);
        net.upsert_entity(0, e0);
        net.upsert_entity(
            0,
            ReplicatedEntity {
                id: 2,
                pos: Vec3::new(50.0, 0.0, 0.0),
                vel: Vec3::ZERO,
                rot_yaw: 0.0,
                health: 100.0,
            },
        );
        for tick in 1..=5 {
            net.predict_local_input(ClientInput {
                tick,
                move_x: 1.0,
                move_z: 0.0,
                jump: false,
            });
        }
        // Server corrects tick 2 slightly behind client; ticks 3,4,5 must replay cleanly.
        let replayed = net.reconcile_with_server(2, Vec3::new(0.15, 0.0, 0.0), Vec3::new(6.0, 0.0, 0.0));
        assert_eq!(replayed, 3);
        let cur = net.entities[&1];
        assert!((cur.pos.x - 0.45).abs() < 0.02);

        let rewound = net.rewind_entity_to_tick(1, 2).unwrap();
        assert!(rewound.pos.x < cur.pos.x);

        let near = net.relevant_entities(Vec3::ZERO, 10.0);
        assert_eq!(near, vec![1]);
    }

    #[test]
    fn sequencer_catmull_rom_camera_tracks_and_cues() {
        let mut seq = Sequencer::new();
        seq.camera_keys = vec![
            CameraKeyframe {
                time: 0.0,
                pos: Vec3::new(0.0, 2.0, 0.0),
                target: Vec3::new(0.0, 1.0, 10.0),
                fov_deg: 60.0,
                aperture: 2.8,
            },
            CameraKeyframe {
                time: 1.0,
                pos: Vec3::new(5.0, 3.0, 5.0),
                target: Vec3::new(0.0, 1.0, 10.0),
                fov_deg: 45.0,
                aperture: 1.8,
            },
            CameraKeyframe {
                time: 2.0,
                pos: Vec3::new(10.0, 2.0, 0.0),
                target: Vec3::new(0.0, 1.0, 10.0),
                fov_deg: 35.0,
                aperture: 1.4,
            },
        ];
        seq.transform_tracks.push(TransformTrack {
            entity_id: 7,
            keyframes: vec![
                TransformKeyframe {
                    time: 0.0,
                    pos: Vec3::ZERO,
                    rot: Quat::IDENTITY,
                    scale: Vec3::ONE,
                },
                TransformKeyframe {
                    time: 2.0,
                    pos: Vec3::new(0.0, 4.0, 0.0),
                    rot: Quat::from_rotation_y(1.0),
                    scale: Vec3::splat(2.0),
                },
            ],
        });
        seq.weather_cues.push(WeatherCue {
            time: 0.5,
            preset: "storm".into(),
        });
        seq.audio_cues.push(AudioCue {
            time: 1.0,
            clip: "thunder".into(),
            volume: 0.9,
        });
        seq.event_cues.push(EventCue {
            time: 1.0,
            name: "title_card".into(),
        });

        let f = seq.evaluate(1.0);
        assert!((f.camera_pos - Vec3::new(5.0, 3.0, 5.0)).length() < 1e-3);
        assert!((f.fov_deg - 45.0).abs() < 1e-3);
        assert!((f.transforms[0].1.y - 2.0).abs() < 1e-3);
        assert_eq!(f.active_weather.as_deref(), Some("storm"));
        assert_eq!(f.audio_cues, vec!["thunder"]);
        assert_eq!(f.events, vec!["title_card"]);
    }

    #[test]
    fn net_message_codec_roundtrip_and_nonfinite_rejection() {
        let msgs = [
            NetMessage::ClientHello {
                client_nonce: 42,
                requested_entity_id: 7,
            },
            NetMessage::ServerWelcome {
                assigned_entity_id: 3,
                server_tick: 120,
                tick_rate_hz: 60.0,
            },
            NetMessage::InputCmd {
                input: ClientInput {
                    tick: 5,
                    move_x: 0.75,
                    move_z: -0.25,
                    jump: true,
                },
                redundant: vec![ClientInput {
                    tick: 4,
                    move_x: 0.5,
                    move_z: 0.0,
                    jump: false,
                }],
                last_received_server_tick: 99,
            },
            NetMessage::StateSnapshot {
                server_tick: 99,
                acked_input_tick: 5,
                chunk_idx: 1,
                chunk_count: 3,
                entities: vec![ReplicatedEntity {
                    id: 3,
                    pos: Vec3::new(1.0, 2.0, -3.0),
                    vel: Vec3::new(0.5, 0.0, 0.0),
                    rot_yaw: 1.2,
                    health: 95.0,
                }],
            },
            NetMessage::DeltaSnapshot {
                server_tick: 100,
                base_tick: 99,
                acked_input_tick: 5,
                deltas: vec![QuantizedDelta {
                    id: 3,
                    dpos: [10, 0, -5],
                    dvel: [0, 0, 0],
                    dyaw: 12,
                    dhealth: -5,
                }],
                removed_ids: vec![8],
            },
            NetMessage::EntityDespawn {
                server_tick: 101,
                entity_ids: vec![3, 8],
            },
            NetMessage::ClientAck {
                last_server_tick: 101,
            },
        ];
        for m in &msgs {
            let enc = m.encode();
            let dec = NetMessage::decode(&enc).expect("decode NetMessage");
            assert_eq!(&dec, m);
        }

        let nan_welcome = NetMessage::ServerWelcome {
            assigned_entity_id: 1,
            server_tick: 1,
            tick_rate_hz: f32::NAN,
        }
        .encode();
        assert!(NetMessage::decode(&nan_welcome).is_err());

        // Max 32 entities per StateSnapshot chunk stays strictly <= MAX_PAYLOAD_BYTES (15 + 32*36 = 1167 <= 1168).
        let max_chunk_ents: Vec<ReplicatedEntity> = (1..=32)
            .map(|id| ReplicatedEntity {
                id,
                pos: Vec3::new(id as f32, 0.0, 0.0),
                vel: Vec3::ZERO,
                rot_yaw: 0.0,
                health: 100.0,
            })
            .collect();
        let full_chunk = NetMessage::StateSnapshot {
            server_tick: 10,
            acked_input_tick: 2,
            chunk_idx: 0,
            chunk_count: 2,
            entities: max_chunk_ents,
        };
        let enc_full = full_chunk.encode();
        assert!(
            enc_full.len() <= MAX_PAYLOAD_BYTES,
            "32-entity StateSnapshot len {} exceeds MAX_PAYLOAD_BYTES {}",
            enc_full.len(),
            MAX_PAYLOAD_BYTES
        );
        assert_eq!(NetMessage::decode(&enc_full).unwrap(), full_chunk);

        // Validate chunk_count >= 1 and chunk_idx < chunk_count.
        let mut zero_count = NetMessage::StateSnapshot {
            server_tick: 1,
            acked_input_tick: 0,
            chunk_idx: 0,
            chunk_count: 2,
            entities: Vec::new(),
        }
        .encode();
        zero_count[11..13].copy_from_slice(&0u16.to_le_bytes());
        assert!(NetMessage::decode(&zero_count).is_err());

        let mut oob_idx = NetMessage::StateSnapshot {
            server_tick: 1,
            acked_input_tick: 0,
            chunk_idx: 0,
            chunk_count: 2,
            entities: Vec::new(),
        }
        .encode();
        oob_idx[9..11].copy_from_slice(&2u16.to_le_bytes());
        assert!(NetMessage::decode(&oob_idx).is_err());
    }

    #[test]
    fn udp_loopback_client_server_prediction_interest_and_lag_comp() {
        use std::net::{IpAddr, Ipv4Addr};
        use std::time::Duration;

        let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let mut server = DedicatedServer::bind(loopback, 60.0, 25.0).expect("bind DedicatedServer");
        let server_addr = server.local_addr().unwrap();

        server.spawn_entity(ReplicatedEntity {
            id: 500,
            pos: Vec3::new(5.0, 0.0, 0.0),
            vel: Vec3::ZERO,
            rot_yaw: 0.0,
            health: 100.0,
        });
        server.spawn_entity(ReplicatedEntity {
            id: 501,
            pos: Vec3::new(100.0, 0.0, 0.0),
            vel: Vec3::ZERO,
            rot_yaw: 0.0,
            health: 100.0,
        });

        let mut c1 = NetSession::new(0, 60.0);
        let mut c2 = NetSession::new(0, 60.0);
        c1.connect_udp(loopback, server_addr).unwrap();
        c2.connect_udp(loopback, server_addr).unwrap();
        let c1_addr = c1.local_addr().unwrap();

        for _ in 0..20 {
            let _ = server.tick_server().unwrap();
            let _ = c1.poll_network().unwrap();
            let _ = c2.poll_network().unwrap();
            if c1.is_connected() && c2.is_connected() && c1.entities.contains_key(&500) {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }

        assert!(c1.is_connected());
        assert!(c2.is_connected());
        assert_eq!(server.connected_client_count(), 2);
        assert!(
            c1.entities.contains_key(&500),
            "near NPC within interest radius must replicate"
        );
        assert!(
            !c1.entities.contains_key(&501),
            "far NPC outside interest radius must be culled"
        );
        assert!(
            c1.entities.contains_key(&c2.local_entity_id),
            "peer client within interest radius must replicate"
        );

        let c1_id = c1.local_entity_id;
        let start_x = c1.entities[&c1_id].pos.x;
        for tick in 1..=10 {
            c1.send_input(ClientInput {
                tick,
                move_x: 1.0,
                move_z: 0.0,
                jump: false,
            })
            .unwrap();
            assert!(
                c1.entities[&c1_id].pos.x > start_x,
                "client-side prediction should move immediately"
            );
            let _ = server.tick_server().unwrap();
            let _ = c1.poll_network().unwrap();
            let _ = c2.poll_network().unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }

        for _ in 0..10 {
            let _ = server.tick_server().unwrap();
            let _ = c1.poll_network().unwrap();
            let _ = c2.poll_network().unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }

        let auth_pos = server.sim.entities[&c1_id].pos;
        let client_pos = c1.entities[&c1_id].pos;
        assert!(auth_pos.x > 0.5, "server should have simulated client inputs: {auth_pos}");
        assert!(
            (client_pos.x - auth_pos.x).abs() < 0.1,
            "reconciled client {client_pos} should converge to server {auth_pos}"
        );
        assert!(
            c2.entities[&c1_id].pos.x > 0.5,
            "peer client2 should see client1 movement"
        );

        // Lag compensation rewind should find a valid historical pose for client1.
        let rewound = server.rewind_for_client_hit(c1_addr, c1_id).unwrap();
        assert!(rewound.pos.x.is_finite());

        // Dropping c2 triggers graceful disconnect and despawns c2's entity on c1.
        let c2_id = c2.local_entity_id;
        drop(c2);
        for _ in 0..10 {
            let _ = server.tick_server().unwrap();
            let _ = c1.poll_network().unwrap();
            if !c1.entities.contains_key(&c2_id) {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(server.connected_client_count(), 1);
        assert!(
            !c1.entities.contains_key(&c2_id),
            "disconnected peer entity should despawn on remaining client"
        );
        server.shutdown();
    }

    #[test]
    fn dedicated_server_unreliable_loss_converges_and_zero_aoi_exit_ghosts() {
        use std::io::ErrorKind;
        use std::net::{IpAddr, Ipv4Addr, UdpSocket};
        use std::time::Duration;

        let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let mut server = DedicatedServer::bind(loopback, 60.0, 25.0).expect("bind server");
        let server_addr = server.local_addr().unwrap();

        server.spawn_entity(ReplicatedEntity {
            id: 500,
            pos: Vec3::new(5.0, 0.0, 0.0),
            vel: Vec3::ZERO,
            rot_yaw: 0.0,
            health: 100.0,
        });
        for id in 600..610u32 {
            server.spawn_entity(ReplicatedEntity {
                id,
                pos: Vec3::new(10.0, 0.0, 0.0),
                vel: Vec3::ZERO,
                rot_yaw: 0.0,
                health: 100.0,
            });
        }

        let proxy = UdpSocket::bind(loopback).unwrap();
        proxy.set_nonblocking(true).unwrap();
        let proxy_addr = proxy.local_addr().unwrap();

        let mut c1 = NetSession::new(0, 60.0);
        c1.connect_udp(loopback, proxy_addr).unwrap();
        let c1_addr = c1.local_addr().unwrap();

        let mut s_to_c_unreliable_idx = 0u64;
        let mut buf = [0u8; 4096];
        let mut pump_proxy = |drop_unreliable: bool| loop {
            match proxy.recv_from(&mut buf) {
                Ok((n, from)) => {
                    let pkt = &buf[..n];
                    if from == c1_addr {
                        let _ = proxy.send_to(pkt, server_addr);
                    } else {
                        let is_unreliable = n >= 6 && &pkt[0..4] == b"AETH" && pkt[5] == 0;
                        if drop_unreliable && is_unreliable {
                            s_to_c_unreliable_idx += 1;
                            if s_to_c_unreliable_idx.is_multiple_of(2) {
                                continue;
                            }
                        }
                        let _ = proxy.send_to(pkt, c1_addr);
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset
                    ) =>
                {
                    break;
                }
                Err(e) => panic!("proxy error: {e}"),
            }
        };

        // Connect and receive initial StateSnapshot.
        for _ in 0..25 {
            pump_proxy(false);
            let _ = server.tick_server().unwrap();
            pump_proxy(false);
            let _ = c1.poll_network().unwrap();
            pump_proxy(false);
            if c1.is_connected() && c1.entities.contains_key(&500) && c1.entities.contains_key(&609) {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(c1.is_connected());
        assert!(c1.entities.contains_key(&500));

        // Move entity 500 across 12 ticks (5.0 -> 17.0) under 50% S->C Unreliable loss.
        // Stay well before keyframe tick 20 so recovery MUST happen via DeltaSnapshot.
        for step in 1..=12u32 {
            if let Some(e) = server.sim.entities.get_mut(&500) {
                e.pos.x = 5.0 + step as f32;
            }
            let _ = server.tick_server().unwrap();
            pump_proxy(true);
            let _ = c1.poll_network().unwrap();
            pump_proxy(true);
            std::thread::sleep(Duration::from_millis(2));
        }
        // Pump 4 more ticks without moving so a non-dropped DeltaSnapshot confirms convergence.
        for _ in 0..4 {
            let _ = server.tick_server().unwrap();
            pump_proxy(true);
            let _ = c1.poll_network().unwrap();
            pump_proxy(true);
            std::thread::sleep(Duration::from_millis(2));
        }

        let client_x = c1.entities.get(&500).map_or(-1.0, |e| e.pos.x);
        assert!(
            (client_x - 17.0).abs() < 0.05,
            "client_x={client_x} must converge to server_x=17.0 under 50% Unreliable delta loss"
        );

        // Move batch 600..610 outside interest_radius while 50% Unreliable drop is active.
        for id in 600..610u32 {
            if let Some(e) = server.sim.entities.get_mut(&id) {
                e.pos.x = 200.0;
            }
        }
        for _ in 0..45 {
            let _ = server.tick_server().unwrap();
            pump_proxy(true);
            let _ = c1.poll_network().unwrap();
            pump_proxy(true);
            std::thread::sleep(Duration::from_millis(2));
        }

        let ghosts: Vec<u32> = (600..610).filter(|id| c1.entities.contains_key(id)).collect();
        assert!(
            ghosts.is_empty(),
            "zero permanent AOI-exit ghost entities allowed, found: {ghosts:?}"
        );
        server.shutdown();
    }

    #[test]
    fn delta_snapshot_chunking_with_removed_ids_stays_within_mtu() {
        let deltas: Vec<QuantizedDelta> = (1..=120u32)
            .map(|id| QuantizedDelta {
                id,
                dpos: [1, 2, 3],
                dvel: [0, 0, 0],
                dyaw: 4,
                dhealth: 0,
            })
            .collect();
        let removed_ids: Vec<u32> = (1000..1300u32).collect();

        let packets = build_bounded_delta_packets(42, 40, 7, &deltas, &removed_ids);
        assert!(packets.len() >= 3);

        let mut recovered_deltas = Vec::new();
        let mut recovered_removed = Vec::new();
        for pkt in packets {
            let enc = pkt.encode();
            assert!(
                enc.len() <= MAX_PAYLOAD_BYTES,
                "encoded DeltaSnapshot len {} exceeds MAX_PAYLOAD_BYTES {}",
                enc.len(),
                MAX_PAYLOAD_BYTES
            );
            let dec = NetMessage::decode(&enc).expect("decode bounded delta chunk");
            if let NetMessage::DeltaSnapshot {
                deltas: d,
                removed_ids: r,
                ..
            } = dec
            {
                recovered_deltas.extend(d);
                recovered_removed.extend(r);
            } else {
                panic!("expected DeltaSnapshot");
            }
        }
        assert_eq!(recovered_deltas, deltas);
        assert_eq!(recovered_removed, removed_ids);
    }

    #[test]
    fn natural_entity_despawn_drop_and_rto_after_aoi_reentry_preserves_living_entity() {
        use crate::net_transport::FRAME_HEADER_LEN;
        use std::io::ErrorKind;
        use std::net::{IpAddr, Ipv4Addr, UdpSocket};
        use std::time::Duration;

        let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let mut server = DedicatedServer::bind(loopback, 60.0, 25.0).expect("bind server");
        let server_addr = server.local_addr().unwrap();

        server.spawn_entity(ReplicatedEntity {
            id: 778,
            pos: Vec3::new(5.0, 0.0, 0.0),
            vel: Vec3::ZERO,
            rot_yaw: 0.0,
            health: 100.0,
        });

        let proxy = UdpSocket::bind(loopback).unwrap();
        proxy.set_nonblocking(true).unwrap();
        let proxy_addr = proxy.local_addr().unwrap();

        let mut c1 = NetSession::new(0, 60.0);
        c1.connect_udp(loopback, proxy_addr).unwrap();
        let c1_addr = c1.local_addr().unwrap();

        let mut buf = [0u8; 4096];
        let mut dropped_despawn_tick: Option<u32> = None;

        let mut pump_proxy = |drop_first_despawn: bool, dropped_tick: &mut Option<u32>| loop {
            match proxy.recv_from(&mut buf) {
                Ok((n, from)) => {
                    let pkt = &buf[..n];
                    if from == c1_addr {
                        let _ = proxy.send_to(pkt, server_addr);
                    } else {
                        if drop_first_despawn && dropped_tick.is_none() && n > FRAME_HEADER_LEN + 4 {
                            let payload = &pkt[FRAME_HEADER_LEN..n - 4];
                            if let Ok(NetMessage::EntityDespawn {
                                server_tick,
                                ref entity_ids,
                            }) = NetMessage::decode(payload)
                            {
                                if entity_ids.contains(&778) {
                                    *dropped_tick = Some(server_tick);
                                    continue;
                                }
                            }
                        }
                        let _ = proxy.send_to(pkt, c1_addr);
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset
                    ) =>
                {
                    break;
                }
                Err(e) => panic!("proxy error: {e}"),
            }
        };

        // Connect and replicate entity 778 initially.
        for _ in 0..25 {
            pump_proxy(false, &mut dropped_despawn_tick);
            let _ = server.tick_server().unwrap();
            pump_proxy(false, &mut dropped_despawn_tick);
            let _ = c1.poll_network().unwrap();
            pump_proxy(false, &mut dropped_despawn_tick);
            if c1.is_connected() && c1.entities.contains_key(&778) {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(c1.is_connected());
        assert!(c1.entities.contains_key(&778));

        // Move 778 out of AOI so server sends EntityDespawn(ReliableOrdered); drop that 1 datagram.
        server.sim.entities.get_mut(&778).unwrap().pos.x = 200.0;
        let _ = server.tick_server().unwrap();
        pump_proxy(true, &mut dropped_despawn_tick);
        let _ = c1.poll_network().unwrap();
        let despawn_tick = dropped_despawn_tick
            .expect("proxy must drop the initial EntityDespawn once");

        // Immediately (<30ms, well before 120ms RTO) move 778 back into AOI so StateSnapshot/DeltaSnapshot arrives first.
        server.sim.entities.get_mut(&778).unwrap().pos.x = 5.0;
        for _ in 0..3 {
            let _ = server.tick_server().unwrap();
            pump_proxy(false, &mut dropped_despawn_tick);
            let _ = c1.poll_network().unwrap();
            pump_proxy(false, &mut dropped_despawn_tick);
        }

        let latest_before_rto = c1.last_entity_server_tick.get(&778).copied().unwrap_or(0);
        assert!(
            latest_before_rto > despawn_tick,
            "client must have received newer authoritative state (latest={latest_before_rto} > despawn_tick={despawn_tick})"
        );
        assert!(
            c1.entities.contains_key(&778),
            "entity 778 must be alive before RTO"
        );

        // Wait past natural 120ms RTO so UdpMuxTransport retransmits stale EntityDespawn(despawn_tick).
        std::thread::sleep(Duration::from_millis(150));
        for _ in 0..5 {
            let _ = server.tick_server().unwrap();
            pump_proxy(false, &mut dropped_despawn_tick);
            let _ = c1.poll_network().unwrap();
            pump_proxy(false, &mut dropped_despawn_tick);
            std::thread::sleep(Duration::from_millis(5));
        }

        assert!(
            c1.entities.contains_key(&778),
            "stale retransmitted EntityDespawn must NOT delete living entity 778"
        );
        assert!(
            c1.auth_history.contains_key(&778),
            "auth_history for living entity 778 must remain intact"
        );
        let srv_stats = server.transport.peer_stats(proxy_addr).unwrap();
        assert!(
            srv_stats.retransmits >= 1,
            "dropped EntityDespawn must have naturally retransmitted via RTO (retransmits={})",
            srv_stats.retransmits
        );
        server.shutdown();
    }

    #[test]
    fn multi_chunk_state_snapshot_chunk2_delayed_and_dropped_populates_all_entities() {
        use crate::net_transport::FRAME_HEADER_LEN;
        use std::io::ErrorKind;
        use std::net::{IpAddr, Ipv4Addr, UdpSocket};
        use std::time::Duration;

        let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let mut server = DedicatedServer::bind(loopback, 60.0, 50.0).expect("bind server");
        let server_addr = server.local_addr().unwrap();

        for id in 100..150u32 {
            server.spawn_entity(ReplicatedEntity {
                id,
                pos: Vec3::new((id - 100) as f32 * 0.5, 0.0, 0.0),
                vel: Vec3::ZERO,
                rot_yaw: 0.0,
                health: 100.0,
            });
        }

        let proxy = UdpSocket::bind(loopback).unwrap();
        proxy.set_nonblocking(true).unwrap();
        let proxy_addr = proxy.local_addr().unwrap();

        let mut c1 = NetSession::new(0, 60.0);
        c1.connect_udp(loopback, proxy_addr).unwrap();
        let c1_addr = c1.local_addr().unwrap();

        let mut buf = [0u8; 4096];
        let mut dropped_chunk2 = false;
        let mut held_chunk2: Vec<Vec<u8>> = Vec::new();
        let mut saw_delta_21 = false;

        // Phase 1 (3f-D2): Drop Chunk 2 of initial StateSnapshot once, tick through natural RTO (~192ms, < keyframe 20).
        {
            let mut pump_phase1 = |drop_chunk2_once: bool, dropped: &mut bool| loop {
                match proxy.recv_from(&mut buf) {
                    Ok((n, from)) => {
                        let pkt = &buf[..n];
                        if from == c1_addr {
                            let _ = proxy.send_to(pkt, server_addr);
                        } else {
                            if n > FRAME_HEADER_LEN + 4 {
                                let payload = &pkt[FRAME_HEADER_LEN..n - 4];
                                if let Ok(NetMessage::StateSnapshot {
                                    chunk_idx,
                                    chunk_count,
                                    ..
                                }) = NetMessage::decode(payload)
                                {
                                    assert!(
                                        payload.len() <= MAX_PAYLOAD_BYTES,
                                        "StateSnapshot payload {} exceeds MAX_PAYLOAD_BYTES {}",
                                        payload.len(),
                                        MAX_PAYLOAD_BYTES
                                    );
                                    assert_eq!(chunk_count, 2);
                                    if drop_chunk2_once && !*dropped && chunk_idx == 1 {
                                        *dropped = true;
                                        continue;
                                    }
                                }
                            }
                            let _ = proxy.send_to(pkt, c1_addr);
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset
                        ) =>
                    {
                        break;
                    }
                    Err(e) => panic!("proxy error: {e}"),
                }
            };

            // Deliver ClientHello and run tick 1; drop Chunk 2 once.
            pump_phase1(true, &mut dropped_chunk2);
            let _ = server.tick_server().unwrap();
            pump_phase1(true, &mut dropped_chunk2);
            let _ = c1.poll_network().unwrap();
            pump_phase1(true, &mut dropped_chunk2);

            assert!(dropped_chunk2, "proxy must drop Chunk 2 once on tick 1");
            assert!(c1.is_connected(), "client must receive ServerWelcome");
            assert_eq!(
                c1.last_server_tick, 0,
                "incomplete multi-chunk StateSnapshot must NOT advance last_server_tick or emit ClientAck"
            );

            // Tick at 60Hz (16ms) for 12 ticks (~192ms > 120ms RTO, < keyframe tick 20).
            for _ in 0..12 {
                std::thread::sleep(Duration::from_millis(16));
                let _ = server.tick_server().unwrap();
                pump_phase1(false, &mut dropped_chunk2);
                let _ = c1.poll_network().unwrap();
                pump_phase1(false, &mut dropped_chunk2);
            }
        }

        assert!(
            server.server_tick < 20,
            "phase 1 must stay before keyframe tick 20 (tick={})",
            server.server_tick
        );
        for id in 100..150u32 {
            assert!(
                c1.entities.contains_key(&id),
                "spawned entity {id} missing after Phase 1 RTO recovery"
            );
        }
        assert!(
            c1.entities.contains_key(&c1.local_entity_id),
            "local player entity missing"
        );
        assert_eq!(
            c1.entities.len(),
            51,
            "all 50 spawned entities + local player (51 total) must be present"
        );
        let srv_stats = server.transport.peer_stats(proxy_addr).unwrap();
        assert!(
            srv_stats.retransmits >= 1,
            "dropped Chunk 2 must have retransmitted naturally via RTO (retransmits={})",
            srv_stats.retransmits
        );

        // Phase 2 (3f-D): Advance to tick 19 so confirmed_server_tick > 0, then at keyframe tick 20
        // hold StateSnapshot(20, chunk 1/2) behind DeltaSnapshot(21).
        let mut pump_phase2 =
            |hold_tick_20_chunk2: bool, held: &mut Vec<Vec<u8>>, seen_d21: &mut bool| loop {
                match proxy.recv_from(&mut buf) {
                    Ok((n, from)) => {
                        let pkt = &buf[..n];
                        if from == c1_addr {
                            let _ = proxy.send_to(pkt, server_addr);
                        } else {
                            if n > FRAME_HEADER_LEN + 4 {
                                let payload = &pkt[FRAME_HEADER_LEN..n - 4];
                                match NetMessage::decode(payload) {
                                    Ok(NetMessage::StateSnapshot {
                                        server_tick,
                                        chunk_idx,
                                        chunk_count,
                                        ..
                                    }) => {
                                        assert!(payload.len() <= MAX_PAYLOAD_BYTES);
                                        assert_eq!(chunk_count, 2);
                                        if hold_tick_20_chunk2 && server_tick == 20 && chunk_idx == 1
                                        {
                                            held.push(pkt.to_vec());
                                            continue;
                                        }
                                    }
                                    Ok(NetMessage::DeltaSnapshot {
                                        server_tick: 21, ..
                                    }) => {
                                        *seen_d21 = true;
                                    }
                                    _ => {}
                                }
                            }
                            let _ = proxy.send_to(pkt, c1_addr);
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset
                        ) =>
                    {
                        break;
                    }
                    Err(e) => panic!("proxy error: {e}"),
                }
            };

        while server.server_tick < 19 {
            let _ = server.tick_server().unwrap();
            pump_phase2(false, &mut held_chunk2, &mut saw_delta_21);
            let _ = c1.poll_network().unwrap();
            pump_phase2(false, &mut held_chunk2, &mut saw_delta_21);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(c1.last_server_tick, 19);

        // Keyframe tick 20: forward Chunk 1, hold Chunk 2.
        let _ = server.tick_server().unwrap();
        assert_eq!(server.server_tick, 20);
        pump_phase2(true, &mut held_chunk2, &mut saw_delta_21);
        let _ = c1.poll_network().unwrap();
        pump_phase2(true, &mut held_chunk2, &mut saw_delta_21);
        assert_eq!(
            held_chunk2.len(),
            1,
            "proxy must have held StateSnapshot(20) Chunk 2"
        );
        assert_eq!(
            c1.last_server_tick, 19,
            "incomplete keyframe tick 20 must NOT advance last_server_tick or emit ClientAck(20)"
        );

        // Tick 21: move entity 100 and confirm DeltaSnapshot(21, base_tick=19) advances client to tick 21.
        server.sim.entities.get_mut(&100).unwrap().pos.x = 42.5;
        let _ = server.tick_server().unwrap();
        assert_eq!(server.server_tick, 21);
        pump_phase2(true, &mut held_chunk2, &mut saw_delta_21);
        let _ = c1.poll_network().unwrap();
        pump_phase2(true, &mut held_chunk2, &mut saw_delta_21);
        assert!(saw_delta_21, "server must emit DeltaSnapshot(21)");
        assert_eq!(c1.last_server_tick, 21);
        assert!(
            (c1.entities[&100].pos.x - 42.5).abs() < 0.05,
            "DeltaSnapshot(21) must update entity 100 to 42.5"
        );

        // Release held Chunk 2 of tick 20 AFTER DeltaSnapshot(21) advanced last_server_tick to 21.
        for pkt in held_chunk2.drain(..) {
            let _ = proxy.send_to(&pkt, c1_addr);
        }
        let _ = c1.poll_network().unwrap();

        assert_eq!(c1.entities.len(), 51);
        for id in 100..150u32 {
            assert!(
                c1.entities.contains_key(&id),
                "entity {id} missing after delayed Chunk 2"
            );
        }
        assert!(
            (c1.entities[&100].pos.x - 42.5).abs() < 0.05,
            "newer tick-21 pose must not regress when late tick-20 chunk arrives"
        );
        assert!(
            c1.auth_state_at(149, 20).is_some(),
            "late Chunk 2 (server_tick 20 < last_server_tick 21) must still record auth_history"
        );
        server.shutdown();
    }

    #[test]
    fn late_state_snapshot_chunk_after_delta_populates_unupdated_entities() {
        use crate::net_transport::FRAME_HEADER_LEN;
        use std::io::ErrorKind;
        use std::net::{IpAddr, Ipv4Addr, UdpSocket};
        use std::time::Duration;

        let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let mut server = DedicatedServer::bind(loopback, 60.0, 100.0).expect("bind server");
        let server_addr = server.local_addr().unwrap();

        // 60 entities + local player = 61 entities (> 57 deltas/pkt, so DeltaSnapshot splits into 2 packets).
        for id in 100..160u32 {
            server.spawn_entity(ReplicatedEntity {
                id,
                pos: Vec3::new((id - 100) as f32 * 0.5, 0.0, 0.0),
                vel: Vec3::ZERO,
                rot_yaw: 0.0,
                health: 100.0,
            });
        }

        let proxy = UdpSocket::bind(loopback).unwrap();
        proxy.set_nonblocking(true).unwrap();
        let proxy_addr = proxy.local_addr().unwrap();

        let mut c1 = NetSession::new(0, 60.0);
        c1.connect_udp(loopback, proxy_addr).unwrap();
        let c1_addr = c1.local_addr().unwrap();

        let mut buf = [0u8; 4096];
        let mut held_tick_20_chunk2: Vec<Vec<u8>> = Vec::new();
        let mut delta_21_pkts_seen = 0usize;

        let mut pump_proxy = |hold_t20_c2: bool,
                              drop_second_delta21: bool,
                              held: &mut Vec<Vec<u8>>,
                              d21_seen: &mut usize| loop {
            match proxy.recv_from(&mut buf) {
                Ok((n, from)) => {
                    let pkt = &buf[..n];
                    if from == c1_addr {
                        let _ = proxy.send_to(pkt, server_addr);
                    } else {
                        if n > FRAME_HEADER_LEN + 4 {
                            let payload = &pkt[FRAME_HEADER_LEN..n - 4];
                            match NetMessage::decode(payload) {
                                Ok(NetMessage::StateSnapshot {
                                    server_tick: 20,
                                    chunk_idx: 1,
                                    ..
                                }) if hold_t20_c2 => {
                                    held.push(pkt.to_vec());
                                    continue;
                                }
                                Ok(NetMessage::DeltaSnapshot {
                                    server_tick: 21, ..
                                }) if drop_second_delta21 => {
                                    *d21_seen += 1;
                                    if *d21_seen >= 2 {
                                        continue;
                                    }
                                }
                                _ => {}
                            }
                        }
                        let _ = proxy.send_to(pkt, c1_addr);
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset
                    ) =>
                {
                    break;
                }
                Err(e) => panic!("proxy error: {e}"),
            }
        };

        while server.server_tick < 19 {
            pump_proxy(false, false, &mut held_tick_20_chunk2, &mut delta_21_pkts_seen);
            let _ = server.tick_server().unwrap();
            pump_proxy(false, false, &mut held_tick_20_chunk2, &mut delta_21_pkts_seen);
            let _ = c1.poll_network().unwrap();
            pump_proxy(false, false, &mut held_tick_20_chunk2, &mut delta_21_pkts_seen);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(c1.entities.len(), 61);
        assert_eq!(c1.last_server_tick, 19);

        // Move entity 159 (in StateSnapshot Chunk 2 and DeltaSnapshot pkt 2) at tick 20.
        server.sim.entities.get_mut(&159).unwrap().pos.x = 77.0;
        let _ = server.tick_server().unwrap();
        assert_eq!(server.server_tick, 20);
        pump_proxy(true, false, &mut held_tick_20_chunk2, &mut delta_21_pkts_seen);
        let _ = c1.poll_network().unwrap();
        pump_proxy(true, false, &mut held_tick_20_chunk2, &mut delta_21_pkts_seen);
        assert_eq!(held_tick_20_chunk2.len(), 1);
        assert_eq!(c1.last_server_tick, 19);

        // Tick 21: drop DeltaSnapshot(21) packet 2 so entity 159 stays at prev_tick = 19 while
        // DeltaSnapshot(21) packet 1 advances c1.last_server_tick to 21.
        let _ = server.tick_server().unwrap();
        assert_eq!(server.server_tick, 21);
        pump_proxy(true, true, &mut held_tick_20_chunk2, &mut delta_21_pkts_seen);
        let _ = c1.poll_network().unwrap();
        assert_eq!(delta_21_pkts_seen, 2);
        assert_eq!(c1.last_server_tick, 21);
        assert!(
            (c1.entities[&159].pos.x - 29.5).abs() < 0.05,
            "entity 159 should still be at tick-19 pose (29.5) before late Chunk 2 arrives"
        );

        // Now deliver late StateSnapshot(20) Chunk 2 when server_tick (20) < c1.last_server_tick (21).
        for pkt in held_tick_20_chunk2.drain(..) {
            let _ = proxy.send_to(&pkt, c1_addr);
        }
        let _ = c1.poll_network().unwrap();

        assert!(
            (c1.entities[&159].pos.x - 77.0).abs() < 0.05,
            "late StateSnapshot(20) Chunk 2 must update entity 159 (prev_tick=19 <= 20) to 77.0 even though server_tick 20 < last_server_tick 21"
        );
        server.shutdown();
    }
}
