//! Unified ETAS v12 Dedicated Server & Client runner for `aether-player`.
//!
//! `--dedicated-server`, `--host` (listen server), windowed `--connect`, and headless
//! `--connect --smoke-frames` all speak the single encrypted, fixed-tick, whole-game-state
//! ETAS v12 protocol (`aether_core::etas_net`) over the pluggable `EtasTransport` trait.

use crate::pak_loader::LoadedPak;
use aether_core::etas_net::{
    make_etas_world_object, EtasClient, EtasClientConfig, EtasServer, EtasServerConfig,
    UdpTransport, ETAS_PROTOCOL_VERSION,
};
use aether_core::net_crypto::random_bytes_32;
use aether_core::net_replication::{
    ClientRpc, InventoryTx, PlayerInputCmd, ReplicatedInventory,
};
use glam::Vec3;
use serde_json::json;
use std::net::SocketAddr;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

/// Generate a fresh random 32-byte session key from the OS CSPRNG (`getrandom`).
pub fn generate_session_key() -> [u8; 32] {
    random_bytes_32()
}

pub fn key_to_hex(key: &[u8; 32]) -> String {
    key.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Clone, Debug)]
pub struct DedicatedServerReport {
    pub local_addr: SocketAddr,
    pub spawned_entities: usize,
    pub ticks_executed: u32,
    pub world_hash_hex: String,
    pub tick_cost_us_mean: f64,
    pub tick_cost_us_p95: f64,
}

#[derive(Clone, Debug)]
pub struct ClientSyncReport {
    pub assigned_entity_id: u32,
    pub connected: bool,
    pub ticks_sent: u32,
    pub packets_processed: usize,
    pub replicated_entities: usize,
    pub final_pos: [f32; 3],
    pub world_hash_hex: String,
    pub late_join_ms: f64,
    pub tx_bps: f64,
    pub rx_bps: f64,
}

/// Run the authoritative ETAS v12 dedicated server over `UdpTransport`.
/// `session_key` of `None` generates a random CSPRNG key and prints it once to stdout.
/// Server authority is ON by default (`allow_client_world_rpcs == false`).
pub fn run_dedicated_server(
    bind_addr: SocketAddr,
    session_key: Option<[u8; 32]>,
    allow_client_world_rpcs: bool,
    pak: Option<&LoadedPak>,
    smoke_frames: Option<u32>,
    freeze_at_tick: Option<u32>,
    report_json: Option<&Path>,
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

    let transport = UdpTransport::bind(bind_addr)
        .map_err(|e| format!("ETAS v{ETAS_PROTOCOL_VERSION} dedicated server bind failed on {bind_addr}: {e}"))?;
    let local_addr = transport
        .local_addr()
        .map_err(|e| format!("local_addr failed: {e}"))?;
    let mut cfg = EtasServerConfig::dedicated(session_key);
    cfg.allow_client_world_rpcs = allow_client_world_rpcs;
    let mut server = EtasServer::new(transport, cfg);
    println!(
        "aether-player dedicated-server: ETAS v{ETAS_PROTOCOL_VERSION} listening on {local_addr} --server-pub-hex {}",
        key_to_hex(&server.static_public_key())
    );
    server
        .world
        .inventories
        .insert(1, ReplicatedInventory::new_shared(1, 24));
    // Seed starting shared container supply authoritatively on the server.
    let _ = server.submit_authoritative_rpc(ClientRpc::InventoryTransaction(InventoryTx::AddItem {
        container_id: 1,
        slot: 0,
        item_def_id: 101,
        count: 50,
        durability_q: 1000,
    }));

    let mut spawned_entities = 0usize;
    if let Some(loaded) = pak {
        for ent in loaded.scene.entities.values() {
            let explicit_rep = ent.network.as_ref().is_some_and(|r| r.replicated);
            if !explicit_rep && ent.mesh.is_none() && ent.parent.is_none() {
                continue;
            }
            let obj_id = ent.id.0.max(1);
            let pos = Vec3::new(
                ent.world_matrix[3][0],
                ent.world_matrix[3][1],
                ent.world_matrix[3][2],
            );
            server
                .world
                .world_objects
                .insert(obj_id, make_etas_world_object(obj_id, 0, 1, 1, pos));
            spawned_entities += 1;
        }
    }

    if let Some(target_ticks) = smoke_frames {
        let tick_dur = Duration::from_secs_f64(1.0 / 60.0);
        for _ in 0..target_ticks {
            let t0 = Instant::now();
            server.tick_once();
            if let Some(rem) = tick_dur.checked_sub(t0.elapsed()) {
                thread::sleep(rem.min(Duration::from_millis(8)));
            }
        }
        server.flush_weather_now();
        for _ in 0..10 {
            server.pump_network_only();
            thread::sleep(Duration::from_millis(2));
        }
        let perf = server.perf_stats();
        let report = DedicatedServerReport {
            local_addr,
            spawned_entities,
            ticks_executed: target_ticks,
            world_hash_hex: server.world.world_hash_hex(),
            tick_cost_us_mean: perf.tick_cost_us_mean,
            tick_cost_us_p95: perf.tick_cost_us_p95,
        };
        if let Some(path) = report_json {
            let bw = server.bandwidth_stats();
            let payload = json!({
                "role": "dedicated_server",
                "protocol": format!("ETAS v{ETAS_PROTOCOL_VERSION}"),
                "ticks_executed": report.ticks_executed,
                "spawned_entities": report.spawned_entities,
                "actor_count": server.world.actors.len(),
                "object_count": server.world.world_objects.len(),
                "world_hash_hex": report.world_hash_hex,
                "replay_digest_hex": server.replay_digest_hex(),
                "tick_cost_us_mean": perf.tick_cost_us_mean,
                "tick_cost_us_p95": perf.tick_cost_us_p95,
                "tick_cost_us_max": perf.tick_cost_us_max,
                "tx_bps": bw.tx_bytes_per_sec(),
                "rx_bps": bw.rx_bytes_per_sec(),
            });
            let _ = std::fs::write(path, serde_json::to_string_pretty(&payload).unwrap_or_default());
        }
        return Ok(report);
    }

    println!(
        "aether-player ETAS v{ETAS_PROTOCOL_VERSION} encrypted dedicated server listening on {} (60 Hz tick, authority={}, server_pub={}, seeded_objects={})",
        local_addr,
        !allow_client_world_rpcs,
        key_to_hex(&server.static_public_key()),
        spawned_entities
    );
    let tick_dur = Duration::from_secs_f64(1.0 / 60.0);
    let mut frozen = false;
    let mut last_resend = Instant::now();
    loop {
        let t0 = Instant::now();
        if let Some(target_tick) = freeze_at_tick {
            if server.server_tick >= target_tick {
                if !frozen {
                    server.flush_weather_now();
                    frozen = true;
                    last_resend = Instant::now();
                } else {
                    server.pump_network_only();
                    if last_resend.elapsed() >= Duration::from_millis(150) {
                        server.resend_actor_snapshots();
                        last_resend = Instant::now();
                    }
                }
            } else {
                server.tick_once();
            }
        } else {
            server.tick_once();
        }
        if let Some(rem) = tick_dur.checked_sub(t0.elapsed()) {
            thread::sleep(rem);
        }
    }
}

/// Connect to an authoritative ETAS v12 server over `UdpTransport` (`0.0.0.0:0` bind — works across LAN/WAN).
pub fn run_client_connect_session(
    server_addr: SocketAddr,
    player_name: &str,
    inputs: u32,
    session_key: [u8; 32],
    expected_server_pub: Option<[u8; 32]>,
    report_json: Option<&Path>,
) -> Result<ClientSyncReport, String> {
    let bind_addr: SocketAddr = if server_addr.is_ipv6() {
        "[::]:0".parse().unwrap()
    } else {
        "0.0.0.0:0".parse().unwrap()
    };
    let mut transport = UdpTransport::bind(bind_addr)
        .map_err(|e| format!("ETAS v{ETAS_PROTOCOL_VERSION} client UDP bind failed: {e}"))?;
    let server_peer = transport.register_peer(server_addr);
    let mut client = EtasClient::connect(
        transport,
        server_peer,
        EtasClientConfig {
            session_key,
            expected_server_pub,
            player_name: player_name.to_string(),
            resume_token: None,
        },
    );

    let mut packets_processed = 0usize;
    let deadline = Instant::now() + Duration::from_millis(2000);
    while !client.is_connected() && Instant::now() < deadline {
        packets_processed += client.poll();
        thread::sleep(Duration::from_millis(4));
    }

    let target_inputs = inputs.max(1);
    for tick in 1..=target_inputs {
        client.send_input(PlayerInputCmd {
            tick,
            move_x: 0.8,
            move_z: 0.2,
            ..Default::default()
        });
        packets_processed += client.poll();
        thread::sleep(Duration::from_millis(8));
    }

    for _ in 0..10 {
        packets_processed += client.poll();
        thread::sleep(Duration::from_millis(5));
    }

    let final_pos = client
        .world
        .actors
        .get(&client.local_entity_id)
        .map_or([0.0; 3], |a| a.pos_m().to_array());
    let bw = client.bandwidth_stats();
    let report = ClientSyncReport {
        assigned_entity_id: client.local_entity_id,
        connected: client.is_connected(),
        ticks_sent: target_inputs,
        packets_processed,
        replicated_entities: client.world.actors.len(),
        final_pos,
        world_hash_hex: client.world_hash_hex(),
        late_join_ms: client
            .late_join_stats
            .map_or(0.0, |s| s.total_late_join_ms),
        tx_bps: bw.tx_bytes_per_sec(),
        rx_bps: bw.rx_bytes_per_sec(),
    };
    if let Some(path) = report_json {
        let payload = json!({
            "role": "client_headless",
            "protocol": format!("ETAS v{ETAS_PROTOCOL_VERSION}"),
            "player_name": player_name,
            "connected": report.connected,
            "assigned_entity_id": report.assigned_entity_id,
            "replicated_entities": report.replicated_entities,
            "world_hash_hex": report.world_hash_hex,
            "late_join_ms": report.late_join_ms,
            "tx_bps": report.tx_bps,
            "rx_bps": report.rx_bps,
        });
        let _ = std::fs::write(path, serde_json::to_string_pretty(&payload).unwrap_or_default());
    }
    client.disconnect();
    Ok(report)
}

/// Deterministic scripted actions for automated two-windowed-players verification
/// under strict server authority (`allow_client_world_rpcs == false`).
pub fn scripted_frame_actions(role: &str, frame_idx: u32) -> (f32, f32, Vec<ClientRpc>) {
    let mut rpcs = Vec::new();
    match role {
        "host" => {
            let mx = if (40..100).contains(&frame_idx) { 0.8 } else { 0.0 };
            let mz = if (100..140).contains(&frame_idx) { 0.6 } else { 0.0 };
            if frame_idx == 50 {
                for i in 1..=10u64 {
                    rpcs.push(ClientRpc::PlaceWorldObject(make_etas_world_object(
                        1000 + i,
                        0,
                        1,
                        1,
                        Vec3::new((i as f32) * 2.0, 0.0, -3.0),
                    )));
                }
            }
            if frame_idx == 80 {
                rpcs.push(ClientRpc::InventoryTransaction(InventoryTx::AddItem {
                    container_id: 1,
                    slot: 0,
                    item_def_id: 101,
                    count: 25,
                    durability_q: 1000,
                }));
            }
            if frame_idx == 110 {
                rpcs.push(ClientRpc::SetWeather {
                    preset_id: 3,
                    rain_q: 7200,
                    fog_q: 1800,
                    wind_speed_cms: 950,
                    weather_seed: 4242,
                });
            }
            if frame_idx == 130 {
                rpcs.push(ClientRpc::DestroyWorldObject { object_id: 1005 });
            }
            (mx, mz, rpcs)
        }
        "p1" => {
            let mx = if (40..100).contains(&frame_idx) { 0.8 } else { 0.0 };
            let mz = if (100..140).contains(&frame_idx) { 0.6 } else { 0.0 };
            if frame_idx == 50 {
                for i in 1..=10u64 {
                    rpcs.push(ClientRpc::PlaceWorldObject(make_etas_world_object(
                        1000 + i,
                        0,
                        1,
                        1,
                        Vec3::new((i as f32) * 2.0, 0.0, -3.0),
                    )));
                }
            }
            if frame_idx == 80 {
                rpcs.push(ClientRpc::InventoryTransaction(InventoryTx::MoveItem {
                    src_container: 1,
                    src_slot: 0,
                    dst_container: 1,
                    dst_slot: 2,
                    count: 10,
                }));
            }
            if frame_idx == 130 {
                rpcs.push(ClientRpc::DestroyWorldObject { object_id: 1005 });
            }
            (mx, mz, rpcs)
        }
        "p2" => {
            let mx = if (40..100).contains(&frame_idx) { -0.6 } else { 0.0 };
            let mz = if (100..140).contains(&frame_idx) { 0.8 } else { 0.0 };
            if frame_idx == 60 {
                for i in 1..=10u64 {
                    rpcs.push(ClientRpc::PlaceWorldObject(make_etas_world_object(
                        2000 + i,
                        0,
                        2,
                        2,
                        Vec3::new(-(i as f32) * 2.0, 0.0, 3.0),
                    )));
                }
            }
            if frame_idx == 95 {
                rpcs.push(ClientRpc::InventoryTransaction(InventoryTx::MoveItem {
                    src_container: 1,
                    src_slot: 0,
                    dst_container: 1,
                    dst_slot: 1,
                    count: 10,
                }));
            }
            if frame_idx == 135 {
                rpcs.push(ClientRpc::DestroyWorldObject { object_id: 2003 });
            }
            (mx, mz, rpcs)
        }
        _ => (0.0, 0.0, rpcs),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::parse_session_key_hex;
    use std::net::UdpSocket;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };

    const TEST_KEY: [u8; 32] = [0x11; 32];
    const OTHER_KEY: [u8; 32] = [0x22; 32];

    #[test]
    fn client_with_wrong_session_key_is_rejected() {
        let bind_addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let transport = UdpTransport::bind(bind_addr).unwrap();
        let addr = transport.local_addr().unwrap();
        let mut srv = EtasServer::new(transport, EtasServerConfig::dedicated(TEST_KEY));
        let mut bad_t = UdpTransport::bind("0.0.0.0:0".parse().unwrap()).unwrap();
        let bad_peer = bad_t.register_peer(addr);
        let mut bad = EtasClient::connect(
            bad_t,
            bad_peer,
            EtasClientConfig {
                session_key: OTHER_KEY,
                expected_server_pub: None,
                player_name: "Mallory".to_string(),
                resume_token: None,
            },
        );
        let mut good_t = UdpTransport::bind("0.0.0.0:0".parse().unwrap()).unwrap();
        let good_peer = good_t.register_peer(addr);
        let mut good = EtasClient::connect(
            good_t,
            good_peer,
            EtasClientConfig {
                session_key: TEST_KEY,
                expected_server_pub: Some(srv.static_public_key()),
                player_name: "Alice".to_string(),
                resume_token: None,
            },
        );
        for _ in 0..40 {
            srv.tick_once();
            bad.poll();
            good.poll();
            thread::sleep(Duration::from_millis(3));
        }
        assert!(good.is_connected(), "client with right key must join");
        assert!(!bad.is_connected(), "client with wrong key must be rejected");
        assert!(srv.perf_stats().handshake_rejections >= 1);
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
        assert!(parse_session_key_hex(&"ab".repeat(31))
            .unwrap_err()
            .contains("length"));
        assert!(parse_session_key_hex(&"ab".repeat(33))
            .unwrap_err()
            .contains("length"));
        let bad = format!("{}zz", "ab".repeat(31));
        assert!(parse_session_key_hex(&bad)
            .unwrap_err()
            .contains("hexadecimal"));
    }

    #[test]
    fn dedicated_server_and_client_handshake_roundtrip() {
        let bind_addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let transport = UdpTransport::bind(bind_addr).unwrap();
        let addr = transport.local_addr().unwrap();
        let mut srv = EtasServer::new(transport, EtasServerConfig::dedicated(TEST_KEY));
        srv.world.world_objects.insert(
            500,
            make_etas_world_object(500, 0, 1, 1, Vec3::new(2.0, 0.5, -1.0)),
        );
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = stop.clone();
        let handle = thread::spawn(move || {
            while !stop_srv.load(Ordering::Relaxed) {
                srv.tick_once();
                thread::sleep(Duration::from_millis(4));
            }
            srv.world.world_hash_hex()
        });

        let report = run_client_connect_session(addr, "EtasTester", 6, TEST_KEY, None, None)
            .expect("client sync");
        stop.store(true, Ordering::Relaxed);
        let server_hash = handle.join().unwrap();

        assert!(report.connected, "client must complete ETAS v12 encrypted handshake");
        assert!(report.assigned_entity_id > 0);
        assert!(report.packets_processed >= 1);
        assert!(report.replicated_entities >= 1);
        assert_eq!(server_hash.len(), 64);
    }

    #[test]
    fn two_clients_replicate_movement_and_game_state_through_dedicated_server() {
        let bind_addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let transport = UdpTransport::bind(bind_addr).unwrap();
        let addr = transport.local_addr().unwrap();
        let cfg = EtasServerConfig::dedicated(TEST_KEY);
        let mut srv = EtasServer::new(transport, cfg);
        srv.world
            .inventories
            .insert(1, ReplicatedInventory::new_shared(1, 16));
        srv.submit_authoritative_rpc(ClientRpc::InventoryTransaction(InventoryTx::AddItem {
            container_id: 1,
            slot: 0,
            item_def_id: 55,
            count: 10,
            durability_q: 1000,
        }))
        .unwrap();

        let mut t1 = UdpTransport::bind("0.0.0.0:0".parse().unwrap()).unwrap();
        let p1 = t1.register_peer(addr);
        let mut c1 = EtasClient::connect(
            t1,
            p1,
            EtasClientConfig {
                session_key: TEST_KEY,
                expected_server_pub: Some(srv.static_public_key()),
                player_name: "Alpha".to_string(),
                resume_token: None,
            },
        );
        let mut t2 = UdpTransport::bind("0.0.0.0:0".parse().unwrap()).unwrap();
        let p2 = t2.register_peer(addr);
        let mut c2 = EtasClient::connect(
            t2,
            p2,
            EtasClientConfig {
                session_key: TEST_KEY,
                expected_server_pub: Some(srv.static_public_key()),
                player_name: "Bravo".to_string(),
                resume_token: None,
            },
        );

        for _ in 0..40 {
            srv.tick_once();
            c1.poll();
            c2.poll();
            if c1.is_connected() && c2.is_connected() {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert!(c1.is_connected() && c2.is_connected());

        for tick in 1..=15u32 {
            c1.send_input(PlayerInputCmd {
                tick,
                move_x: 1.0,
                ..Default::default()
            });
            c2.send_input(PlayerInputCmd {
                tick,
                move_z: 1.0,
                ..Default::default()
            });
            if tick == 5 {
                c1.send_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
                    701,
                    0,
                    1,
                    1,
                    Vec3::new(3.0, 0.0, 0.0),
                )));
                c1.send_rpc(ClientRpc::InventoryTransaction(InventoryTx::MoveItem {
                    src_container: 1,
                    src_slot: 0,
                    dst_container: 1,
                    dst_slot: 1,
                    count: 4,
                }));
            }
            srv.tick_once();
            c1.poll();
            c2.poll();
            thread::sleep(Duration::from_millis(2));
        }

        srv.flush_weather_now();
        for _ in 0..20 {
            srv.pump_network_only();
            c1.poll();
            c2.poll();
            thread::sleep(Duration::from_millis(2));
        }

        let c1_pos_on_c2 = c2
            .world
            .actors
            .get(&c1.local_entity_id)
            .expect("c2 must replicate c1")
            .pos_m();
        assert!(
            c1_pos_on_c2.x > 0.5,
            "c2 must observe c1 movement, got {c1_pos_on_c2:?}"
        );
        assert!(c2.world.world_objects.contains_key(&701));
        assert_eq!(c2.world.inventories[&1].total_item_count(55), 10);
        assert_eq!(c1.world_hash(), srv.world.world_hash());
        assert_eq!(c2.world_hash(), srv.world.world_hash());
    }

    #[test]
    fn etas_v12_rejects_tampered_datagrams() {
        let bind_addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let transport = UdpTransport::bind(bind_addr).unwrap();
        let addr = transport.local_addr().unwrap();
        let mut srv = EtasServer::new(transport, EtasServerConfig::dedicated(TEST_KEY));
        let raw_sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        let _ = raw_sock.send_to(b"TAMPERED_GARBAGE_PACKET", addr);
        thread::sleep(Duration::from_millis(10));
        srv.tick_once();
        assert!(srv.perf_stats().rejected_packets >= 1);
    }
}
