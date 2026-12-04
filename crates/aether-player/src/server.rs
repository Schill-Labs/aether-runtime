use crate::pak_loader::LoadedPak;
use aether_core::netcode::{ClientInput, DedicatedServer, NetSession, ReplicatedEntity};
use glam::Vec3;
use std::net::SocketAddr;
use std::thread;
use std::time::{Duration, Instant};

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

pub fn run_dedicated_server(
    bind_addr: SocketAddr,
    pak: Option<&LoadedPak>,
    smoke_frames: Option<u32>,
) -> Result<DedicatedServerReport, String> {
    let mut server = DedicatedServer::bind(bind_addr, 60.0, 100.0)
        .map_err(|e| format!("failed to bind dedicated server on {bind_addr}: {e}"))?;
    let local_addr = server
        .local_addr()
        .map_err(|e| format!("failed to query dedicated server local address: {e}"))?;

    let mut spawned_entities = 0usize;
    if let Some(loaded) = pak {
        for ent in loaded.scene.entities.values() {
            let explicit_rep = ent.network.as_ref().is_some_and(|r| r.replicated);
            if !explicit_rep && ent.mesh.is_none() && ent.parent.is_none() {
                continue;
            }
            let eid = u32::try_from(ent.id.0).unwrap_or(1).max(1);
            let pos = Vec3::new(
                ent.world_matrix[3][0],
                ent.world_matrix[3][1],
                ent.world_matrix[3][2],
            );
            server.spawn_entity(ReplicatedEntity {
                id: eid,
                pos,
                vel: Vec3::ZERO,
                rot_yaw: 0.0,
                health: 100.0,
            });
            spawned_entities += 1;
        }
    }

    if let Some(target_ticks) = smoke_frames {
        for _ in 0..target_ticks {
            let _ = server
                .tick_server()
                .map_err(|e| format!("dedicated server tick failed: {e}"))?;
            thread::sleep(Duration::from_millis(5));
        }
        server.shutdown();
        return Ok(DedicatedServerReport {
            local_addr,
            spawned_entities,
            ticks_executed: target_ticks,
        });
    }

    println!(
        "aether-player dedicated server listening on {} (entities={})",
        local_addr, spawned_entities
    );
    loop {
        if let Err(e) = server.tick_server() {
            server.shutdown();
            return Err(format!("dedicated server tick error: {e}"));
        }
        thread::sleep(Duration::from_millis(16));
    }
}

/// Connect to an authoritative `aether-player --dedicated-server` over UDP using the binary
/// `NetSession` protocol (`ClientHello` -> `ServerWelcome` -> `InputCmd` -> `StateSnapshot`/`DeltaSnapshot`).
pub fn run_client_connect_session(
    server_addr: SocketAddr,
    _player_name: &str,
    ticks: u32,
) -> Result<ClientSyncReport, String> {
    let mut session = NetSession::new(0, 60.0);
    let local_bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    session
        .connect_udp(local_bind, server_addr)
        .map_err(|e| format!("client UDP connect failed: {e}"))?;

    let mut packets_processed = 0usize;
    let deadline = Instant::now() + Duration::from_millis(1500);
    while !session.is_connected() && Instant::now() < deadline {
        packets_processed += session
            .poll_network()
            .map_err(|e| format!("client poll failed: {e}"))?;
        thread::sleep(Duration::from_millis(4));
    }

    let target_ticks = ticks.max(1);
    for tick in 1..=target_ticks {
        session
            .send_input(ClientInput {
                tick,
                move_x: 1.0,
                move_z: 0.25,
                jump: tick == 1,
            })
            .map_err(|e| format!("client send_input failed: {e}"))?;
        packets_processed += session
            .poll_network()
            .map_err(|e| format!("client poll failed: {e}"))?;
        thread::sleep(Duration::from_millis(5));
    }

    // Drain any trailing server snapshots before disconnect.
    for _ in 0..4 {
        packets_processed += session
            .poll_network()
            .map_err(|e| format!("client trailing poll failed: {e}"))?;
        thread::sleep(Duration::from_millis(4));
    }

    let final_pos = session
        .entities
        .get(&session.local_entity_id)
        .map_or([0.0; 3], |e| e.pos.to_array());
    let report = ClientSyncReport {
        assigned_entity_id: session.local_entity_id,
        connected: session.is_connected(),
        ticks_sent: target_ticks,
        packets_processed,
        replicated_entities: session.entities.len(),
        final_pos,
    };
    session.disconnect();
    Ok(report)
}

/// Compatibility wrapper returning ticks sent via the binary `NetSession` protocol.
#[allow(dead_code)]
pub fn run_client_connect_smoke(
    server_addr: SocketAddr,
    player_name: &str,
    ticks: u32,
) -> Result<u32, String> {
    let report = run_client_connect_session(server_addr, player_name, ticks)?;
    Ok(report.ticks_sent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };

    #[test]
    fn dedicated_server_and_client_handshake_roundtrip() {
        let bind_addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let mut srv = DedicatedServer::bind(bind_addr, 60.0, 100.0).expect("bind server");
        srv.spawn_entity(ReplicatedEntity {
            id: 500,
            pos: Vec3::new(2.0, 0.5, -1.0),
            vel: Vec3::ZERO,
            rot_yaw: 0.0,
            health: 100.0,
        });
        let addr = srv.local_addr().expect("server addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = stop.clone();
        let handle = thread::spawn(move || {
            while !stop_srv.load(Ordering::Relaxed) {
                let _ = srv.tick_server();
                thread::sleep(Duration::from_millis(3));
            }
            srv.shutdown();
        });

        let report = run_client_connect_session(addr, "TesterOne", 6).expect("client sync");
        stop.store(true, Ordering::Relaxed);
        handle.join().expect("server join");

        assert!(report.connected, "client must receive ServerWelcome");
        assert!(report.assigned_entity_id > 0, "server must assign entity id");
        assert!(report.packets_processed >= 1, "client must process snapshots");
        assert!(report.replicated_entities >= 1, "client must replicate entities");
    }

    #[test]
    fn two_clients_replicate_movement_through_dedicated_server() {
        let bind_addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let mut srv = DedicatedServer::bind(bind_addr, 60.0, 100.0).expect("bind server");
        let addr = srv.local_addr().expect("server addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = stop.clone();
        let handle = thread::spawn(move || {
            while !stop_srv.load(Ordering::Relaxed) {
                let _ = srv.tick_server();
                thread::sleep(Duration::from_millis(3));
            }
            srv.shutdown();
        });

        let mut c1 = NetSession::new(0, 60.0);
        let mut c2 = NetSession::new(0, 60.0);
        c1.connect_udp("127.0.0.1:0".parse().unwrap(), addr)
            .expect("c1 connect");
        c2.connect_udp("127.0.0.1:0".parse().unwrap(), addr)
            .expect("c2 connect");

        let deadline = Instant::now() + Duration::from_millis(1500);
        while (!c1.is_connected() || !c2.is_connected()) && Instant::now() < deadline {
            let _ = c1.poll_network();
            let _ = c2.poll_network();
            thread::sleep(Duration::from_millis(4));
        }
        assert!(c1.is_connected() && c2.is_connected(), "both clients connected");

        for tick in 1..=12u32 {
            c1.send_input(ClientInput {
                tick,
                move_x: 1.0,
                move_z: 0.0,
                jump: false,
            })
            .expect("c1 input");
            c2.send_input(ClientInput {
                tick,
                move_x: 0.0,
                move_z: 0.0,
                jump: false,
            })
            .expect("c2 input");
            let _ = c1.poll_network();
            let _ = c2.poll_network();
            thread::sleep(Duration::from_millis(6));
        }
        for _ in 0..10 {
            let _ = c1.poll_network();
            let _ = c2.poll_network();
            thread::sleep(Duration::from_millis(5));
        }

        let c1_id = c1.local_entity_id;
        let seen_by_c2 = c2.entities.get(&c1_id).copied();
        c1.disconnect();
        c2.disconnect();
        stop.store(true, Ordering::Relaxed);
        handle.join().expect("server join");

        let remote = seen_by_c2.expect("client 2 must receive client 1 in snapshot");
        assert!(
            remote.pos.x > 0.05,
            "client 2 must observe client 1 movement on +X, got {:?}",
            remote.pos
        );
    }
}
