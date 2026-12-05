//! Replication benchmark: one authoritative ETAS server, N real clients, M replicated entities.
//!
//! Reports bandwidth per client and server CPU per tick. Time is simulated (a counted 60 Hz
//! loop over the in-memory transport), so the byte counts are exact and repeatable; only the CPU
//! figures depend on the machine.
//!
//! ```text
//! cargo run --release --offline --locked -j 2 -p aether-core --example net_replication_bench -- \
//!     --players 100 --objects 10000 --ticks 600
//! ```

use aether_core::etas_net::{
    EtasClient, EtasClientConfig, EtasServer, EtasServerConfig, EtasTransport, InMemoryNetwork,
    InMemoryTransport,
};
use aether_core::net_crypto::random_bytes_32;
use aether_core::net_replication::{PlayerInputCmd, ReplEntity};
use glam::Vec3;
use std::time::Instant;

struct Args {
    players: usize,
    objects: u32,
    ticks: u32,
    warmup: u32,
    moving_percent: u32,
}

fn parse_args() -> Args {
    let mut a = Args {
        players: 100,
        objects: 10_000,
        ticks: 600,
        warmup: 180,
        moving_percent: 10,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut val = |name: &str| -> u32 {
            it.next()
                .and_then(|v| v.parse().ok())
                .unwrap_or_else(|| panic!("{name} needs a number"))
        };
        match flag.as_str() {
            "--players" => a.players = val("--players") as usize,
            "--objects" => a.objects = val("--objects"),
            "--ticks" => a.ticks = val("--ticks"),
            "--warmup" => a.warmup = val("--warmup"),
            "--moving-percent" => a.moving_percent = val("--moving-percent").min(100),
            other => panic!("unknown flag {other}"),
        }
    }
    a
}

/// Small deterministic generator so every run lays out the same world.
struct Lcg(u64);
impl Lcg {
    fn next_f32(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32) / ((1u64 << 24) as f32)
    }
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[(((sorted.len() - 1) as f64) * p).round() as usize]
}

fn main() {
    let args = parse_args();
    let key = random_bytes_32();
    let net = InMemoryNetwork::new();
    let st = net.add_endpoint();
    let server_peer = EtasTransport::local_peer_id(&st);
    let mut cfg = EtasServerConfig::dedicated(key);
    cfg.max_clients = args.players.max(1);
    let mut server = EtasServer::new(st, cfg);
    let mut clients: Vec<EtasClient<InMemoryTransport>> = Vec::new();

    // Square world, one entity per grid cell of `spacing` metres.
    let side = (args.objects as f32).sqrt().ceil().max(1.0);
    let spacing = 20.0f32;
    let extent = side * spacing;
    let pos_of = |i: u32| {
        Vec3::new(
            (i % side as u32) as f32 * spacing - extent * 0.5,
            0.0,
            (i / side as u32) as f32 * spacing - extent * 0.5,
        )
    };
    for i in 0..args.objects {
        server
            .world
            .entities
            .insert(i + 1, ReplEntity::new(i + 1, 0, pos_of(i)));
    }

    // Players join in batches: the server caps simultaneous handshakes (a flood guard), so a
    // real population arrives in waves exactly like this.
    let join_start = Instant::now();
    while clients.len() < args.players {
        let batch = (args.players - clients.len()).min(32);
        for _ in 0..batch {
            let i = clients.len();
            clients.push(EtasClient::connect(
                net.add_endpoint(),
                server_peer,
                EtasClientConfig {
                    session_key: key,
                    expected_server_pub: None,
                    player_name: format!("bench{i}"),
                    resume_token: None,
                },
            ));
        }
        for _ in 0..4000 {
            server.pump_network_only();
            for c in &mut clients {
                c.poll();
            }
            if clients.iter().all(EtasClient::is_connected) && server.all_clients_idle() {
                break;
            }
        }
    }
    let joined = clients.iter().filter(|c| c.is_connected()).count();
    let join_ms = join_start.elapsed().as_secs_f64() * 1000.0;

    // Spread players over the world and keep them walking.
    let mut rng = Lcg(0x5eed);
    let spawn: Vec<(f32, f32)> = (0..clients.len())
        .map(|_| ((rng.next_f32() - 0.5) * extent, (rng.next_f32() - 0.5) * extent))
        .collect();
    let _ = spawn;

    let moving_every = if args.moving_percent == 0 { 0 } else { 100 / args.moving_percent.max(1) };
    let mut tick_us: Vec<f64> = Vec::with_capacity(args.ticks as usize);
    let mut client_us = 0.0f64;
    let mut base_tx = 0u64;
    let mut base_rx_clients = 0u64;
    let total = args.warmup + args.ticks;
    for t in 1..=total {
        if t == args.warmup + 1 {
            base_tx = server.bandwidth_stats().bytes_tx;
            base_rx_clients = clients.iter().map(|c| c.bandwidth_stats().bytes_rx).sum();
        }
        if moving_every > 0 {
            let phase = t as f32 * 0.05;
            for i in 0..args.objects {
                if i % moving_every == 0 {
                    if let Some(e) = server.world.entities.get_mut(&(i + 1)) {
                        let p = pos_of(i) + Vec3::new(phase.sin() * 3.0, 0.0, phase.cos() * 3.0);
                        e.pos_mm = [
                            (p.x * 1000.0) as i32,
                            (p.y * 1000.0) as i32,
                            (p.z * 1000.0) as i32,
                        ];
                    }
                }
            }
        }
        for (i, c) in clients.iter_mut().enumerate() {
            let c0 = Instant::now();
            c.send_input(PlayerInputCmd {
                tick: t,
                move_x: if (i as u32 + t / 120).is_multiple_of(2) { 0.7 } else { -0.7 },
                move_z: 0.3,
                ..Default::default()
            });
            if t > args.warmup {
                client_us += c0.elapsed().as_secs_f64() * 1.0e6;
            }
        }
        let s0 = Instant::now();
        server.tick_once();
        let dt = s0.elapsed().as_secs_f64() * 1.0e6;
        if t > args.warmup {
            tick_us.push(dt);
        }
        for c in &mut clients {
            let c0 = Instant::now();
            c.poll();
            c.advance_view(1.0 / 60.0);
            if t > args.warmup {
                client_us += c0.elapsed().as_secs_f64() * 1.0e6;
            }
        }
    }

    let sim_seconds = args.ticks as f64 / 60.0;
    let tx = server.bandwidth_stats().bytes_tx - base_tx;
    let rx: u64 = clients.iter().map(|c| c.bandwidth_stats().bytes_rx).sum::<u64>() - base_rx_clients;
    let per_client_down = tx as f64 / joined.max(1) as f64 / sim_seconds;
    let mut sorted = tick_us.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mean = tick_us.iter().sum::<f64>() / tick_us.len().max(1) as f64;
    let stats = server.entity_graph_stats();
    let sample = clients.len().min(10);
    let known: usize = clients
        .iter()
        .take(sample)
        .map(|c| (1..=args.objects).filter(|id| c.entity_pose(*id).is_some()).count())
        .sum();

    println!("players: {joined}/{}  objects: {}  moving: {}%", args.players, args.objects, args.moving_percent);
    println!("join (all clients, wall): {join_ms:.0} ms");
    println!("measured: {} ticks = {:.1} s simulated after {} warm-up ticks", args.ticks, sim_seconds, args.warmup);
    println!(
        "server cpu per tick: mean {mean:.0} us  p50 {:.0} us  p95 {:.0} us  p99 {:.0} us  max {:.0} us  (budget 16667 us)",
        percentile(&sorted, 0.50),
        percentile(&sorted, 0.95),
        percentile(&sorted, 0.99),
        sorted.last().copied().unwrap_or(0.0)
    );
    println!(
        "bandwidth per client: down {:.1} KB/s ({:.0} kbit/s)  [server total up {:.2} MB/s]",
        per_client_down / 1024.0,
        per_client_down * 8.0 / 1000.0,
        tx as f64 / sim_seconds / 1.0e6
    );
    println!(
        "client cpu per player per tick: {:.1} us  (client rx {:.2} MB over the window)",
        client_us / (args.ticks as f64 * joined.max(1) as f64),
        rx as f64 / 1.0e6
    );
    println!(
        "graph: entities={} dormant={} candidates/tick={:.0} records_planned={} deferred_by_budget={}  avg entities visible per client (first 10): {:.0}",
        stats.entities,
        stats.dormant,
        stats.candidates_evaluated as f64 / (total as f64),
        stats.records_planned,
        stats.deferred_by_budget,
        known as f64 / sample.max(1) as f64
    );
}
