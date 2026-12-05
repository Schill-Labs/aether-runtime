//! End-to-end networking integration proofs & adversarial challenger suite for **ETAS v12**
//! (`aether_core::etas_net`) over pluggable `EtasTransport` backends.
//!
//! Covers:
//! 1. Dedicated ETAS v12 server (server authority ON by default) + 4 headless clients at 150 ms
//!    RTT & 5% packet loss: movement, 1,000 placed & 400 destroyed client-owned objects, inventory
//!    transfers, authoritative weather/clock/flags/quests, vehicle seats, AI, lag-comp hit check
//!    from valid pawn origin, disconnect & rejoin of Client 4, and 5-way bit-exact world hash
//!    match + ETAS replay digest.
//! 2. Late join into a world with 10,000 changed static objects (`lz4_flex` columnar snapshot +
//!    live mid-transfer deltas) measured on both synthetic regular grid and realistic varied
//!    objects, on LAN (0 ms) and WAN (150 ms RTT / 5% loss).
//! 3. Identical deterministic listen-server session (authority ON) over `UdpTransport` vs
//!    `InMemoryTransport` producing bit-exact identical world hashes.
//! 4. Listen server + 3 remote UDP clients world-hash convergence.
//! 5. ETAS v11 client cleanly rejected by ETAS v12 server.
//! 6. Distance relevancy culling and owner-only private container/component isolation.
//! 7. Adversarial security & challenger suite:
//!    - All 6 closed RPC authority holes under shipped defaults (`allow_client_world_rpcs = false`)
//!    - Forged session token with shared `session_key` cannot hijack or escalate privileges
//!    - Active MITM holding shared `session_key` fails against pinned `expected_server_pub`
//!    - Stateless cookie retry DoS & anti-amplification (zero half-open state, reply < hello)
//!    - Speed-hack input flood capped by server input token bucket
//!    - ETAS judge verdicts govern moves, `out_of_play` voiding, and 200 ms rewind clamping
//!    - 1170-byte EOS P2P MTU dynamic chunking over `InMemoryTransport`
//!    - 20% packet loss + 15% reorder convergence and vehicle-seat release on disconnect.

use aether_core::etas_net::{
    encode_etas_hello_with_cookie, encode_etas_hello_with_version, make_etas_world_object,
    EtasClient, EtasClientConfig, EtasServer, EtasServerConfig, EtasTransport, EtasTransportEvent,
    EventTime, InMemoryNetwork, SimulatedUdpTransport, TransportChannelHint, UdpTransport,
};
use aether_core::net_crypto::{random_bytes_32, SessionToken, TOKEN_ROLE_PRIVILEGED};
use aether_core::net_replication::{
    meters_to_mm, mm_to_meters, ClientRpc, ComponentReplicationDef, FlagValue, InventoryTx,
    PlayerInputCmd, QuestReplicaState, ReplicatedAi, ReplicatedInventory, ReplicatedVehicle,
    WorldObjectRecord, WORLD_OBJ_FLAG_ALIVE,
};
use aether_core::net_sim::NetConditionProfile;
use glam::Vec3;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn lo() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
}

fn client_cfg(
    session_key: [u8; 32],
    expected_server_pub: Option<[u8; 32]>,
    name: impl Into<String>,
    resume_token: Option<SessionToken>,
) -> EtasClientConfig {
    EtasClientConfig {
        session_key,
        expected_server_pub,
        player_name: name.into(),
        resume_token,
    }
}

fn connect_udp_client(
    srv_addr: SocketAddr,
    cfg: EtasClientConfig,
) -> EtasClient<UdpTransport> {
    let mut t = UdpTransport::bind(lo()).unwrap();
    let srv_peer = t.register_peer(srv_addr);
    EtasClient::connect(t, srv_peer, cfg)
}

fn connect_sim_client(
    srv_addr: SocketAddr,
    profile: NetConditionProfile,
    cfg: EtasClientConfig,
) -> EtasClient<SimulatedUdpTransport> {
    let mut t = SimulatedUdpTransport::bind(lo(), profile).unwrap();
    let srv_peer = t.register_peer(srv_addr);
    EtasClient::connect(t, srv_peer, cfg)
}

fn pump_all<S: EtasTransport, C: EtasTransport>(
    srv: &mut EtasServer<S>,
    clients: &mut [EtasClient<C>],
    advance_sim: bool,
) {
    if advance_sim {
        srv.tick_once();
    } else {
        srv.pump_network_only();
    }
    for c in clients.iter_mut() {
        c.poll();
    }
}

fn settle_until_synced<S: EtasTransport, C: EtasTransport>(
    srv: &mut EtasServer<S>,
    clients: &mut [EtasClient<C>],
    max_wait: Duration,
) -> bool {
    srv.flush_weather_now();
    let start = Instant::now();
    let mut last_flush = Instant::now();
    while start.elapsed() < max_wait {
        pump_all(srv, clients, false);
        let srv_hash = srv.world.world_hash();
        let all_match = clients.iter().all(|c| {
            c.is_connected() && !c.has_pending_reliable() && c.world_hash() == srv_hash
        });
        if all_match && srv.all_clients_idle() {
            return true;
        }
        if last_flush.elapsed() >= Duration::from_millis(300) {
            srv.resend_actor_snapshots();
            last_flush = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    false
}

#[test]
fn dedicated_server_four_clients_150ms_5pct_loss_world_hash_match() {
    let key = random_bytes_32();
    let srv_profile = NetConditionProfile::wan_150ms_5pct(1001);
    // Shipped authoritative default: allow_client_world_rpcs == false!
    let mut cfg = EtasServerConfig::dedicated(key);
    assert!(!cfg.allow_client_world_rpcs);
    cfg.interest_radius_m = 600.0;

    let mut srv = EtasServer::new(SimulatedUdpTransport::bind(lo(), srv_profile).unwrap(), cfg);
    let srv_addr = srv.transport().local_addr().unwrap();
    let srv_pub = srv.static_public_key();

    // Seed shared world inventories (containers 1 & 2), a 4-seat vehicle, and 2 AI entities.
    srv.world
        .inventories
        .insert(1, ReplicatedInventory::new_shared(1, 24));
    srv.world
        .inventories
        .insert(2, ReplicatedInventory::new_shared(2, 24));
    srv.world
        .vehicles
        .insert(10, ReplicatedVehicle::new(10, 1, Vec3::new(3.0, 0.0, 1.5), 4));
    srv.world
        .ai_entities
        .insert(201, ReplicatedAi::new(201, 1, Vec3::new(8.0, 0.0, 8.0)));
    srv.world
        .ai_entities
        .insert(202, ReplicatedAi::new(202, 2, Vec3::new(-8.0, 0.0, 8.0)));

    let mut clients: Vec<EtasClient<SimulatedUdpTransport>> = (1..=4u64)
        .map(|i| {
            connect_sim_client(
                srv_addr,
                NetConditionProfile::wan_150ms_5pct(2000 + i),
                client_cfg(key, Some(srv_pub), format!("Client{i}"), None),
            )
        })
        .collect();

    // 1. Wait for all 4 clients to complete ETAS v12 cookie + X25519 encrypted handshake + snapshot.
    let deadline = Instant::now() + Duration::from_secs(6);
    while !clients.iter().all(EtasClient::is_connected) && Instant::now() < deadline {
        pump_all(&mut srv, &mut clients, true);
        std::thread::sleep(Duration::from_millis(4));
    }
    assert!(
        clients.iter().all(EtasClient::is_connected),
        "all 4 clients must connect at 150ms RTT / 5% loss"
    );

    // 2. Server authoritatively seeds container 1 items; clients enter vehicle seats, place 1,000
    //    client-owned objects (250 per client <= 512 cap), destroy 400 of their own objects, move
    //    items between shared inventories, drive vehicle with passenger, and run a lag-compensated
    //    weapon fire check from a valid pawn eye origin.
    srv.submit_authoritative_rpc(ClientRpc::InventoryTransaction(InventoryTx::AddItem {
        container_id: 1,
        slot: 0,
        item_def_id: 400,
        count: 500,
        durability_q: 1000,
    }))
    .unwrap();

    // Pawns spawn at x = 2 * client_id, and client ids follow handshake completion order, which
    // under 150 ms / 5% loss (or a slow host) need not match client index. The server enforces a
    // 4 m reach check on seat entry, so a pawn that happened to join 4th spawns out of reach and
    // the EnterVehicle is rejected. The spawn snapshot can also still be in flight when
    // `is_connected` flips, so wait until both pawns exist before moving them beside the vehicle.
    let seat_deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < seat_deadline {
        let e0 = clients[0].local_entity_id;
        let e1 = clients[1].local_entity_id;
        if e0 != 0
            && e1 != 0
            && srv.world.actors.contains_key(&e0)
            && srv.world.actors.contains_key(&e1)
        {
            break;
        }
        pump_all(&mut srv, &mut clients, true);
        std::thread::sleep(Duration::from_millis(4));
    }
    let seat_pawns = [
        (clients[0].local_entity_id, Vec3::new(2.0, 0.0, 1.5)),
        (clients[1].local_entity_id, Vec3::new(4.0, 0.0, 1.5)),
    ];
    for (eid, pos) in seat_pawns {
        srv.respawn_actor(eid, pos)
            .unwrap_or_else(|err| panic!("seat pawn {eid} missing after connect: {err}"));
    }

    clients[0].send_rpc(ClientRpc::EnterVehicle {
        vehicle_id: 10,
        seat_index: 0,
    });
    clients[1].send_rpc(ClientRpc::EnterVehicle {
        vehicle_id: 10,
        seat_index: 1,
    });

    for batch in 0..25u64 {
        #[allow(clippy::needless_range_loop)]
        for c_idx in 0..4usize {
            for k in 0..10u64 {
                let obj_id = 10_000 + batch * 40 + (c_idx as u64) * 10 + k + 1;
                let pos = Vec3::new(
                    ((obj_id % 50) as f32) * 2.0 - 50.0,
                    0.0,
                    ((obj_id / 50) as f32) * 2.0 - 20.0,
                );
                clients[c_idx].send_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
                    obj_id,
                    (obj_id % 8) as u16,
                    (obj_id % 6) as u16 + 1,
                    (obj_id % 4) as u8 + 1,
                    pos,
                )));
            }
        }
        let tick = (batch as u32) + 1;
        clients[2].send_input(PlayerInputCmd {
            tick,
            move_x: 0.7,
            move_z: 0.3,
            ..Default::default()
        });
        clients[3].send_input(PlayerInputCmd {
            tick,
            move_x: -0.5,
            move_z: 0.6,
            ..Default::default()
        });
        if batch >= 3 {
            clients[0].send_rpc(ClientRpc::VehicleDrive {
                vehicle_id: 10,
                throttle: 0.8,
                steer: 0.15,
            });
        }
        for _ in 0..6 {
            pump_all(&mut srv, &mut clients, true);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    for batch in 0..10u64 {
        #[allow(clippy::needless_range_loop)]
        for c_idx in 0..4usize {
            for k in 0..10u64 {
                let obj_id = 10_000 + batch * 40 + (c_idx as u64) * 10 + k + 1;
                clients[c_idx].send_rpc(ClientRpc::DestroyWorldObject { object_id: obj_id });
            }
        }
        if batch == 2 {
            clients[1].send_rpc(ClientRpc::InventoryTransaction(InventoryTx::MoveItem {
                src_container: 1,
                src_slot: 0,
                dst_container: 2,
                dst_slot: 0,
                count: 180,
            }));
            // Weather, world flags, and quests are server-authoritative when authority is ON.
            srv.submit_authoritative_rpc(ClientRpc::SetWeather {
                preset_id: 4,
                rain_q: 9500,
                fog_q: 2800,
                wind_speed_cms: 1650,
                weather_seed: 99_001,
            })
            .unwrap();
            srv.submit_authoritative_rpc(ClientRpc::SetWorldFlag {
                key: "sector_relay_online".to_string(),
                value: FlagValue::Bool(true),
            })
            .unwrap();
            srv.submit_authoritative_rpc(ClientRpc::UpdateQuest {
                quest_id: "main_01".to_string(),
                state: QuestReplicaState {
                    stage: 2,
                    status: 1,
                    progress: 3,
                    target: 5,
                },
            })
            .unwrap();
        }
        for _ in 0..5 {
            pump_all(&mut srv, &mut clients, true);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    // Fire from Client 3's actual authoritative pawn eye position aimed at AI 201.
    let c3_eid = clients[2].local_entity_id;
    let c3_pos = mm_to_meters(srv.world.actors[&c3_eid].pos_mm);
    let eye = Vec3::new(c3_pos.x, c3_pos.y + 1.5, c3_pos.z);
    let ai_pos = mm_to_meters(srv.world.ai_entities[&201].pos_mm) + Vec3::new(0.0, 0.9, 0.0);
    let aim_dir = (ai_pos - eye).normalize_or_zero();
    clients[2].send_rpc(ClientRpc::WeaponFire {
        origin_m: [eye.x, eye.y, eye.z],
        dir: [aim_dir.x, aim_dir.y, aim_dir.z],
        max_range_m: 60.0,
        claimed_rewind_ms: 75.0,
    });

    assert!(
        settle_until_synced(&mut srv, &mut clients, Duration::from_secs(12)),
        "all 4 clients must sync before Client 4 disconnect"
    );
    assert_eq!(srv.world.world_objects.len(), 600);

    // 3. Disconnect Client 4, mutate more objects + inventory + weather while offline, then rejoin.
    let c4_resume_token = clients[3].session_token().cloned();
    clients[3].disconnect();
    for _ in 0..15 {
        pump_all(&mut srv, &mut clients, true);
        std::thread::sleep(Duration::from_millis(12));
    }

    for i in 0..25u64 {
        clients[0].send_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
            90_000 + i,
            3,
            5,
            2,
            Vec3::new((i as f32) * 3.0, 0.0, 25.0),
        )));
    }
    clients[1].send_rpc(ClientRpc::InventoryTransaction(InventoryTx::MoveItem {
        src_container: 1,
        src_slot: 0,
        dst_container: 2,
        dst_slot: 1,
        count: 70,
    }));
    srv.submit_authoritative_rpc(ClientRpc::SetWeather {
        preset_id: 6,
        rain_q: 0,
        fog_q: 6400,
        wind_speed_cms: 2100,
        weather_seed: 77_777,
    })
    .unwrap();
    for _ in 0..25 {
        pump_all(&mut srv, &mut clients[..3], true);
        std::thread::sleep(Duration::from_millis(10));
    }

    clients[3] = connect_sim_client(
        srv_addr,
        NetConditionProfile::wan_150ms_5pct(9004),
        client_cfg(key, Some(srv_pub), "Client4", c4_resume_token),
    );

    let rejoin_deadline = Instant::now() + Duration::from_secs(10);
    while !clients[3].is_connected() && Instant::now() < rejoin_deadline {
        pump_all(&mut srv, &mut clients, true);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        clients[3].is_connected(),
        "rejoining Client 4 must complete ETAS v12 handshake + compressed late-join snapshot at 150ms/5% loss"
    );

    assert!(
        settle_until_synced(&mut srv, &mut clients, Duration::from_secs(12)),
        "all 5 nodes (server + 4 clients including rejoined Client 4) must converge"
    );

    let srv_hash = srv.world.world_hash_hex();
    let replay_digest = srv.replay_digest_hex();
    assert_eq!(replay_digest.len(), 64);
    for (idx, c) in clients.iter().enumerate() {
        assert_eq!(
            c.world_hash_hex(),
            srv_hash,
            "client {} world hash mismatch against dedicated server",
            idx + 1
        );
    }

    assert_eq!(srv.world.world_objects.len(), 625);
    assert_eq!(srv.world.inventories[&1].total_item_count(400), 250);
    assert_eq!(srv.world.inventories[&2].total_item_count(400), 250);
    assert_eq!(srv.world.weather.preset_id, 6);
    assert_eq!(
        srv.world.world_flags.flags.get("sector_relay_online"),
        Some(&FlagValue::Bool(true))
    );
    assert_eq!(srv.world.vehicles[&10].seats[0], clients[0].local_entity_id);
    assert_eq!(srv.world.vehicles[&10].seats[1], clients[1].local_entity_id);

    let perf = srv.perf_stats();
    let rejoin_stats = clients[3].late_join_stats.unwrap();
    let avg_client_tx_bps: f64 = clients
        .iter()
        .map(|c| c.bandwidth_stats().tx_bytes_per_sec())
        .sum::<f64>()
        / 4.0;
    let avg_client_rx_bps: f64 = clients
        .iter()
        .map(|c| c.bandwidth_stats().rx_bytes_per_sec())
        .sum::<f64>()
        / 4.0;

    println!(
        "PROOF_5NODE_METRICS authority=on hash={} replay_digest={} objects={} server_tick_us_mean={:.1} server_tick_us_p95={:.1} server_tick_us_max={:.1} client_tx_bps={:.1} client_rx_bps={:.1} rejoin_late_join_ms={:.2} rejoin_raw_bytes={} rejoin_cmp_bytes={}",
        srv_hash,
        replay_digest,
        srv.world.world_objects.len(),
        perf.tick_cost_us_mean,
        perf.tick_cost_us_p95,
        perf.tick_cost_us_max,
        avg_client_tx_bps,
        avg_client_rx_bps,
        rejoin_stats.total_late_join_ms,
        rejoin_stats.raw_bytes,
        rejoin_stats.compressed_bytes
    );

    assert!(
        perf.tick_cost_us_p95 < 16_667.0,
        "server p95 tick cost must stay under 16.67 ms budget, got {:.1} us",
        perf.tick_cost_us_p95
    );
}

#[test]
fn late_join_10000_changed_objects_compressed_snapshot_then_deltas() {
    let key = random_bytes_32();
    let cfg = EtasServerConfig::dedicated(key);
    let mut srv = EtasServer::new(UdpTransport::bind(lo()).unwrap(), cfg);
    let srv_addr = srv.transport().local_addr().unwrap();
    let srv_pub = srv.static_public_key();

    // Part A: Synthetic regular grid (best-case columnar delta compression).
    for i in 1..=10_000u64 {
        let x = ((i % 100) as f32) * 3.0;
        let z = ((i / 100) as f32) * 3.0;
        srv.world.world_objects.insert(
            i,
            make_etas_world_object(
                i,
                (i / 250) as u16,
                (i % 12) as u16 + 1,
                (i % 4) as u8 + 1,
                Vec3::new(x, 0.0, z),
            ),
        );
    }
    srv.world
        .inventories
        .insert(1, ReplicatedInventory::new_shared(1, 24));
    srv.world
        .world_flags
        .flags
        .insert("world_stage".to_string(), FlagValue::Int(3));

    // 1. LAN (0 ms) late join while mutating 50 objects mid-transfer.
    let mut lan_client = connect_udp_client(
        srv_addr,
        client_cfg(key, Some(srv_pub), "LateJoinLan", None),
    );

    let mut mutated = false;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !lan_client.is_connected() && Instant::now() < deadline {
        srv.tick_once();
        if !mutated && srv.remote_client_count() == 1 {
            mutated = true;
            for j in 1..=50u64 {
                srv.submit_authoritative_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
                    20_000 + j,
                    9,
                    4,
                    3,
                    Vec3::new((j as f32) * 2.0, 1.0, 50.0),
                )))
                .unwrap();
            }
        }
        lan_client.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(mutated, "mid-transfer mutation batch must have executed during late join");
    assert!(lan_client.is_connected(), "LAN late join must complete");
    let mut one = [lan_client];
    assert!(
        settle_until_synced(&mut srv, &mut one, Duration::from_secs(5)),
        "LAN late joiner must receive all buffered mid-transfer deltas and match world_hash"
    );
    let lan_stats = one[0].late_join_stats.unwrap();
    let synthetic_ratio = lan_stats.raw_bytes as f64 / lan_stats.compressed_bytes.max(1) as f64;
    assert!(
        synthetic_ratio >= 3.0,
        "expected >=3.0x lz4_flex ratio on synthetic grid, got {synthetic_ratio:.2}x"
    );
    assert_eq!(one[0].world.world_objects.len(), 10_050);
    assert_eq!(one[0].world_hash(), srv.world.world_hash());

    // 2. WAN (150 ms RTT, 5% loss) late join into the 10,050-object world.
    let mut wan_srv = EtasServer::new(
        SimulatedUdpTransport::bind(lo(), NetConditionProfile::wan_150ms_5pct(555)).unwrap(),
        EtasServerConfig::dedicated(key),
    );
    wan_srv.world = srv.world.clone();
    let wan_addr = wan_srv.transport().local_addr().unwrap();
    let wan_pub = wan_srv.static_public_key();

    let mut wan_client = connect_sim_client(
        wan_addr,
        NetConditionProfile::wan_150ms_5pct(556),
        client_cfg(key, Some(wan_pub), "LateJoinWan", None),
    );
    let wan_deadline = Instant::now() + Duration::from_secs(12);
    while !wan_client.is_connected() && Instant::now() < wan_deadline {
        wan_srv.tick_once();
        wan_client.poll();
        std::thread::sleep(Duration::from_millis(4));
    }
    assert!(wan_client.is_connected(), "WAN 10k late join must complete");
    let mut wan_arr = [wan_client];
    assert!(settle_until_synced(
        &mut wan_srv,
        &mut wan_arr,
        Duration::from_secs(8)
    ));
    let wan_stats = wan_arr[0].late_join_stats.unwrap();
    assert_eq!(wan_arr[0].world.world_objects.len(), 10_050);
    assert_eq!(wan_arr[0].world_hash(), wan_srv.world.world_hash());

    println!(
        "PROOF_10K_LATE_JOIN_SYNTHETIC raw_bytes={} cmp_bytes={} ratio={:.2}x chunks={} lan_ms={:.2} wan_150ms_5pct_ms={:.2}",
        lan_stats.raw_bytes,
        lan_stats.compressed_bytes,
        synthetic_ratio,
        lan_stats.chunk_count,
        lan_stats.total_late_join_ms,
        wan_stats.total_late_join_ms
    );

    // Part B: 10,000 realistic varied world objects (scattered terrain positions, varied
    // rotations, damage, owners, kinds, tiers, and sparse IDs) — honest compression measurement.
    let mut real_srv = EtasServer::new(UdpTransport::bind(lo()).unwrap(), EtasServerConfig::dedicated(key));
    let mut rng: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next_u64 = || -> u64 {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    let mut cur_id = 100u64;
    for _ in 0..10_000 {
        cur_id += 1 + (next_u64() % 19);
        let rx = ((next_u64() % 2_000_000) as i32) - 1_000_000;
        let ry = ((next_u64() % 45_000) as i32) - 5_000;
        let rz = ((next_u64() % 2_000_000) as i32) - 1_000_000;
        let rec = WorldObjectRecord {
            object_id: cur_id,
            sector_id: (next_u64() % 64) as u16,
            kind_id: (next_u64() % 48) as u16 + 1,
            tier: (next_u64() % 5) as u8 + 1,
            flags: WORLD_OBJ_FLAG_ALIVE,
            pos_mm: [rx, ry, rz],
            rot_yaw_q: (next_u64() % 65_536) as u16,
            hp_q: 200 + (next_u64() % 801) as u16,
            owner_client: (next_u64() % 16) as u32,
            revision: 1 + (next_u64() % 12) as u32,
        };
        real_srv.world.world_objects.insert(cur_id, rec);
    }
    let real_addr = real_srv.transport().local_addr().unwrap();
    let real_pub = real_srv.static_public_key();
    let mut real_client = connect_udp_client(
        real_addr,
        client_cfg(key, Some(real_pub), "LateJoinRealistic", None),
    );
    let real_deadline = Instant::now() + Duration::from_secs(8);
    while !real_client.is_connected() && Instant::now() < real_deadline {
        real_srv.tick_once();
        real_client.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(real_client.is_connected(), "realistic 10k late join must complete");
    let mut real_arr = [real_client];
    assert!(settle_until_synced(
        &mut real_srv,
        &mut real_arr,
        Duration::from_secs(6)
    ));
    let real_stats = real_arr[0].late_join_stats.unwrap();
    let realistic_ratio = real_stats.raw_bytes as f64 / real_stats.compressed_bytes.max(1) as f64;
    assert_eq!(real_arr[0].world.world_objects.len(), 10_000);
    assert_eq!(real_arr[0].world_hash(), real_srv.world.world_hash());
    println!(
        "PROOF_10K_LATE_JOIN_REALISTIC raw_bytes={} cmp_bytes={} ratio={:.2}x chunks={} lan_ms={:.2}",
        real_stats.raw_bytes,
        real_stats.compressed_bytes,
        realistic_ratio,
        real_stats.chunk_count,
        real_stats.total_late_join_ms
    );
}

fn run_deterministic_listen_session<T: EtasTransport>(
    mut host: EtasServer<T>,
    mut clients: Vec<EtasClient<T>>,
) -> String {
    // Seed identical world state before handshake.
    host.world.world_seed = 0x5EED_CAFE_1234_5678;
    host.world
        .inventories
        .insert(1, ReplicatedInventory::new_shared(1, 16));
    host.world
        .vehicles
        .insert(7, ReplicatedVehicle::new(7, 1, Vec3::new(3.0, 0.0, 1.5), 4));

    // Complete handshakes with pump_network_only() so server_tick stays 0 on every transport.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !clients.iter().all(EtasClient::is_connected) && Instant::now() < deadline {
        pump_all(&mut host, &mut clients, false);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(clients.iter().all(EtasClient::is_connected));
    assert_eq!(host.server_tick, 0);

    // Run 25 deterministic simulation ticks, draining client packets before each host.tick_once()
    // so both transports apply every input and RPC on the exact same server tick.
    for tick in 1..=25u32 {
        host.submit_local_host_input(PlayerInputCmd {
            tick,
            move_x: 0.75,
            move_z: -0.25,
            ..Default::default()
        });
        for (idx, c) in clients.iter_mut().enumerate() {
            c.send_input(PlayerInputCmd {
                tick,
                move_x: if idx % 2 == 0 { -0.5 } else { 0.5 },
                move_z: 0.8,
                ..Default::default()
            });
        }
        if tick == 5 {
            host.submit_authoritative_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
                500,
                0,
                1,
                1,
                Vec3::new(4.0, 0.0, 2.0),
            )))
            .unwrap();
            host.submit_authoritative_rpc(ClientRpc::InventoryTransaction(InventoryTx::AddItem {
                container_id: 1,
                slot: 0,
                item_def_id: 88,
                count: 42,
                durability_q: 1000,
            }))
            .unwrap();
        }
        if tick == 12 {
            clients[1].send_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
                501,
                1,
                2,
                2,
                Vec3::new(-3.0, 0.0, 6.0),
            )));
            clients[0].send_rpc(ClientRpc::InventoryTransaction(InventoryTx::MoveItem {
                src_container: 1,
                src_slot: 0,
                dst_container: 1,
                dst_slot: 1,
                count: 10,
            }));
            host.submit_authoritative_rpc(ClientRpc::SetWeather {
                preset_id: 3,
                rain_q: 7000,
                fog_q: 1500,
                wind_speed_cms: 900,
                weather_seed: 12_345,
            })
            .unwrap();
            host.submit_authoritative_rpc(ClientRpc::SetWorldFlag {
                key: "transport_agnostic".to_string(),
                value: FlagValue::Bool(true),
            })
            .unwrap();
        }
        if tick == 18 {
            clients[0].send_rpc(ClientRpc::EnterVehicle {
                vehicle_id: 7,
                seat_index: 0,
            });
        }

        // Flush network before advancing the deterministic server tick.
        for _ in 0..4 {
            pump_all(&mut host, &mut clients, false);
            std::thread::sleep(Duration::from_millis(1));
        }
        host.tick_once();
        for c in &mut clients {
            c.poll();
        }
    }

    assert!(
        settle_until_synced(&mut host, &mut clients, Duration::from_secs(5)),
        "listen session must converge across all peers"
    );
    let hash = host.world.world_hash_hex();
    for c in &clients {
        assert_eq!(c.world_hash_hex(), hash);
    }
    hash
}

#[test]
fn listen_server_identical_world_hash_over_udp_and_in_memory_transport() {
    let key = [0xA5u8; 32];

    // 1. Run listen server (authority ON) + 2 clients over real OS UdpTransport.
    let udp_cfg = EtasServerConfig::listen(key, "Host");
    let udp_host = EtasServer::new(UdpTransport::bind(lo()).unwrap(), udp_cfg);
    let udp_addr = udp_host.transport().local_addr().unwrap();
    let udp_pub = udp_host.static_public_key();
    let udp_clients = vec![
        connect_udp_client(udp_addr, client_cfg(key, Some(udp_pub), "Peer1", None)),
        connect_udp_client(udp_addr, client_cfg(key, Some(udp_pub), "Peer2", None)),
    ];
    let udp_hash = run_deterministic_listen_session(udp_host, udp_clients);

    // 2. Run the exact same listen server + 2 clients over zero-socket InMemoryTransport.
    let net = InMemoryNetwork::new();
    let host_t = net.add_endpoint();
    let host_peer = host_t.local_peer_id();
    let mem_cfg = EtasServerConfig::listen(key, "Host");
    let mem_host = EtasServer::new(host_t, mem_cfg);
    let mem_pub = mem_host.static_public_key();
    let mem_clients = vec![
        EtasClient::connect(
            net.add_endpoint(),
            host_peer,
            client_cfg(key, Some(mem_pub), "Peer1", None),
        ),
        EtasClient::connect(
            net.add_endpoint(),
            host_peer,
            client_cfg(key, Some(mem_pub), "Peer2", None),
        ),
    ];
    let mem_hash = run_deterministic_listen_session(mem_host, mem_clients);

    assert_eq!(
        udp_hash, mem_hash,
        "ETAS v12 listen-server world_hash must be bit-exact identical across UdpTransport and InMemoryTransport"
    );
    println!(
        "PROOF_TRANSPORT_PARITY udp_hash={} in_memory_hash={}",
        udp_hash, mem_hash
    );
}

#[test]
fn listen_server_plus_three_clients_world_hash_match() {
    let key = random_bytes_32();
    let cfg = EtasServerConfig::listen(key, "ListenHost");
    let mut host = EtasServer::new(UdpTransport::bind(lo()).unwrap(), cfg);
    let addr = host.transport().local_addr().unwrap();
    let host_pub = host.static_public_key();

    let mut clients: Vec<EtasClient<UdpTransport>> = (1..=3)
        .map(|i| connect_udp_client(addr, client_cfg(key, Some(host_pub), format!("Peer{i}"), None)))
        .collect();

    let conn_deadline = Instant::now() + Duration::from_secs(4);
    while !clients.iter().all(EtasClient::is_connected) && Instant::now() < conn_deadline {
        pump_all(&mut host, &mut clients, true);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(clients.iter().all(EtasClient::is_connected));
    assert_eq!(host.connected_client_count(), 4);

    host.submit_local_host_input(PlayerInputCmd {
        tick: 1,
        move_x: 1.0,
        ..Default::default()
    });
    host.submit_authoritative_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
        301,
        0,
        1,
        1,
        Vec3::new(1.0, 0.0, 2.0),
    )))
    .unwrap();
    for (i, c) in clients.iter_mut().enumerate() {
        c.send_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
            400 + i as u64,
            0,
            2,
            1,
            Vec3::new(i as f32, 0.0, 4.0),
        )));
    }
    for _ in 0..20 {
        pump_all(&mut host, &mut clients, true);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(settle_until_synced(&mut host, &mut clients, Duration::from_secs(4)));
    let h = host.world.world_hash_hex();
    for c in &clients {
        assert_eq!(c.world_hash_hex(), h);
    }
}

#[test]
fn etas_v11_client_rejected_cleanly_by_v12_server() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let host_t = net.add_endpoint();
    let host_peer = host_t.local_peer_id();
    let mut srv = EtasServer::new(host_t, EtasServerConfig::dedicated(key));

    let mut legacy = net.add_endpoint();
    let v11_hello = encode_etas_hello_with_version(11, &key, "LegacyV11");
    legacy
        .send_datagram(host_peer, TransportChannelHint::Control, &v11_hello)
        .unwrap();

    srv.tick_once();
    assert_eq!(srv.remote_client_count(), 0);
    assert!(srv.perf_stats().handshake_rejections >= 1);
    assert!(srv.perf_stats().rejected_packets >= 1);
}

#[test]
fn interest_relevancy_and_owner_only_isolation() {
    let key = random_bytes_32();
    let mut cfg = EtasServerConfig::dedicated(key);
    cfg.interest_radius_m = 40.0;
    let mut srv = EtasServer::new(UdpTransport::bind(lo()).unwrap(), cfg);
    srv.world.schema.register(ComponentReplicationDef {
        type_id: 77,
        name: "PrivateLoadout".to_string(),
        update_rate_hz: 10,
        base_priority: 2.0,
        relevancy_radius_m: 100.0,
        owner_only: true,
        reliable: true,
    });
    let addr = srv.transport().local_addr().unwrap();
    let srv_pub = srv.static_public_key();

    let mut c1 = connect_udp_client(addr, client_cfg(key, Some(srv_pub), "Near", None));
    let mut c2 = connect_udp_client(addr, client_cfg(key, Some(srv_pub), "Far", None));

    let conn_deadline = Instant::now() + Duration::from_secs(4);
    while (!c1.is_connected() || !c2.is_connected()) && Instant::now() < conn_deadline {
        srv.tick_once();
        c1.poll();
        c2.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(c1.is_connected() && c2.is_connected());

    let c1_cid = c1.client_id;
    let c2_eid = c2.local_entity_id;
    srv.world
        .inventories
        .insert(99, ReplicatedInventory::new_private(99, c1_cid, 8));
    srv.world.actors.get_mut(&c2_eid).unwrap().pos_mm = meters_to_mm(Vec3::new(200.0, 0.0, 0.0));

    // Server authoritatively adds item to c1's private container; c1 sets its own owner-only component.
    srv.submit_authoritative_rpc(ClientRpc::InventoryTransaction(InventoryTx::AddItem {
        container_id: 99,
        slot: 0,
        item_def_id: 999,
        count: 5,
        durability_q: 1000,
    }))
    .unwrap();
    c1.send_rpc(ClientRpc::SetCustomComponent {
        entity_id: c1.local_entity_id,
        type_id: 77,
        payload: b"secret-owner-data".to_vec(),
    });

    for _ in 0..30 {
        srv.tick_once();
        c1.poll();
        c2.poll();
        std::thread::sleep(Duration::from_millis(2));
    }

    assert!(
        !c1.world.actors.contains_key(&c2_eid),
        "distant actor beyond interest radius must be culled"
    );
    assert!(c1.world.inventories.contains_key(&99));
    assert!(!c2.world.inventories.contains_key(&99));
    assert!(c1
        .world
        .custom_components
        .contains_key(&(c1.local_entity_id, 77)));
    assert!(!c2
        .world
        .custom_components
        .contains_key(&(c1.local_entity_id, 77)));
}

#[test]
fn challenger_adversarial_packets_and_cheat_rejection() {
    let key = random_bytes_32();
    let mut cfg = EtasServerConfig::dedicated(key); // allow_client_world_rpcs == false
    cfg.max_world_objects_per_client = 2;
    let mut srv = EtasServer::new(UdpTransport::bind(lo()).unwrap(), cfg);
    srv.world.schema.register(ComponentReplicationDef {
        type_id: 1,
        name: "PlayerTag".to_string(),
        update_rate_hz: 10,
        base_priority: 1.0,
        relevancy_radius_m: 100.0,
        owner_only: false,
        reliable: true,
    });
    let addr = srv.transport().local_addr().unwrap();
    let srv_pub = srv.static_public_key();

    let mut honest = connect_udp_client(addr, client_cfg(key, Some(srv_pub), "Honest", None));
    let mut cheater = connect_udp_client(addr, client_cfg(key, Some(srv_pub), "Cheater", None));
    let conn_deadline = Instant::now() + Duration::from_secs(4);
    while (!honest.is_connected() || !cheater.is_connected()) && Instant::now() < conn_deadline {
        srv.tick_once();
        honest.poll();
        cheater.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(honest.is_connected() && cheater.is_connected());

    // Flood raw malformed/oversized/v11/forged UDP packets.
    let raw = UdpSocket::bind(lo()).unwrap();
    let _ = raw.send_to(b"", addr);
    let _ = raw.send_to(b"ETAS\x0c\x00SHORT", addr);
    let _ = raw.send_to(&[0xaa; 2048], addr);
    let _ = raw.send_to(&encode_etas_hello_with_version(11, &key, "OldV11"), addr);

    let honest_cid = honest.client_id;
    let honest_eid = honest.local_entity_id;
    srv.world
        .inventories
        .insert(50, ReplicatedInventory::new_private(50, honest_cid, 8));
    srv.world
        .inventories
        .insert(51, ReplicatedInventory::new_shared(51, 8));
    srv.submit_authoritative_rpc(ClientRpc::InventoryTransaction(InventoryTx::AddItem {
        container_id: 50,
        slot: 0,
        item_def_id: 7,
        count: 10,
        durability_q: 1000,
    }))
    .unwrap();

    // Honest places object 700 (owned by honest).
    let r_honest_place = honest.send_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
        700,
        0,
        1,
        1,
        Vec3::new(3.0, 0.0, 3.0),
    )));
    let place_deadline = Instant::now() + Duration::from_secs(3);
    while !honest.rpc_results.contains_key(&r_honest_place) && Instant::now() < place_deadline {
        srv.tick_once();
        honest.poll();
        cheater.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(honest.rpc_results.get(&r_honest_place).map(|r| r.0), Some(true));
    let obj700_orig_hp = srv.world.world_objects[&700].hp_q;

    // Exercise ALL 6 closed RPC authority holes against shipped defaults:
    // 1a. Overwrite existing object_id 700 owned by honest -> REJECTED.
    let r_overwrite = cheater.send_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
        700,
        0,
        9,
        4,
        Vec3::new(99.0, 0.0, 99.0),
    )));
    // 1b. Exceed per-client object cap (cap = 2): 3rd placement -> REJECTED.
    let r_ok1 = cheater.send_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
        701,
        0,
        1,
        1,
        Vec3::new(4.0, 0.0, 1.0),
    )));
    let r_ok2 = cheater.send_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
        702,
        0,
        1,
        1,
        Vec3::new(5.0, 0.0, 1.0),
    )));
    let r_over_cap = cheater.send_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
        703,
        0,
        1,
        1,
        Vec3::new(6.0, 0.0, 1.0),
    )));
    // 2. Destroy unowned object 700 -> REJECTED.
    let r_destroy_other = cheater.send_rpc(ClientRpc::DestroyWorldObject { object_id: 700 });
    // 3. Damage unowned object 700 -> REJECTED.
    let r_damage_other = cheater.send_rpc(ClientRpc::DamageWorldObject {
        object_id: 700,
        damage_q: 50,
    });
    // 4. SetCustomComponent on another player's entity -> REJECTED.
    let r_comp_other = cheater.send_rpc(ClientRpc::SetCustomComponent {
        entity_id: honest_eid,
        type_id: 1,
        payload: b"pwned".to_vec(),
    });
    // 5. Unprivileged InventoryTx::AddItem (item spawning) -> REJECTED.
    let r_spawn_item = cheater.send_rpc(ClientRpc::InventoryTransaction(InventoryTx::AddItem {
        container_id: 51,
        slot: 0,
        item_def_id: 999,
        count: 9999,
        durability_q: 1000,
    }));
    // 6. WeaponFire with spoofed origin far from cheater's pawn -> REJECTED.
    let r_spoof_origin = cheater.send_rpc(ClientRpc::WeaponFire {
        origin_m: [500.0, 1.0, 0.0],
        dir: [0.0, 0.0, 1.0],
        max_range_m: 100.0,
        claimed_rewind_ms: 0.0,
    });

    // Additional checks: steal private inventory, SetWeather, SetWorldFlag, fire-rate spam.
    let r_steal = cheater.send_rpc(ClientRpc::InventoryTransaction(InventoryTx::MoveItem {
        src_container: 50,
        src_slot: 0,
        dst_container: 51,
        dst_slot: 0,
        count: 5,
    }));
    let r_weather = cheater.send_rpc(ClientRpc::SetWeather {
        preset_id: 4,
        rain_q: 9000,
        fog_q: 5000,
        wind_speed_cms: 2000,
        weather_seed: 1,
    });
    let r_flag = cheater.send_rpc(ClientRpc::SetWorldFlag {
        key: "admin_win".to_string(),
        value: FlagValue::Bool(true),
    });

    let cheater_pos = mm_to_meters(srv.world.actors[&cheater.local_entity_id].pos_mm);
    let valid_eye = [cheater_pos.x, cheater_pos.y + 1.5, cheater_pos.z];
    let _r_fire1 = cheater.send_rpc(ClientRpc::WeaponFire {
        origin_m: valid_eye,
        dir: [0.0, 0.0, 1.0],
        max_range_m: 100.0,
        claimed_rewind_ms: 0.0,
    });
    let r_fire2 = cheater.send_rpc(ClientRpc::WeaponFire {
        origin_m: valid_eye,
        dir: [0.0, 0.0, 1.0],
        max_range_m: 100.0,
        claimed_rewind_ms: 0.0,
    });

    let rpc_deadline = Instant::now() + Duration::from_secs(4);
    while !cheater.rpc_results.contains_key(&r_fire2) && Instant::now() < rpc_deadline {
        srv.tick_once();
        honest.poll();
        cheater.poll();
        std::thread::sleep(Duration::from_millis(2));
    }

    assert_eq!(cheater.rpc_results.get(&r_ok1).map(|r| r.0), Some(true));
    assert_eq!(cheater.rpc_results.get(&r_ok2).map(|r| r.0), Some(true));
    assert_eq!(cheater.rpc_results.get(&r_overwrite).map(|r| r.0), Some(false));
    assert_eq!(cheater.rpc_results.get(&r_over_cap).map(|r| r.0), Some(false));
    assert_eq!(cheater.rpc_results.get(&r_destroy_other).map(|r| r.0), Some(false));
    assert_eq!(cheater.rpc_results.get(&r_damage_other).map(|r| r.0), Some(false));
    assert_eq!(cheater.rpc_results.get(&r_comp_other).map(|r| r.0), Some(false));
    assert_eq!(cheater.rpc_results.get(&r_spawn_item).map(|r| r.0), Some(false));
    assert_eq!(cheater.rpc_results.get(&r_spoof_origin).map(|r| r.0), Some(false));
    assert_eq!(cheater.rpc_results.get(&r_steal).map(|r| r.0), Some(false));
    assert_eq!(cheater.rpc_results.get(&r_weather).map(|r| r.0), Some(false));
    assert_eq!(cheater.rpc_results.get(&r_flag).map(|r| r.0), Some(false));
    assert_eq!(cheater.rpc_results.get(&r_fire2).map(|r| r.0), Some(false));

    assert!(srv.perf_stats().rejected_packets >= 3);
    assert!(srv.perf_stats().cheat_rejections >= 10);
    assert_eq!(srv.world.weather.preset_id, 0);
    assert!(!srv.world.world_flags.flags.contains_key("admin_win"));
    assert_eq!(srv.world.inventories[&50].total_item_count(7), 10);
    assert_eq!(srv.world.inventories[&51].total_item_count(999), 0);
    assert_eq!(srv.world.world_objects[&700].owner_client, honest_cid);
    assert_eq!(srv.world.world_objects[&700].hp_q, obj700_orig_hp);
    assert!(!srv.world.world_objects.contains_key(&703));
    assert!(!srv.world.custom_components.contains_key(&(honest_eid, 1)));
}

#[test]
fn challenger_forged_token_with_shared_key_cannot_hijack_or_escalate() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let srv_t = net.add_endpoint();
    let srv_peer = srv_t.local_peer_id();
    let mut srv = EtasServer::new(srv_t, EtasServerConfig::dedicated(key));
    let srv_pub = srv.static_public_key();

    // 1. Victim connects legitimately.
    let mut victim = EtasClient::connect(
        net.add_endpoint(),
        srv_peer,
        client_cfg(key, Some(srv_pub), "Victim", None),
    );
    for _ in 0..20 {
        srv.tick_once();
        victim.poll();
        if victim.is_connected() {
            break;
        }
    }
    assert!(victim.is_connected());
    let victim_cid = victim.client_id;
    let victim_tok = victim.session_token().cloned().unwrap();

    // 2. Attacker holds the shared room `session_key` and forges a privileged SessionToken
    //    claiming victim's `client_id` and `TOKEN_ROLE_PRIVILEGED`.
    let now_s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let forged = SessionToken::mint(
        &key,
        victim_cid,
        victim_tok.session_id,
        "Attacker",
        now_s,
        3_600,
        TOKEN_ROLE_PRIVILEGED,
    );
    let mut attacker = EtasClient::connect(
        net.add_endpoint(),
        srv_peer,
        client_cfg(key, Some(srv_pub), "Attacker", Some(forged)),
    );
    for _ in 0..25 {
        srv.tick_once();
        victim.poll();
        attacker.poll();
        if attacker.is_connected() {
            break;
        }
    }
    assert!(attacker.is_connected());
    // Server must NOT accept the forged token: attacker gets a fresh client_id, victim is NOT kicked,
    // and attacker has NO privileged role.
    assert_ne!(
        attacker.client_id, victim_cid,
        "forged token signed with shared session_key must never hijack victim client_id"
    );
    assert_eq!(srv.remote_client_count(), 2, "victim must remain connected");

    let r_flag = attacker.send_rpc(ClientRpc::SetWorldFlag {
        key: "forged_admin".to_string(),
        value: FlagValue::Bool(true),
    });
    for _ in 0..15 {
        srv.tick_once();
        victim.poll();
        attacker.poll();
    }
    assert_eq!(
        attacker.rpc_results.get(&r_flag).map(|r| r.0),
        Some(false),
        "forged TOKEN_ROLE_PRIVILEGED must never grant server-authoritative RPC rights"
    );
    assert!(!srv.world.world_flags.flags.contains_key("forged_admin"));
}

#[test]
fn challenger_mitm_with_shared_key_fails_pinned_server_identity() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();

    // Legitimate server publishes its static X25519 public key (e.g. via matchmaking ticket).
    let real_srv_t = net.add_endpoint();
    let real_srv = EtasServer::new(real_srv_t, EtasServerConfig::dedicated(key));
    let pinned_real_pub = real_srv.static_public_key();

    // Active MITM holds the exact same shared `session_key`, but has a different static X25519 key.
    let mitm_t = net.add_endpoint();
    let mitm_peer = mitm_t.local_peer_id();
    let mut mitm_srv = EtasServer::new(mitm_t, EtasServerConfig::dedicated(key));
    assert_ne!(mitm_srv.static_public_key(), pinned_real_pub);

    // Client connects to MITM while pinning `expected_server_pub = Some(pinned_real_pub)`.
    let mut client = EtasClient::connect(
        net.add_endpoint(),
        mitm_peer,
        client_cfg(key, Some(pinned_real_pub), "PinnedPlayer", None),
    );
    for _ in 0..30 {
        mitm_srv.tick_once();
        client.poll();
    }
    assert!(
        !client.is_connected(),
        "client pinning real server_static_pub must reject MITM holding shared session_key"
    );
    assert_eq!(mitm_srv.remote_client_count(), 0);
}

#[test]
fn challenger_dos_cookie_anti_amplification_and_hostile_sequences() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let srv_t = net.add_endpoint();
    let srv_peer = srv_t.local_peer_id();
    let mut srv = EtasServer::new(srv_t, EtasServerConfig::dedicated(key));

    // 1. Flood 200 distinct unverified peers sending valid v12 Hellos (without stateless cookie).
    //    Server must allocate ZERO pending_handshakes and every CookieRetry reply must be strictly
    //    smaller than the incoming Hello (anti-amplification).
    let mut attackers = Vec::with_capacity(200);
    for i in 0..200u32 {
        let mut ep = net.add_endpoint();
        let hello = encode_etas_hello_with_version(12, &key, &format!("Bot{i}"));
        let hello_len = hello.len();
        ep.send_datagram(srv_peer, TransportChannelHint::Control, &hello)
            .unwrap();
        attackers.push((ep, hello_len));
    }

    srv.tick_once();
    assert_eq!(
        srv.pending_handshake_count(),
        0,
        "unverified hellos must never allocate pending_handshakes before stateless cookie retry"
    );
    assert_eq!(srv.remote_client_count(), 0);

    let mut cookie_replies = 0usize;
    let mut sample_cookie: Option<Vec<u8>> = None;
    for (ep, hello_len) in &mut attackers {
        for ev in ep.poll_events() {
            if let EtasTransportEvent::Datagram { payload, .. } = ev {
                assert!(
                    payload.len() < *hello_len,
                    "server reply ({} B) must be strictly smaller than client hello ({} B)",
                    payload.len(),
                    *hello_len
                );
                if sample_cookie.is_none() {
                    sample_cookie = Some(payload);
                }
                cookie_replies += 1;
            }
        }
    }
    assert_eq!(cookie_replies, 200, "each peer should receive a compact CookieRetry");
    assert!(sample_cookie.is_some());

    // 2. Capture a real verified cookie-bearing ClientHello, send it once (server accepts and
    //    replies with Challenge), then replay the exact captured wire bytes byte-for-byte and
    //    assert the server rejects the replay cleanly.
    let mut raw_peer = net.add_endpoint();
    let nonce = random_bytes_32();
    let init_hello = encode_etas_hello_with_cookie(&key, nonce, [0u8; 32], "ReplayTester");
    raw_peer
        .send_datagram(srv_peer, TransportChannelHint::Control, &init_hello)
        .unwrap();
    srv.tick_once();
    let mut cookie = [0u8; 32];
    let mut got_cookie = false;
    for ev in raw_peer.poll_events() {
        if let EtasTransportEvent::Datagram { payload, .. } = ev {
            if payload.len() == 73 && payload[8] == 0x04 {
                cookie.copy_from_slice(&payload[41..73]);
                got_cookie = true;
            }
        }
    }
    assert!(got_cookie, "server must issue 73-byte CookieRetry");

    let captured_verified_hello = encode_etas_hello_with_cookie(&key, nonce, cookie, "ReplayTester");
    raw_peer
        .send_datagram(
            srv_peer,
            TransportChannelHint::Control,
            &captured_verified_hello,
        )
        .unwrap();
    srv.tick_once();
    assert_eq!(srv.pending_handshake_count(), 1);
    let mut got_challenge = false;
    for ev in raw_peer.poll_events() {
        if let EtasTransportEvent::Datagram { payload, .. } = ev {
            if payload.len() > 9 && payload[8] == 0x02 {
                got_challenge = true;
            }
        }
    }
    assert!(got_challenge, "first verified hello must receive ServerChallenge");

    // Byte-for-byte replay of the captured verified ClientHello MUST be rejected.
    let rej_before = srv.perf_stats().handshake_rejections;
    raw_peer
        .send_datagram(
            srv_peer,
            TransportChannelHint::Control,
            &captured_verified_hello,
        )
        .unwrap();
    srv.tick_once();
    assert!(
        srv.perf_stats().handshake_rejections > rej_before,
        "byte-for-byte replay of verified ClientHello must increment handshake_rejections"
    );
    assert_eq!(
        srv.pending_handshake_count(),
        1,
        "replayed hello must not allocate a second pending handshake"
    );
    assert!(
        raw_peer.poll_events().is_empty(),
        "replayed hello must not receive a second challenge"
    );
}

#[test]
fn challenger_speed_hack_input_flood_is_budget_capped() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let srv_t = net.add_endpoint();
    let srv_peer = srv_t.local_peer_id();
    let mut srv = EtasServer::new(srv_t, EtasServerConfig::dedicated(key));
    let srv_pub = srv.static_public_key();

    let mut speedhacker = EtasClient::connect(
        net.add_endpoint(),
        srv_peer,
        client_cfg(key, Some(srv_pub), "SpeedHacker", None),
    );
    for _ in 0..20 {
        srv.tick_once();
        speedhacker.poll();
        if speedhacker.is_connected() {
            break;
        }
    }
    assert!(speedhacker.is_connected());
    let eid = speedhacker.local_entity_id;
    let start_pos = mm_to_meters(srv.world.actors[&eid].pos_mm);

    // Flood 6 movement inputs per server tick across 5 ticks (30 total, staying inside the
    // 8-slot pending queue per tick so ONLY the server input token bucket limits speed!).
    let mut seq = 0u32;
    for _ in 0..5 {
        for _ in 0..6 {
            seq += 1;
            speedhacker.send_input(PlayerInputCmd {
                tick: seq,
                move_x: 1.0,
                move_z: 0.0,
                ..Default::default()
            });
        }
        srv.tick_once();
        speedhacker.poll();
    }

    let end_pos = mm_to_meters(srv.world.actors[&eid].pos_mm);
    let moved_m = (end_pos - start_pos).length();
    // At 6.0 m/s and 60 Hz, each tick moves 0.1 m. 30 inputs unthrottled would move 3.0 m;
    // with 1/tick refill + MAX_INPUT_BURST=3 (max 2/tick), 5 ticks can apply at most 8 inputs (<= 0.85 m).
    assert!(
        moved_m <= 0.85,
        "speed-hack 30-input burst over 5 ticks must be budget-capped (<= 0.85 m), got {moved_m:.3} m"
    );
    assert!(
        moved_m >= 0.40,
        "legitimate budgeted movement must still apply, got {moved_m:.3} m"
    );
}

#[test]
fn etas_judge_verdict_governs_moves_out_of_play_and_200ms_rewind_cap() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let srv_t = net.add_endpoint();
    let srv_peer = srv_t.local_peer_id();
    let mut srv = EtasServer::new(srv_t, EtasServerConfig::dedicated(key));
    let srv_pub = srv.static_public_key();
    srv.world
        .ai_entities
        .insert(301, ReplicatedAi::new(301, 1, Vec3::new(0.0, 0.0, 6.0)));

    let mut c = EtasClient::connect(
        net.add_endpoint(),
        srv_peer,
        client_cfg(key, Some(srv_pub), "JudgeTarget", None),
    );
    for _ in 0..20 {
        srv.tick_once();
        c.poll();
        if c.is_connected() {
            break;
        }
    }
    assert!(c.is_connected());
    let eid = c.local_entity_id;

    // 1. Live entity: ETAS judge commits move.
    let pos0 = srv.world.actors[&eid].pos_mm;
    c.send_input(PlayerInputCmd {
        tick: 1,
        move_x: 1.0,
        ..Default::default()
    });
    for _ in 0..4 {
        srv.tick_once();
        c.poll();
    }
    let pos1 = srv.world.actors[&eid].pos_mm;
    assert_ne!(pos1, pos0, "live entity move must be committed by ETAS judge");

    // 2. Live entity firing with 500 ms claimed rewind: server clamps to 200 ms cap and evaluates.
    let p_m = mm_to_meters(pos1);
    let eye = Vec3::new(p_m.x, p_m.y + 1.5, p_m.z);
    let ai_pos = mm_to_meters(srv.world.ai_entities[&301].pos_mm) + Vec3::new(0.0, 0.9, 0.0);
    let aim = (ai_pos - eye).normalize_or_zero();
    let r_clamped_fire = c.send_rpc(ClientRpc::WeaponFire {
        origin_m: [eye.x, eye.y, eye.z],
        dir: [aim.x, aim.y, aim.z],
        max_range_m: 30.0,
        claimed_rewind_ms: 500.0,
    });
    for _ in 0..6 {
        srv.tick_once();
        c.poll();
    }
    assert_eq!(
        c.rpc_results.get(&r_clamped_fire).map(|r| r.0),
        Some(true),
        "live fire with >200 ms claimed rewind must clamp to 200 ms and succeed"
    );

    // 3. Mark entity out_of_play in ETAS judge -> subsequent moves & WeaponFire are VOIDED!
    srv.etas_engine.mark_out_of_play(eid, EventTime::new(0));
    let pos_before_oop = srv.world.actors[&eid].pos_mm;
    let ai_hp_before = srv.world.ai_entities[&301].hp_tenths;
    let cheats_before = srv.perf_stats().cheat_rejections;

    c.send_input(PlayerInputCmd {
        tick: 2,
        move_x: 1.0,
        ..Default::default()
    });
    // Advance past the 50 ms fire cooldown before firing while out_of_play.
    for _ in 0..10 {
        srv.tick_once();
        c.poll();
    }
    let r_oop_fire = c.send_rpc(ClientRpc::WeaponFire {
        origin_m: [eye.x, eye.y, eye.z],
        dir: [aim.x, aim.y, aim.z],
        max_range_m: 30.0,
        claimed_rewind_ms: 0.0,
    });
    for _ in 0..6 {
        srv.tick_once();
        c.poll();
    }

    assert_eq!(
        srv.world.actors[&eid].pos_mm, pos_before_oop,
        "ETAS out_of_play verdict must void subsequent movement"
    );
    assert_eq!(
        c.rpc_results.get(&r_oop_fire).map(|r| r.0),
        Some(false),
        "ETAS out_of_play verdict must void subsequent WeaponFire"
    );
    assert_eq!(srv.world.ai_entities[&301].hp_tenths, ai_hp_before);
    assert!(srv.perf_stats().cheat_rejections > cheats_before);
}

#[test]
fn in_memory_transport_respects_eos_1170_mtu() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    // EOS P2P packets are capped at 1170 bytes; verify dynamic MTU chunking handles late join cleanly.
    let srv_t = net.add_endpoint_with_mtu(1170);
    let srv_peer = srv_t.local_peer_id();
    let mut srv = EtasServer::new(srv_t, EtasServerConfig::dedicated(key));
    let srv_pub = srv.static_public_key();

    for i in 1..=2_000u64 {
        srv.world.world_objects.insert(
            i,
            make_etas_world_object(
                i,
                (i % 16) as u16,
                (i % 8) as u16 + 1,
                1,
                Vec3::new((i % 50) as f32 * 2.5, 0.0, (i / 50) as f32 * 2.5),
            ),
        );
    }

    let mut c = EtasClient::connect(
        net.add_endpoint_with_mtu(1170),
        srv_peer,
        client_cfg(key, Some(srv_pub), "EosMtuClient", None),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while !c.is_connected() && Instant::now() < deadline {
        srv.tick_once();
        c.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(c.is_connected(), "1170-byte EOS MTU late join must complete");
    let mut one = [c];
    assert!(settle_until_synced(&mut srv, &mut one, Duration::from_secs(4)));
    assert_eq!(one[0].world.world_objects.len(), 2_000);
    assert_eq!(one[0].world_hash(), srv.world.world_hash());
}

#[test]
fn challenger_heavy_impairment_20pct_loss_reorder_convergence() {
    let key = random_bytes_32();
    let harsh = NetConditionProfile {
        one_way_latency_ms: 100.0, // 200 ms RTT
        jitter_ms: 20.0,
        loss_rate: 0.20,
        duplicate_rate: 0.05,
        reorder_rate: 0.15,
        seed: 7777,
    };
    let cfg = EtasServerConfig::dedicated(key);
    let mut srv = EtasServer::new(SimulatedUdpTransport::bind(lo(), harsh).unwrap(), cfg);
    let addr = srv.transport().local_addr().unwrap();
    let srv_pub = srv.static_public_key();

    let c1 = connect_sim_client(
        addr,
        NetConditionProfile { seed: 7778, ..harsh },
        client_cfg(key, Some(srv_pub), "Harsh1", None),
    );
    let c2 = connect_sim_client(
        addr,
        NetConditionProfile { seed: 7779, ..harsh },
        client_cfg(key, Some(srv_pub), "Harsh2", None),
    );
    let mut clients = [c1, c2];
    let deadline = Instant::now() + Duration::from_secs(10);
    while !clients.iter().all(EtasClient::is_connected) && Instant::now() < deadline {
        pump_all(&mut srv, &mut clients, true);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(clients.iter().all(EtasClient::is_connected));

    for i in 1..=60u64 {
        clients[(i % 2) as usize].send_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
            i,
            0,
            1,
            1,
            Vec3::new(i as f32, 0.0, 0.0),
        )));
    }
    for _ in 0..40 {
        pump_all(&mut srv, &mut clients, true);
        std::thread::sleep(Duration::from_millis(8));
    }
    assert!(
        settle_until_synced(&mut srv, &mut clients, Duration::from_secs(15)),
        "must converge even under 200ms RTT, 20% packet loss, 15% reorder, 5% dup"
    );
    assert_eq!(srv.world.world_objects.len(), 60);
    assert_eq!(clients[0].world_hash(), srv.world.world_hash());
    assert_eq!(clients[1].world_hash(), srv.world.world_hash());
}

#[test]
fn challenger_disconnect_inside_vehicle_releases_seat_and_reconnect_restores() {
    let key = random_bytes_32();
    let mut srv = EtasServer::new(UdpTransport::bind(lo()).unwrap(), EtasServerConfig::dedicated(key));
    srv.world
        .vehicles
        .insert(1, ReplicatedVehicle::new(1, 1, Vec3::ZERO, 2));
    let addr = srv.transport().local_addr().unwrap();
    let srv_pub = srv.static_public_key();

    let mut c1 = connect_udp_client(addr, client_cfg(key, Some(srv_pub), "Driver", None));
    for _ in 0..30 {
        srv.tick_once();
        c1.poll();
        if c1.is_connected() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(c1.is_connected());
    let token = c1.session_token().cloned().unwrap();
    let orig_cid = c1.client_id;

    c1.send_rpc(ClientRpc::EnterVehicle {
        vehicle_id: 1,
        seat_index: 0,
    });
    for _ in 0..15 {
        srv.tick_once();
        c1.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(srv.world.vehicles[&1].seats[0], c1.local_entity_id);

    for tick in 1..=12 {
        let before = srv.world.vehicles[&1].pos_mm;
        c1.send_input(PlayerInputCmd {
            tick,
            move_z: 1.0,
            ..Default::default()
        });
        c1.send_rpc(ClientRpc::VehicleDrive {
            vehicle_id: 1,
            throttle: 1.0,
            steer: 0.0,
        });
        c1.poll();
        srv.tick_once();
        c1.poll();
        assert_ne!(
            srv.world.vehicles[&1].pos_mm, before,
            "vehicle must move on tick {tick}"
        );
    }

    c1.disconnect();
    for _ in 0..15 {
        srv.tick_once();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(srv.world.vehicles[&1].seats[0], 0, "seat must be freed on disconnect");
    assert!(srv.world.actors.is_empty(), "disconnected actor must be removed");

    let mut c1_rejoin = connect_udp_client(
        addr,
        client_cfg(key, Some(srv_pub), "Driver", Some(token)),
    );
    for _ in 0..30 {
        srv.tick_once();
        c1_rejoin.poll();
        if c1_rejoin.is_connected() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(c1_rejoin.is_connected());
    assert_eq!(c1_rejoin.client_id, orig_cid);
}

#[test]
fn non_lethal_hit_allows_move_and_fire_and_respawn_clears_out_of_play() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let srv_t = net.add_endpoint();
    let srv_peer = srv_t.local_peer_id();
    let mut srv = EtasServer::new(srv_t, EtasServerConfig::dedicated(key));
    let srv_pub = srv.static_public_key();

    let mut shooter = EtasClient::connect(
        net.add_endpoint(),
        srv_peer,
        client_cfg(key, Some(srv_pub), "Shooter", None),
    );
    let mut target = EtasClient::connect(
        net.add_endpoint(),
        srv_peer,
        client_cfg(key, Some(srv_pub), "Target", None),
    );
    for _ in 0..30 {
        srv.tick_once();
        shooter.poll();
        target.poll();
        if shooter.is_connected() && target.is_connected() {
            break;
        }
    }
    assert!(shooter.is_connected() && target.is_connected());

    let s_eid = shooter.local_entity_id;
    let t_eid = target.local_entity_id;
    // Place shooter and target facing each other 4 m apart and advance 2 ticks to record timeline.
    srv.world.actors.get_mut(&s_eid).unwrap().pos_mm = meters_to_mm(Vec3::new(0.0, 0.0, 0.0));
    srv.world.actors.get_mut(&t_eid).unwrap().pos_mm = meters_to_mm(Vec3::new(0.0, 0.0, 4.0));
    let t_now = EventTime::new((srv.server_tick as i64) * 16_000_000);
    srv.etas_engine.spawn_entity(
        t_eid,
        t_now,
        aether_core::etas_net::PosMm::new(0, 1_200, 4_000),
        aether_core::etas_net::VelMmS::default(),
    );
    for _ in 0..4 {
        srv.tick_once();
        shooter.poll();
        target.poll();
    }

    // 1. Shooter hits Target ONCE (non-lethal: HP drops from 1000 to 800).
    let r_hit = shooter.send_rpc(ClientRpc::WeaponFire {
        origin_m: [0.0, 1.5, 0.0],
        dir: [0.0, 0.0, 1.0],
        max_range_m: 30.0,
        claimed_rewind_ms: 0.0,
    });
    for _ in 0..8 {
        srv.tick_once();
        shooter.poll();
        target.poll();
    }
    assert_eq!(shooter.rpc_results.get(&r_hit).map(|r| r.0), Some(true));
    assert_eq!(
        srv.world.actors[&t_eid].hp_tenths, 800,
        "one hit must reduce HP from 1000 to 800 without killing"
    );

    // 2. Target MUST still be able to move AND fire after a non-lethal hit!
    let pos_before = srv.world.actors[&t_eid].pos_mm;
    target.send_input(PlayerInputCmd {
        tick: 1,
        move_x: 1.0,
        ..Default::default()
    });
    for _ in 0..5 {
        srv.tick_once();
        shooter.poll();
        target.poll();
    }
    assert_ne!(
        srv.world.actors[&t_eid].pos_mm, pos_before,
        "player hit once and not killed must still be able to move"
    );
    let t_pos = mm_to_meters(srv.world.actors[&t_eid].pos_mm);
    let r_counter = target.send_rpc(ClientRpc::WeaponFire {
        origin_m: [t_pos.x, t_pos.y + 1.5, t_pos.z],
        dir: [0.0, 0.0, -1.0],
        max_range_m: 30.0,
        claimed_rewind_ms: 0.0,
    });
    for _ in 0..6 {
        srv.tick_once();
        shooter.poll();
        target.poll();
    }
    assert_eq!(
        target.rpc_results.get(&r_counter).map(|r| r.0),
        Some(true),
        "player hit once and not killed must still be able to fire"
    );

    // 3. Kill Target (HP == 0 -> marked out_of_play), verify moves are voided, then respawn ->
    //    verify out_of_play is cleared and Target can move again!
    srv.world.actors.get_mut(&t_eid).unwrap().hp_tenths = 200;
    let t_pos2 = mm_to_meters(srv.world.actors[&t_eid].pos_mm);
    let aim_kill = (Vec3::new(t_pos2.x, 1.2, t_pos2.z) - Vec3::new(0.0, 1.5, 0.0)).normalize();
    for _ in 0..6 {
        srv.tick_once();
    }
    let _ = shooter.send_rpc(ClientRpc::WeaponFire {
        origin_m: [0.0, 1.5, 0.0],
        dir: [aim_kill.x, aim_kill.y, aim_kill.z],
        max_range_m: 30.0,
        claimed_rewind_ms: 0.0,
    });
    for _ in 0..8 {
        srv.tick_once();
        shooter.poll();
        target.poll();
    }
    assert_eq!(srv.world.actors[&t_eid].hp_tenths, 0);

    let dead_pos = srv.world.actors[&t_eid].pos_mm;
    target.send_input(PlayerInputCmd {
        tick: 2,
        move_x: 1.0,
        ..Default::default()
    });
    for _ in 0..5 {
        srv.tick_once();
        target.poll();
    }
    assert_eq!(
        srv.world.actors[&t_eid].pos_mm, dead_pos,
        "killed player (HP == 0) must be out_of_play and unable to move"
    );

    // Respawn clears out_of_play and restores full HP.
    srv.respawn_actor(t_eid, Vec3::new(5.0, 0.0, 5.0)).unwrap();
    assert_eq!(srv.world.actors[&t_eid].hp_tenths, 1000);
    let respawn_pos = srv.world.actors[&t_eid].pos_mm;
    target.send_input(PlayerInputCmd {
        tick: 3,
        move_x: 1.0,
        ..Default::default()
    });
    for _ in 0..5 {
        srv.tick_once();
        target.poll();
    }
    assert_ne!(
        srv.world.actors[&t_eid].pos_mm, respawn_pos,
        "respawned player must have out_of_play cleared and move normally"
    );
}

#[test]
fn captured_hello_contains_no_resume_token_bytes() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let mut capture_srv = net.add_endpoint();
    let srv_peer = capture_srv.local_peer_id();

    let token_secret = random_bytes_32();
    let now_s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let tok = SessionToken::mint(&token_secret, 42, 9_999, "SecretBearer", now_s, 3600, 0);
    let tok_bytes = tok.encode();

    let _client = EtasClient::connect(
        net.add_endpoint(),
        srv_peer,
        client_cfg(key, None, "SecretBearer", Some(tok.clone())),
    );
    let evs = capture_srv.poll_events();
    let mut saw_hello = false;
    for ev in evs {
        if let EtasTransportEvent::Datagram { payload, .. } = ev {
            assert_eq!(payload[8], 0x01, "expected plaintext ClientHello");
            saw_hello = true;
            assert!(
                !payload.windows(tok_bytes.len()).any(|w| w == tok_bytes.as_slice()),
                "plaintext ClientHello must NEVER contain encoded resume_token bytes"
            );
            assert!(
                !payload.windows(tok.nonce.len()).any(|w| w == tok.nonce),
                "plaintext ClientHello must NEVER contain resume_token nonce bytes"
            );
            assert!(
                !payload.windows(tok.mac.len()).any(|w| w == tok.mac),
                "plaintext ClientHello must NEVER contain resume_token MAC bytes"
            );
        }
    }
    assert!(saw_hello, "must have captured ClientHello datagram");
}

#[test]
fn udp_junk_peer_flood_does_not_lock_out_legitimate_client() {
    let key = random_bytes_32();
    let mut srv = EtasServer::new(UdpTransport::bind(lo()).unwrap(), EtasServerConfig::dedicated(key));
    let addr = srv.transport().local_addr().unwrap();
    let srv_pub = srv.static_public_key();

    // Flood 270 distinct OS UDP sockets (> MAX_TRACKED_PEERS = 256) sending junk packets.
    let mut junk_sockets = Vec::with_capacity(270);
    for _ in 0..270 {
        let s = UdpSocket::bind(lo()).unwrap();
        let _ = s.send_to(b"JUNK_FLOOD_PACKET_PAYLOAD", addr);
        junk_sockets.push(s);
    }
    for _ in 0..5 {
        srv.tick_once();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(srv.remote_client_count(), 0);
    assert!(
        srv.transport().tracked_peer_count() <= 64,
        "unverified junk addresses must stay bounded by MAX_UNVERIFIED_PEERS (64), got {}",
        srv.transport().tracked_peer_count()
    );

    // Now a legitimate UDP client MUST still join immediately without any 60 s lock-out!
    let mut legit = connect_udp_client(addr, client_cfg(key, Some(srv_pub), "LegitAfterFlood", None));
    let deadline = Instant::now() + Duration::from_secs(4);
    while !legit.is_connected() && Instant::now() < deadline {
        srv.tick_once();
        legit.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        legit.is_connected(),
        "legitimate UDP client must still join after 270-socket junk flood"
    );
    assert_eq!(srv.remote_client_count(), 1);
    assert_eq!(srv.transport().verified_peer_count(), 1);
    drop(junk_sockets);
}

#[test]
fn etas_timeline_remains_bounded_over_long_run() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let srv_t = net.add_endpoint();
    let srv_peer = srv_t.local_peer_id();
    let mut srv = EtasServer::new(srv_t, EtasServerConfig::dedicated(key));
    let srv_pub = srv.static_public_key();
    srv.world
        .ai_entities
        .insert(201, ReplicatedAi::new(201, 1, Vec3::new(4.0, 0.0, 4.0)));
    srv.world
        .ai_entities
        .insert(202, ReplicatedAi::new(202, 2, Vec3::new(-4.0, 0.0, 4.0)));

    let mut c = EtasClient::connect(
        net.add_endpoint(),
        srv_peer,
        client_cfg(key, Some(srv_pub), "LongRunner", None),
    );
    for _ in 0..25 {
        srv.tick_once();
        c.poll();
        if c.is_connected() {
            break;
        }
    }
    assert!(c.is_connected());

    // Run 600 simulation ticks (~10 s at 60 Hz) with player + 2 AI entities moving every tick.
    for tick in 1..=600u32 {
        c.send_input(PlayerInputCmd {
            tick,
            move_x: if tick % 2 == 0 { 1.0 } else { -1.0 },
            move_z: 0.5,
            ..Default::default()
        });
        srv.tick_once();
        c.poll();
    }
    let segs = srv.etas_engine.timeline.total_segments();
    assert!(
        segs <= 120,
        "EtasTimeline must prune segments older than rewind cap over 600 ticks, got {segs} segments"
    );
}

#[test]
fn vehicle_enter_distance_check_and_drive_rate_budget() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let srv_t = net.add_endpoint();
    let srv_peer = srv_t.local_peer_id();
    let mut srv = EtasServer::new(srv_t, EtasServerConfig::dedicated(key));
    let srv_pub = srv.static_public_key();
    // Vehicle 1 is 30 m away (out of reach); Vehicle 2 is 2 m away (in reach).
    srv.world
        .vehicles
        .insert(1, ReplicatedVehicle::new(1, 1, Vec3::new(30.0, 0.0, 0.0), 2));
    srv.world
        .vehicles
        .insert(2, ReplicatedVehicle::new(2, 1, Vec3::new(2.0, 0.0, 1.0), 2));

    let mut c = EtasClient::connect(
        net.add_endpoint(),
        srv_peer,
        client_cfg(key, Some(srv_pub), "Driver", None),
    );
    for _ in 0..25 {
        srv.tick_once();
        c.poll();
        if c.is_connected() {
            break;
        }
    }
    assert!(c.is_connected());

    // 1. Entering distant vehicle (30 m away) MUST be rejected (prevents teleport).
    let r_far = c.send_rpc(ClientRpc::EnterVehicle {
        vehicle_id: 1,
        seat_index: 0,
    });
    // 2. Entering nearby vehicle (<= 4 m) succeeds.
    let r_near = c.send_rpc(ClientRpc::EnterVehicle {
        vehicle_id: 2,
        seat_index: 0,
    });
    for _ in 0..10 {
        srv.tick_once();
        c.poll();
    }
    assert_eq!(c.rpc_results.get(&r_far).map(|r| r.0), Some(false));
    assert_eq!(c.rpc_results.get(&r_near).map(|r| r.0), Some(true));
    assert_eq!(srv.world.vehicles[&1].seats[0], 0);
    assert_eq!(srv.world.vehicles[&2].seats[0], c.local_entity_id);

    // 3. Flood 30 VehicleDrive RPCs in a single burst over only 3 server ticks -> vehicle must
    //    only step at most 3 ticks (1/tick), NOT 30 ticks!
    let start_pos = mm_to_meters(srv.world.vehicles[&2].pos_mm);
    for _ in 0..30 {
        c.send_rpc(ClientRpc::VehicleDrive {
            vehicle_id: 2,
            throttle: 1.0,
            steer: 0.0,
        });
    }
    for _ in 0..3 {
        srv.tick_once();
        c.poll();
    }
    let end_pos = mm_to_meters(srv.world.vehicles[&2].pos_mm);
    let moved_m = (end_pos - start_pos).length();
    assert!(
        moved_m < 0.5,
        "30 VehicleDrive RPCs in 3 ticks must be rate-budgeted to <=3 ticks (<0.5 m), got {moved_m:.3} m"
    );
}

#[test]
fn weapon_fire_miss_in_etas_judge_applies_zero_damage() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let srv_t = net.add_endpoint();
    let srv_peer = srv_t.local_peer_id();
    let mut srv = EtasServer::new(srv_t, EtasServerConfig::dedicated(key));
    let srv_pub = srv.static_public_key();
    srv.world
        .ai_entities
        .insert(401, ReplicatedAi::new(401, 1, Vec3::new(0.0, 0.0, 8.0)));

    let mut c = EtasClient::connect(
        net.add_endpoint(),
        srv_peer,
        client_cfg(key, Some(srv_pub), "MissShooter", None),
    );
    for _ in 0..25 {
        srv.tick_once();
        c.poll();
        if c.is_connected() {
            break;
        }
    }
    assert!(c.is_connected());
    let eid = c.local_entity_id;
    let p = mm_to_meters(srv.world.actors[&eid].pos_mm);
    let hp_before = srv.world.ai_entities[&401].hp_tenths;

    // Fire perpendicular (+X) away from AI at +Z -> ETAS judge reports hit_target == None -> 0 damage.
    let r = c.send_rpc(ClientRpc::WeaponFire {
        origin_m: [p.x, p.y + 1.5, p.z],
        dir: [1.0, 0.0, 0.0],
        max_range_m: 30.0,
        claimed_rewind_ms: 0.0,
    });
    for _ in 0..6 {
        srv.tick_once();
        c.poll();
    }
    assert_eq!(c.rpc_results.get(&r).map(|res| res.0), Some(true));
    assert_eq!(srv.world.ai_entities[&401].hp_tenths, hp_before);
}

#[test]
fn reliable_queue_overflow_disconnects_and_rpc_rate_limit_blocks_flood() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let srv_t = net.add_endpoint();
    let srv_peer = srv_t.local_peer_id();
    let mut srv = EtasServer::new(srv_t, EtasServerConfig::dedicated(key));
    let srv_pub = srv.static_public_key();

    let mut flooder = EtasClient::connect(
        net.add_endpoint(),
        srv_peer,
        client_cfg(key, Some(srv_pub), "RpcFlooder", None),
    );
    for _ in 0..25 {
        srv.tick_once();
        flooder.poll();
        if flooder.is_connected() {
            break;
        }
    }
    assert!(flooder.is_connected());

    // Send 90 RPCs in a single tick (> MAX_RPC_BURST = 64) -> excess rejected by RPC rate limit.
    let mut ids = Vec::new();
    for i in 0..90u64 {
        ids.push(flooder.send_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
            80_000 + i,
            0,
            1,
            1,
            Vec3::new(i as f32, 0.0, 0.0),
        ))));
    }
    for _ in 0..10 {
        srv.tick_once();
        flooder.poll();
    }
    let rejected_count = ids
        .iter()
        .filter(|id| flooder.rpc_results.get(id).is_some_and(|r| !r.0))
        .count();
    assert!(
        rejected_count >= 15,
        "RPC burst exceeding MAX_RPC_BURST (64) must be rate-limited, rejected={rejected_count}"
    );
}

#[test]
fn world_object_bounds_hp_global_cap_and_unregistered_component_rejected() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let srv_t = net.add_endpoint();
    let srv_peer = srv_t.local_peer_id();
    let mut cfg = EtasServerConfig::dedicated(key);
    cfg.max_world_objects_total = 2;
    let mut srv = EtasServer::new(srv_t, cfg);
    let srv_pub = srv.static_public_key();

    let mut c = EtasClient::connect(
        net.add_endpoint(),
        srv_peer,
        client_cfg(key, Some(srv_pub), "Validator", None),
    );
    for _ in 0..25 {
        srv.tick_once();
        c.poll();
        if c.is_connected() {
            break;
        }
    }
    assert!(c.is_connected());

    // 1. Out-of-bounds position (> 10 km) rejected.
    let mut oob = make_etas_world_object(1, 0, 1, 1, Vec3::ZERO);
    oob.pos_mm = [20_000_000, 0, 0];
    let r_oob = c.send_rpc(ClientRpc::PlaceWorldObject(oob));

    // 2. Zero HP and >10000 HP rejected.
    let mut zero_hp = make_etas_world_object(2, 0, 1, 1, Vec3::ZERO);
    zero_hp.hp_q = 0;
    let r_zero_hp = c.send_rpc(ClientRpc::PlaceWorldObject(zero_hp));

    let mut huge_hp = make_etas_world_object(3, 0, 1, 1, Vec3::ZERO);
    huge_hp.hp_q = 50_000;
    let r_huge_hp = c.send_rpc(ClientRpc::PlaceWorldObject(huge_hp));

    // 3. Global cap (max_world_objects_total = 2): 3rd valid object rejected.
    let r_ok1 = c.send_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
        10, 0, 1, 1, Vec3::new(1.0, 0.0, 0.0),
    )));
    let r_ok2 = c.send_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
        11, 0, 1, 1, Vec3::new(2.0, 0.0, 0.0),
    )));
    let r_global_cap = c.send_rpc(ClientRpc::PlaceWorldObject(make_etas_world_object(
        12, 0, 1, 1, Vec3::new(3.0, 0.0, 0.0),
    )));

    // 4. Unregistered SetCustomComponent type_id rejected.
    let r_unreg_comp = c.send_rpc(ClientRpc::SetCustomComponent {
        entity_id: c.local_entity_id,
        type_id: 999,
        payload: b"unregistered".to_vec(),
    });

    for _ in 0..12 {
        srv.tick_once();
        c.poll();
    }
    assert_eq!(c.rpc_results.get(&r_oob).map(|r| r.0), Some(false));
    assert_eq!(c.rpc_results.get(&r_zero_hp).map(|r| r.0), Some(false));
    assert_eq!(c.rpc_results.get(&r_huge_hp).map(|r| r.0), Some(false));
    assert_eq!(c.rpc_results.get(&r_ok1).map(|r| r.0), Some(true));
    assert_eq!(c.rpc_results.get(&r_ok2).map(|r| r.0), Some(true));
    assert_eq!(c.rpc_results.get(&r_global_cap).map(|r| r.0), Some(false));
    assert_eq!(c.rpc_results.get(&r_unreg_comp).map(|r| r.0), Some(false));
    assert_eq!(srv.world.world_objects.len(), 2);
}

#[test]
fn client_auth_failure_resets_handshake_and_retries() {
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let srv_t = net.add_endpoint();
    let srv_peer = srv_t.local_peer_id();
    let mut srv = EtasServer::new(srv_t, EtasServerConfig::dedicated(key));
    let srv_pub = srv.static_public_key();

    let mut c = EtasClient::connect(
        net.add_endpoint(),
        srv_peer,
        client_cfg(key, Some(srv_pub), "AuthRetry", None),
    );
    // Complete CookieRetry -> Challenge -> ClientAuth, then simulate server dropping/rejecting
    // the ClientAuth (by explicitly resetting the client's stalled HandshakingAuth state) and
    // verify the client cleanly renegotiates fresh keys and connects!
    srv.tick_once();
    c.poll();
    srv.tick_once();
    c.poll();
    c.reset_handshake_to_hello();
    for _ in 0..30 {
        srv.tick_once();
        c.poll();
        if c.is_connected() {
            break;
        }
    }
    assert!(
        c.is_connected(),
        "client must cleanly recover after handshake reset from HandshakingAuth"
    );
}
