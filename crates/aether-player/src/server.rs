//! ETAS Protocol v11 Tickless Event-Time Authoritative UDP Server & Client for `aether-player`.
//!
//! All live multiplayer networking runs exclusively on `aether_core::etas_net`:
//! - Authenticated `EtasSealedDatagram` v11 wire envelopes (16-byte HMAC-SHA256 tag)
//! - Tickless `C = 4 ms` causal input judging (`judge_input_time`)
//! - Integer-millimeter continuous `EtasTimeline` trajectories (zero float drift)
//! - Append-only `EtasDecisionLog` with SHA-256 deterministic replay digest

use crate::pak_loader::LoadedPak;
use aether_core::{
    ClaimedTime, EtasClientAction, EtasInputPacket, EtasSealedDatagram, EtasServerEngine,
    EtasTimingConfig, EventTime, PosMm, VelMmS, WireTime, ETAS_PROTOCOL_VERSION,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::thread;
use std::time::{Duration, Instant};

/// Generate a fresh random 32-byte session key from the OS RNG (two UUIDv4 values,
/// which `uuid` fills from the operating system's CSPRNG).
pub fn generate_session_key() -> [u8; 32] {
    let mut key = [0u8; 32];
    key[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    key[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    key
}

fn key_to_hex(key: &[u8; 32]) -> String {
    key.iter().map(|b| format!("{b:02x}")).collect()
}

/// Compact ETAS v11 JSON-in-sealed-datagram wire payload.
#[derive(Clone, Debug, Serialize, Deserialize)]
enum EtasWireMessage {
    ClientJoin { player_name: String },
    ServerWelcome {
        protocol_version: u32,
        client_id: u32,
        assigned_entity_id: u32,
        server_time_ns: i64,
    },
    ClientInput {
        packet: EtasInputPacket,
    },
    WorldSnapshot {
        frontier_ns: i64,
        decision_count: usize,
        replay_digest_hex: String,
        entities: Vec<(u32, [f32; 3])>,
    },
    ClientLeave {
        client_id: u32,
    },
}

#[derive(Clone, Debug)]
pub struct DedicatedServerReport {
    pub local_addr: SocketAddr,
    pub spawned_entities: usize,
    pub ticks_executed: u32,
}

#[derive(Clone, Debug)]
pub struct ClientSyncReport {
    pub assigned_entity_id: u32,
    pub connected: bool,
    pub ticks_sent: u32,
    pub packets_processed: usize,
    pub replicated_entities: usize,
    pub final_pos: [f32; 3],
}

/// Live UDP ETAS Protocol v11 tickless authoritative server.
pub struct EtasUdpServer {
    socket: UdpSocket,
    engine: EtasServerEngine,
    session_key: [u8; 32],
    epoch: Instant,
    nonce_counter: u64,
    next_client_id: u32,
    next_entity_id: u32,
    peers: HashMap<SocketAddr, (u32, u32)>,
    entity_ids: Vec<u32>,
    rejected_datagrams: u64,
}

impl EtasUdpServer {
    pub fn bind(bind_addr: SocketAddr, session_key: [u8; 32]) -> Result<Self, String> {
        let socket = UdpSocket::bind(bind_addr)
            .map_err(|e| format!("ETAS UDP bind failed on {bind_addr}: {e}"))?;
        socket
            .set_nonblocking(true)
            .map_err(|e| format!("ETAS UDP set_nonblocking failed: {e}"))?;
        Ok(Self {
            socket,
            engine: EtasServerEngine::new(EtasTimingConfig::STARTING),
            session_key,
            epoch: Instant::now(),
            nonce_counter: 1,
            next_client_id: 1,
            next_entity_id: 100,
            peers: HashMap::new(),
            entity_ids: Vec::new(),
            rejected_datagrams: 0,
        })
    }

    pub fn local_addr(&self) -> Result<SocketAddr, String> {
        self.socket
            .local_addr()
            .map_err(|e| format!("local_addr failed: {e}"))
    }

    pub fn now_ns(&self) -> i64 {
        self.epoch.elapsed().as_nanos().min(i64::MAX as u128) as i64
    }

    pub fn spawn_entity(&mut self, entity_id: u32, pos_meters: [f32; 3]) {
        let t = EventTime::new(self.now_ns());
        self.engine.spawn_entity(
            entity_id,
            t,
            PosMm::from_meters_f32(pos_meters),
            VelMmS::default(),
        );
        if !self.entity_ids.contains(&entity_id) {
            self.entity_ids.push(entity_id);
        }
        if entity_id >= self.next_entity_id {
            self.next_entity_id = entity_id.saturating_add(1);
        }
    }

    #[allow(dead_code)]
    pub fn replay_digest_hex(&self) -> String {
        self.engine.decision_log.replay_digest_hex()
    }

    #[allow(dead_code)]
    pub fn rejected_datagrams(&self) -> u64 {
        self.rejected_datagrams
    }

    fn send_msg(&mut self, to: SocketAddr, msg: &EtasWireMessage) -> Result<(), String> {
        let payload = serde_json::to_vec(msg).map_err(|e| format!("ETAS encode: {e}"))?;
        let nonce = self.nonce_counter;
        self.nonce_counter = self.nonce_counter.wrapping_add(1);
        let sealed = EtasSealedDatagram::seal(&self.session_key, nonce, &payload);
        let _ = self.socket.send_to(&sealed, to);
        Ok(())
    }

    /// Poll all arrived UDP datagrams, judge inputs inside the `C = 4 ms` ETAS window,
    /// resolve in canonical `(J, client, seq)` order, and broadcast integer-mm snapshots.
    pub fn poll_and_resolve(&mut self) -> Result<usize, String> {
        let mut buf = [0u8; 4096];
        let mut processed = 0usize;
        loop {
            match self.socket.recv_from(&mut buf) {
                Ok((len, src)) => {
                    let arrival = WireTime::new(self.now_ns());
                    let Ok((_nonce, payload)) =
                        EtasSealedDatagram::open(&self.session_key, &buf[..len])
                    else {
                        self.rejected_datagrams = self.rejected_datagrams.saturating_add(1);
                        continue;
                    };
                    let Ok(msg) = serde_json::from_slice::<EtasWireMessage>(&payload) else {
                        self.rejected_datagrams = self.rejected_datagrams.saturating_add(1);
                        continue;
                    };
                    processed += 1;
                    match msg {
                        EtasWireMessage::ClientJoin { .. } => {
                            let (client_id, entity_id) =
                                *self.peers.entry(src).or_insert_with(|| {
                                    let cid = self.next_client_id;
                                    self.next_client_id += 1;
                                    let eid = self.next_entity_id;
                                    self.next_entity_id += 1;
                                    (cid, eid)
                                });
                            if !self.entity_ids.contains(&entity_id) {
                                self.spawn_entity(entity_id, [0.0, 0.0, 0.0]);
                            }
                            let welcome = EtasWireMessage::ServerWelcome {
                                protocol_version: ETAS_PROTOCOL_VERSION,
                                client_id,
                                assigned_entity_id: entity_id,
                                server_time_ns: arrival.get(),
                            };
                            let _ = self.send_msg(src, &welcome);
                        }
                        EtasWireMessage::ClientInput { mut packet } => {
                            if let Some(&(cid, eid)) = self.peers.get(&src) {
                                packet.client_id = cid;
                                packet.entity_id = eid;
                                let _ = self.engine.ingest_packet(arrival, packet);
                            }
                        }
                        EtasWireMessage::ClientLeave { .. } => {
                            self.peers.remove(&src);
                        }
                        _ => {}
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }

        let frontier = EventTime::new(self.now_ns());
        let _resolved = self.engine.resolve_up_to(frontier);

        if !self.peers.is_empty() {
            let mut entities = Vec::with_capacity(self.entity_ids.len());
            for &eid in &self.entity_ids {
                if let Some(pos) = self.engine.timeline.sample_entity(eid, frontier) {
                    entities.push((eid, pos.to_meters_f32()));
                }
            }
            let snap = EtasWireMessage::WorldSnapshot {
                frontier_ns: frontier.get(),
                decision_count: self.engine.decision_log.records().len(),
                replay_digest_hex: self.engine.decision_log.replay_digest_hex(),
                entities,
            };
            let peer_addrs: Vec<SocketAddr> = self.peers.keys().copied().collect();
            for addr in peer_addrs {
                let _ = self.send_msg(addr, &snap);
            }
        }

        Ok(processed)
    }
}

/// Live UDP ETAS Protocol v11 client session.
pub struct EtasUdpClient {
    socket: UdpSocket,
    server_addr: SocketAddr,
    session_key: [u8; 32],
    nonce_counter: u64,
    epoch: Instant,
    server_time_offset_ns: i64,
    pub client_id: u32,
    pub local_entity_id: u32,
    pub connected: bool,
    pub seq: u32,
    pub entities: HashMap<u32, [f32; 3]>,
    pub last_replay_digest: String,
}

impl EtasUdpClient {
    pub fn connect(
        server_addr: SocketAddr,
        player_name: &str,
        session_key: [u8; 32],
    ) -> Result<Self, String> {
        let local_bind: SocketAddr = "127.0.0.1:0".parse().map_err(|e| format!("{e}"))?;
        let socket = UdpSocket::bind(local_bind)
            .map_err(|e| format!("ETAS client UDP bind failed: {e}"))?;
        socket
            .set_nonblocking(true)
            .map_err(|e| format!("ETAS client set_nonblocking failed: {e}"))?;
        let mut client = Self {
            socket,
            server_addr,
            session_key,
            nonce_counter: 1,
            epoch: Instant::now(),
            server_time_offset_ns: 0,
            client_id: 0,
            local_entity_id: 0,
            connected: false,
            seq: 0,
            entities: HashMap::new(),
            last_replay_digest: String::new(),
        };
        client.send_msg(&EtasWireMessage::ClientJoin {
            player_name: player_name.to_string(),
        })?;
        Ok(client)
    }

    fn send_msg(&mut self, msg: &EtasWireMessage) -> Result<(), String> {
        let payload = serde_json::to_vec(msg).map_err(|e| format!("ETAS client encode: {e}"))?;
        let nonce = self.nonce_counter;
        self.nonce_counter = self.nonce_counter.wrapping_add(1);
        let sealed = EtasSealedDatagram::seal(&self.session_key, nonce, &payload);
        self.socket
            .send_to(&sealed, self.server_addr)
            .map_err(|e| format!("ETAS client send_to failed: {e}"))?;
        Ok(())
    }

    pub fn send_move_velocity(&mut self, vel_mps: [f32; 3]) -> Result<(), String> {
        self.seq = self.seq.saturating_add(1);
        let local_ns = self.epoch.elapsed().as_nanos().min(i64::MAX as u128) as i64;
        let claimed = ClaimedTime::new(local_ns.saturating_add(self.server_time_offset_ns));
        let pkt = EtasInputPacket {
            client_id: self.client_id,
            entity_id: self.local_entity_id,
            seq: self.seq,
            claimed_time: claimed,
            action: EtasClientAction::Move {
                vel: VelMmS {
                    vx: (vel_mps[0] * 1000.0).round() as i64,
                    vy: (vel_mps[1] * 1000.0).round() as i64,
                    vz: (vel_mps[2] * 1000.0).round() as i64,
                },
            },
        };
        self.send_msg(&EtasWireMessage::ClientInput { packet: pkt })
    }

    pub fn poll(&mut self) -> usize {
        let mut buf = [0u8; 8192];
        let mut count = 0usize;
        loop {
            match self.socket.recv_from(&mut buf) {
                Ok((len, _src)) => {
                    let Ok((_nonce, payload)) =
                        EtasSealedDatagram::open(&self.session_key, &buf[..len])
                    else {
                        continue;
                    };
                    let Ok(msg) = serde_json::from_slice::<EtasWireMessage>(&payload) else {
                        continue;
                    };
                    count += 1;
                    match msg {
                        EtasWireMessage::ServerWelcome {
                            protocol_version,
                            client_id,
                            assigned_entity_id,
                            server_time_ns,
                        } => {
                            if protocol_version == ETAS_PROTOCOL_VERSION {
                                let local_ns =
                                    self.epoch.elapsed().as_nanos().min(i64::MAX as u128) as i64;
                                self.server_time_offset_ns = server_time_ns.saturating_sub(local_ns);
                                self.client_id = client_id;
                                self.local_entity_id = assigned_entity_id;
                                self.connected = true;
                            }
                        }
                        EtasWireMessage::WorldSnapshot {
                            replay_digest_hex,
                            entities,
                            ..
                        } => {
                            self.last_replay_digest = replay_digest_hex;
                            for (eid, pos) in entities {
                                self.entities.insert(eid, pos);
                            }
                        }
                        _ => {}
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        count
    }

    pub fn disconnect(&mut self) {
        let _ = self.send_msg(&EtasWireMessage::ClientLeave {
            client_id: self.client_id,
        });
        self.connected = false;
    }
}

/// Run the dedicated server. `session_key` of `None` generates a random key and prints it.
pub fn run_dedicated_server(
    bind_addr: SocketAddr,
    session_key: Option<[u8; 32]>,
    pak: Option<&LoadedPak>,
    smoke_frames: Option<u32>,
) -> Result<DedicatedServerReport, String> {
    let session_key = match session_key {
        Some(k) => k,
        None => {
            let k = generate_session_key();
            println!(
                "aether-player: no session key supplied; generated random key. Clients must connect with --session-key-hex {} (or AETHER_SESSION_KEY)",
                key_to_hex(&k)
            );
            k
        }
    };
    let mut server = EtasUdpServer::bind(bind_addr, session_key)?;
    let local_addr = server.local_addr()?;

    let mut spawned_entities = 0usize;
    if let Some(loaded) = pak {
        for ent in loaded.scene.entities.values() {
            let explicit_rep = ent.network.as_ref().is_some_and(|r| r.replicated);
            if !explicit_rep && ent.mesh.is_none() && ent.parent.is_none() {
                continue;
            }
            let eid = u32::try_from(ent.id.0).unwrap_or(1).max(1);
            let pos = [
                ent.world_matrix[3][0],
                ent.world_matrix[3][1],
                ent.world_matrix[3][2],
            ];
            server.spawn_entity(eid, pos);
            spawned_entities += 1;
        }
    }

    if let Some(target_loops) = smoke_frames {
        for _ in 0..target_loops {
            let _ = server.poll_and_resolve()?;
            thread::sleep(Duration::from_millis(4));
        }
        return Ok(DedicatedServerReport {
            local_addr,
            spawned_entities,
            ticks_executed: target_loops,
        });
    }

    println!(
        "aether-player ETAS v{} tickless server listening on {} (entities={})",
        ETAS_PROTOCOL_VERSION, local_addr, spawned_entities
    );
    loop {
        server.poll_and_resolve()?;
        thread::sleep(Duration::from_millis(2));
    }
}

/// Connect to an authoritative ETAS Protocol v11 `aether-player --dedicated-server` over UDP.
pub fn run_client_connect_session(
    server_addr: SocketAddr,
    player_name: &str,
    inputs: u32,
    session_key: [u8; 32],
) -> Result<ClientSyncReport, String> {
    let mut client = EtasUdpClient::connect(server_addr, player_name, session_key)?;
    let mut packets_processed = 0usize;
    let deadline = Instant::now() + Duration::from_millis(1500);
    while !client.connected && Instant::now() < deadline {
        packets_processed += client.poll();
        thread::sleep(Duration::from_millis(4));
    }

    let target_inputs = inputs.max(1);
    for _ in 1..=target_inputs {
        client.send_move_velocity([5.0, 0.0, 1.25])?;
        packets_processed += client.poll();
        thread::sleep(Duration::from_millis(6));
    }

    for _ in 0..6 {
        packets_processed += client.poll();
        thread::sleep(Duration::from_millis(5));
    }

    let final_pos = client
        .entities
        .get(&client.local_entity_id)
        .copied()
        .unwrap_or([0.0; 3]);
    let report = ClientSyncReport {
        assigned_entity_id: client.local_entity_id,
        connected: client.connected,
        ticks_sent: target_inputs,
        packets_processed,
        replicated_entities: client.entities.len(),
        final_pos,
    };
    client.disconnect();
    Ok(report)
}

#[allow(dead_code)]
pub fn run_client_connect_smoke(
    server_addr: SocketAddr,
    player_name: &str,
    ticks: u32,
    session_key: [u8; 32],
) -> Result<u32, String> {
    let report = run_client_connect_session(server_addr, player_name, ticks, session_key)?;
    Ok(report.ticks_sent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::parse_session_key_hex;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };

    const TEST_KEY: [u8; 32] = [0x11; 32];
    const OTHER_KEY: [u8; 32] = [0x22; 32];

    #[test]
    fn client_with_wrong_session_key_is_rejected() {
        let bind_addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let mut srv = EtasUdpServer::bind(bind_addr, TEST_KEY).expect("bind");
        let addr = srv.local_addr().expect("addr");
        let mut bad = EtasUdpClient::connect(addr, "Mallory", OTHER_KEY).expect("connect");
        let mut good = EtasUdpClient::connect(addr, "Alice", TEST_KEY).expect("connect");
        for _ in 0..50 {
            let _ = srv.poll_and_resolve();
            bad.poll();
            good.poll();
            thread::sleep(Duration::from_millis(4));
        }
        assert!(good.connected, "client with the right key must join");
        assert!(!bad.connected, "client with a different key must not be welcomed");
        assert!(srv.rejected_datagrams() >= 1, "server must count the forged join");
    }

    #[test]
    fn generated_session_keys_are_random() {
        assert_ne!(generate_session_key(), generate_session_key());
        assert_ne!(generate_session_key(), [0u8; 32]);
    }

    #[test]
    fn session_key_hex_parsing_is_strict() {
        let good = "ab".repeat(32);
        assert_eq!(parse_session_key_hex(&good).unwrap().as_bytes(), &[0xab; 32]);
        assert_eq!(parse_session_key_hex(&good).unwrap().to_hex(), good);
        assert!(parse_session_key_hex("").unwrap_err().contains("length"));
        assert!(parse_session_key_hex(&"ab".repeat(31)).unwrap_err().contains("length"));
        assert!(parse_session_key_hex(&"ab".repeat(33)).unwrap_err().contains("length"));
        let bad = format!("{}zz", "ab".repeat(31));
        assert!(parse_session_key_hex(&bad).unwrap_err().contains("hexadecimal"));
    }

    #[test]
    fn dedicated_server_and_client_handshake_roundtrip() {
        let bind_addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let mut srv = EtasUdpServer::bind(bind_addr, TEST_KEY).expect("bind ETAS server");
        srv.spawn_entity(500, [2.0, 0.5, -1.0]);
        let addr = srv.local_addr().expect("server addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = stop.clone();
        let handle = thread::spawn(move || {
            while !stop_srv.load(Ordering::Relaxed) {
                let _ = srv.poll_and_resolve();
                thread::sleep(Duration::from_millis(2));
            }
            srv.replay_digest_hex()
        });

        let report = run_client_connect_session(addr, "EtasTester", 6, TEST_KEY).expect("ETAS client sync");
        stop.store(true, Ordering::Relaxed);
        let digest = handle.join().expect("server join");

        assert!(report.connected, "client must receive ETAS v11 ServerWelcome");
        assert!(report.assigned_entity_id > 0, "server must assign entity id");
        assert!(report.packets_processed >= 1, "client must process snapshots");
        assert!(report.replicated_entities >= 1, "client must replicate entities");
        assert_eq!(digest.len(), 64, "ETAS decision log must emit 64-hex SHA-256 digest");
    }

    #[test]
    fn two_clients_replicate_movement_through_dedicated_server() {
        let bind_addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let mut srv = EtasUdpServer::bind(bind_addr, TEST_KEY).expect("bind ETAS server");
        let addr = srv.local_addr().expect("server addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = stop.clone();
        let handle = thread::spawn(move || {
            while !stop_srv.load(Ordering::Relaxed) {
                let _ = srv.poll_and_resolve();
                thread::sleep(Duration::from_millis(2));
            }
        });

        let mut c1 = EtasUdpClient::connect(addr, "Alpha", TEST_KEY).expect("c1 connect");
        let mut c2 = EtasUdpClient::connect(addr, "Bravo", TEST_KEY).expect("c2 connect");

        let deadline = Instant::now() + Duration::from_millis(1500);
        while (!c1.connected || !c2.connected) && Instant::now() < deadline {
            let _ = c1.poll();
            let _ = c2.poll();
            thread::sleep(Duration::from_millis(3));
        }
        assert!(c1.connected && c2.connected, "both ETAS clients connected");

        for _ in 0..10 {
            c1.send_move_velocity([6.0, 0.0, 0.0]).expect("c1 move");
            c2.send_move_velocity([0.0, 0.0, 0.0]).expect("c2 idle");
            let _ = c1.poll();
            let _ = c2.poll();
            thread::sleep(Duration::from_millis(8));
        }
        for _ in 0..8 {
            let _ = c1.poll();
            let _ = c2.poll();
            thread::sleep(Duration::from_millis(5));
        }

        let c1_id = c1.local_entity_id;
        let seen_by_c2 = c2.entities.get(&c1_id).copied();
        c1.disconnect();
        c2.disconnect();
        stop.store(true, Ordering::Relaxed);
        handle.join().expect("server join");

        let remote_pos = seen_by_c2.expect("client 2 must receive client 1 in ETAS snapshot");
        assert!(
            remote_pos[0] > 0.05,
            "client 2 must observe client 1 movement on +X via ETAS timeline, got {:?}",
            remote_pos
        );
    }

    #[test]
    fn etas_udp_rejects_tampered_datagrams() {
        let bind_addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let mut srv = EtasUdpServer::bind(bind_addr, TEST_KEY).expect("bind ETAS server");
        let addr = srv.local_addr().expect("server addr");
        let raw_sock = UdpSocket::bind("127.0.0.1:0").expect("raw sock");
        let _ = raw_sock.send_to(b"TAMPERED_GARBAGE_PACKET", addr);
        thread::sleep(Duration::from_millis(10));
        let _ = srv.poll_and_resolve();
        assert!(srv.rejected_datagrams() >= 1, "ETAS v11 must reject unauthenticated datagrams");
    }
}
