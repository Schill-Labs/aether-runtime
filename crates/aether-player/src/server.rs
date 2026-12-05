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
    /// Mean cost of the headless gameplay simulation step per tick (microseconds).
    pub sim_cost_us_mean: f64,
    /// Wall time from process request to the server accepting connections.
    pub boot_ms: f64,
    pub rss_bytes: u64,
    pub peak_rss_bytes: u64,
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

/// Resident memory of this process in bytes: `(current, peak)`. `(0, 0)` where the platform has
/// no cheap query. Used by the dedicated server to report what a headless instance costs.
pub fn process_memory_bytes() -> (u64, u64) {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct ProcessMemoryCounters {
            cb: u32,
            page_fault_count: u32,
            peak_working_set_size: usize,
            working_set_size: usize,
            quota_peak_paged_pool_usage: usize,
            quota_paged_pool_usage: usize,
            quota_peak_non_paged_pool_usage: usize,
            quota_non_paged_pool_usage: usize,
            pagefile_usage: usize,
            peak_pagefile_usage: usize,
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> *mut core::ffi::c_void;
            fn K32GetProcessMemoryInfo(
                process: *mut core::ffi::c_void,
                counters: *mut ProcessMemoryCounters,
                cb: u32,
            ) -> i32;
        }
        let mut c = ProcessMemoryCounters {
            cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
            ..Default::default()
        };
        // SAFETY: `c` is a correctly sized, initialised PROCESS_MEMORY_COUNTERS and the
        // pseudo-handle from GetCurrentProcess is always valid for the calling process.
        let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
        if ok != 0 {
            return (c.working_set_size as u64, c.peak_working_set_size as u64);
        }
        (0, 0)
    }
    #[cfg(not(windows))]
    {
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let field = |name: &str| -> u64 {
            status
                .lines()
                .find_map(|l| l.strip_prefix(name))
                .and_then(|r| r.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
                .map_or(0, |kb| kb * 1024)
        };
        (field("VmRSS:"), field("VmHWM:"))
    }
}

/// The real simulation a dedicated server runs: the same canonical fixed step the shipped
/// player and the editor use, with no window, renderer, audio device or GPU.
struct HeadlessSim {
    scene: aether_core::world_doc::UnifiedScene,
    parry: aether_core::physics_parry::ParryPhysicsWorld,
    state: aether_core::sim::SimRuntimeState,
}

impl HeadlessSim {
    fn from_pak(pak: Option<&LoadedPak>) -> Self {
        let mut scene = pak.map_or_else(
            || aether_core::world_doc::UnifiedScene::new("dedicated"),
            |p| p.scene.clone(),
        );
        scene.propagate_transforms();
        let mut parry = aether_core::physics_parry::ParryPhysicsWorld::new([0.0, -9.81, 0.0]);
        let _ = aether_core::sim::rebuild_parry_from_scene(&scene, &mut parry, &[]);
        let mut state = match &scene.sim_state {
            Some(ps) => aether_core::sim::SimRuntimeState::from_persisted(ps),
            None => aether_core::sim::SimRuntimeState::new(0),
        };
        state.parry_dirty = false;
        Self { scene, parry, state }
    }

    /// One fixed simulation step (physics, scripts, logic graphs).
    fn step(&mut self) {
        let input = aether_core::sim::SimInput::default();
        let _ = aether_core::sim::step_sim_tick(
            &mut self.scene,
            &mut self.parry,
            &[],
            &mut self.state,
            &input,
            aether_core::sim::FIXED_DT,
        );
        self.scene.propagate_transforms();
    }
}

fn server_json(
    report: &DedicatedServerReport,
    server: &EtasServer<UdpTransport>,
    role: &str,
) -> serde_json::Value {
    let perf = server.perf_stats();
    let bw = server.bandwidth_stats();
    json!({
        "role": role,
        "protocol": format!("ETAS v{ETAS_PROTOCOL_VERSION}"),
        "ticks_executed": report.ticks_executed,
        "spawned_entities": report.spawned_entities,
        "replicated_entities": server.world.entities.len(),
        "actor_count": server.world.actors.len(),
        "object_count": server.world.world_objects.len(),
        "world_hash_hex": report.world_hash_hex,
        "replay_digest_hex": server.replay_digest_hex(),
        "tick_cost_us_mean": perf.tick_cost_us_mean,
        "tick_cost_us_p95": perf.tick_cost_us_p95,
        "tick_cost_us_max": perf.tick_cost_us_max,
        "sim_cost_us_mean": report.sim_cost_us_mean,
        "boot_ms": report.boot_ms,
        "rss_bytes": report.rss_bytes,
        "peak_rss_bytes": report.peak_rss_bytes,
        "tx_bps": bw.tx_bytes_per_sec(),
        "rx_bps": bw.rx_bytes_per_sec(),
    })
}

/// Run the authoritative ETAS v12 dedicated server over `UdpTransport`.
///
/// The server runs the real simulation headless every 60 Hz tick (`step_sim_tick` over the pak's
/// scene), publishes the replicated scene entities into the world state, and lets the
/// replication graph decide per client what to send. Boot time and resident memory are measured
/// and returned (and written to `report_json`).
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
    let boot_start = Instant::now();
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

    let mut sim = HeadlessSim::from_pak(pak);
    let scene_entities = sim.scene.entities.len();
    server.publish_scene(&sim.scene);
    let boot_ms = boot_start.elapsed().as_secs_f64() * 1000.0;
    let (rss_boot, _) = process_memory_bytes();
    println!(
        "aether-player dedicated-server ready: boot_ms={boot_ms:.1} rss_mb={:.1} sim_entities={scene_entities} replicated={}",
        rss_boot as f64 / 1_048_576.0,
        server.world.entities.len()
    );

    let mut sim_cost_total_us = 0.0f64;
    let mut sim_ticks = 0u64;
    let make_report = |server: &EtasServer<UdpTransport>, ticks: u32, sim_total_us: f64, sim_n: u64| {
        let perf = server.perf_stats();
        let (rss, peak) = process_memory_bytes();
        DedicatedServerReport {
            local_addr,
            spawned_entities: scene_entities,
            ticks_executed: ticks,
            world_hash_hex: server.world.world_hash_hex(),
            tick_cost_us_mean: perf.tick_cost_us_mean,
            tick_cost_us_p95: perf.tick_cost_us_p95,
            sim_cost_us_mean: if sim_n == 0 { 0.0 } else { sim_total_us / sim_n as f64 },
            boot_ms,
            rss_bytes: rss,
            peak_rss_bytes: peak,
        }
    };

    if let Some(target_ticks) = smoke_frames {
        let tick_dur = Duration::from_secs_f64(1.0 / 60.0);
        for _ in 0..target_ticks {
            let t0 = Instant::now();
            sim.step();
            sim_cost_total_us += t0.elapsed().as_secs_f64() * 1.0e6;
            sim_ticks += 1;
            server.publish_scene(&sim.scene);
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
        let report = make_report(&server, target_ticks, sim_cost_total_us, sim_ticks);
        if let Some(path) = report_json {
            let payload = server_json(&report, &server, "dedicated_server");
            let _ = std::fs::write(path, serde_json::to_string_pretty(&payload).unwrap_or_default());
        }
        return Ok(report);
    }

    if let Some(path) = report_json {
        let boot = make_report(&server, 0, 0.0, 0);
        let payload = server_json(&boot, &server, "dedicated_server_boot");
        let _ = std::fs::write(path, serde_json::to_string_pretty(&payload).unwrap_or_default());
    }
    println!(
        "aether-player ETAS v{ETAS_PROTOCOL_VERSION} encrypted dedicated server listening on {} (60 Hz tick, authority={}, server_pub={}, sim_entities={})",
        local_addr,
        !allow_client_world_rpcs,
        key_to_hex(&server.static_public_key()),
        scene_entities
    );
    let tick_dur = Duration::from_secs_f64(1.0 / 60.0);
    let mut frozen = false;
    let mut last_resend = Instant::now();
    loop {
        let t0 = Instant::now();
        let at_freeze = freeze_at_tick.is_some_and(|t| server.server_tick >= t);
        if at_freeze {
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
            sim.step();
            server.publish_scene(&sim.scene);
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

    fn falling_crate_pak() -> LoadedPak {
        use aether_core::world_doc::{PhysicsComponentRef, Transform, UnifiedScene};
        let mut scene = UnifiedScene::new("dedicated_sim");
        let id = scene.spawn("Crate");
        let ent = scene.entities.get_mut(&id).unwrap();
        ent.transform = Transform {
            translation: [0.0, 20.0, 0.0],
            ..Default::default()
        };
        ent.physics = Some(PhysicsComponentRef {
            body_type: "Dynamic".to_string(),
            mass: 10.0,
            ..Default::default()
        });
        scene.propagate_transforms();
        LoadedPak {
            encrypted: false,
            version: 0,
            entry_count: 1,
            scene,
            shader_bundle: None,
            meshes: Vec::new(),
            textures: Vec::new(),
            hdr_env: None,
            manifest: None,
            anim_assets: Default::default(),
            audio: Vec::new(),
        }
    }

    #[test]
    fn dedicated_server_runs_the_real_simulation_and_replicates_its_result() {
        let pak = falling_crate_pak();
        let mut sim = HeadlessSim::from_pak(Some(&pak));
        let id = *sim.scene.entities.keys().next().unwrap();
        let y0 = sim.scene.entities[&id].world_matrix[3][1];
        let transport = UdpTransport::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let mut server = EtasServer::new(transport, EtasServerConfig::dedicated(TEST_KEY));
        for _ in 0..90 {
            sim.step();
            server.publish_scene(&sim.scene);
        }
        let y1 = sim.scene.entities[&id].world_matrix[3][1];
        assert!(y1 < y0 - 1.0, "gravity must act on the server: {y0} -> {y1}");
        let rep = server
            .world
            .entities
            .get(&(id.0 as u32))
            .expect("dynamic body is published as a replicated entity");
        let replicated_y = rep.pos_mm[1] as f32 / 1000.0;
        assert!(
            (replicated_y - y1).abs() < 0.01,
            "clients are sent the simulated position: {replicated_y} vs {y1}"
        );
    }

    #[test]
    fn dedicated_server_smoke_reports_boot_memory_and_sim_cost() {
        let pak = falling_crate_pak();
        let path = std::env::temp_dir().join(format!("aether_dedicated_report_{}.json", std::process::id()));
        let report = run_dedicated_server(
            "127.0.0.1:0".parse().unwrap(),
            Some(TEST_KEY),
            false,
            Some(&pak),
            Some(20),
            None,
            Some(&path),
        )
        .expect("dedicated server");
        assert_eq!(report.ticks_executed, 20);
        assert_eq!(report.spawned_entities, pak.scene.entities.len());
        assert!(report.boot_ms > 0.0);
        assert!(report.sim_cost_us_mean > 0.0, "the simulation step is timed");
        #[cfg(any(windows, target_os = "linux"))]
        assert!(report.rss_bytes > 1_000_000, "resident memory is measured");
        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(json["role"], "dedicated_server");
        assert_eq!(json["replicated_entities"], 1);
        assert!(json["boot_ms"].as_f64().unwrap() > 0.0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn net_profile_flag_parses_presets_and_rejects_nonsense() {
        use crate::cli::{parse_args_with_env, CliAction};
        let run = |args: &[&str]| {
            parse_args_with_env(args.iter().map(|s| (*s).to_string()), |_| None)
        };
        let CliAction::Run(cfg) = run(&["--ui-demo", "--net-profile", "wan"]).unwrap() else {
            panic!("expected a run config");
        };
        let p = cfg.net_profile.expect("wan preset");
        assert!(p.one_way_latency_ms > 0.0 && p.loss_rate > 0.0);
        let CliAction::Run(cfg) = run(&["--ui-demo", "--net-profile", "lag=40,loss=2"]).unwrap() else {
            panic!("expected a run config");
        };
        assert_eq!(cfg.net_profile.unwrap().one_way_latency_ms, 40.0);
        let CliAction::Run(cfg) = run(&["--ui-demo", "--net-profile", "off"]).unwrap() else {
            panic!("expected a run config");
        };
        assert!(cfg.net_profile.is_none());
        assert!(run(&["--ui-demo", "--net-profile", "warp9"]).is_err());
        assert!(run(&["--ui-demo", "--net-profile"]).is_err());
    }

    #[test]
    fn emulated_transport_binds_with_a_profile() {
        let profile = aether_core::net_sim::NetConditionProfile::parse("lag=30,seed=7").unwrap();
        let t = UdpTransport::bind_with_profile("127.0.0.1:0".parse().unwrap(), profile).unwrap();
        assert!(t.net_profile().is_some());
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
