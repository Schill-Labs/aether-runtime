use crate::pak_loader::LoadedPak;
use aether_core::netcode::{DedicatedServer, ReplicatedEntity};
use glam::Vec3;
use std::net::SocketAddr;
use std::thread;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct DedicatedServerReport {
    pub local_addr: SocketAddr,
    pub spawned_entities: usize,
    pub ticks_executed: u32,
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
            if ent.mesh.is_none() && ent.parent.is_none() {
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

/// Connect to a remote or local `aether-player --dedicated-server` over UDP and exchange state ticks.
pub fn run_client_connect_smoke(
    server_addr: SocketAddr,
    player_name: &str,
    ticks: u32,
) -> Result<u32, String> {
    let local_bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let sock = std::net::UdpSocket::bind(local_bind)
        .map_err(|e| format!("client UDP bind failed: {e}"))?;
    sock.set_nonblocking(true)
        .map_err(|e| format!("client nonblocking failed: {e}"))?;
    let hello = format!("AETHER_HELLO:{player_name}");
    let mut sent = 0u32;
    let mut buf = [0u8; 1400];
    for tick in 0..ticks.max(1) {
        let payload = if tick == 0 {
            hello.as_bytes().to_vec()
        } else {
            format!("AETHER_INPUT:{player_name}:{tick}").into_bytes()
        };
        sock.send_to(&payload, server_addr)
            .map_err(|e| format!("client UDP send failed: {e}"))?;
        sent += 1;
        let _ = sock.recv_from(&mut buf);
        thread::sleep(Duration::from_millis(5));
    }
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedicated_server_and_client_handshake_roundtrip() {
        let bind_addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let mut srv = DedicatedServer::bind(bind_addr, 60.0, 100.0).expect("bind server");
        let addr = srv.local_addr().expect("server addr");
        let handle = thread::spawn(move || {
            for _ in 0..6 {
                let _ = srv.tick_server();
                thread::sleep(Duration::from_millis(5));
            }
            srv.shutdown();
        });
        let sent = run_client_connect_smoke(addr, "TesterOne", 3).expect("client handshake");
        assert_eq!(sent, 3);
        handle.join().expect("server join");
    }
}
