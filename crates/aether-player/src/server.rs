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
