//! Aether-native playable loop helpers — tag proximity wins + key-driven pawn.
//! Not a Unity CharacterController port: agents bind via tags + inject_key + sim_step.

use crate::world::World;
use serde_json::{json, Value};

/// Default horizontal pawn movement speed (m/s) when not explicitly configured on the scene.
pub const DEFAULT_PLAYER_SPEED: f32 = 8.0;

/// Grounded pawn drive from held KeyboardEvent.codes (agent inject_key).
/// `possess_id` (agent-native) overrides the default tagged `player`.
#[allow(dead_code)]
pub fn drive_pawn(
    world: &mut World,
    keys: &std::collections::BTreeSet<String>,
    yaw: f32,
    dt: f32,
    possess_id: Option<i32>,
) -> Option<Value> {
    drive_pawn_with_speed(world, keys, yaw, dt, possess_id, DEFAULT_PLAYER_SPEED)
}

/// Grounded pawn drive using an explicit declared `speed` (m/s).
pub fn drive_pawn_with_speed(
    world: &mut World,
    keys: &std::collections::BTreeSet<String>,
    yaw: f32,
    dt: f32,
    possess_id: Option<i32>,
    speed: f32,
) -> Option<Value> {
    let id = possess_id.or_else(|| world.tagged("player").next().map(|e| e.id))?;
    let speed = if speed.is_finite() {
        speed.clamp(0.0, 200.0)
    } else {
        DEFAULT_PLAYER_SPEED
    };
    let sprint = if keys.contains("ShiftLeft") || keys.contains("ShiftRight") {
        1.8
    } else {
        1.0
    };
    let mut dx = 0.0_f32;
    let mut dz = 0.0_f32;
    let fx = -yaw.sin();
    let fz = -yaw.cos();
    let rx = yaw.cos();
    let rz = -yaw.sin();
    if keys.contains("KeyW") {
        dx += fx;
        dz += fz;
    }
    if keys.contains("KeyS") {
        dx -= fx;
        dz -= fz;
    }
    if keys.contains("KeyD") {
        dx += rx;
        dz += rz;
    }
    if keys.contains("KeyA") {
        dx -= rx;
        dz -= rz;
    }
    let len = (dx * dx + dz * dz).sqrt();
    if len > 1e-6 {
        dx /= len;
        dz /= len;
        let e = world.get_mut(id)?;
        e.x += dx * speed * sprint * dt;
        e.z += dz * speed * sprint * dt;
        e.y = e.y.max(0.0);
        e.yaw = yaw;
    }
    let e = world.get(id)?;
    Some(json!({
        "pawn_id": id,
        "x": round3(e.x),
        "y": round3(e.y),
        "z": round3(e.z),
    }))
}

/// Tag-proximity win condition (Aether-native — no editor trigger volumes).
pub fn check_goal(
    world: &World,
    player_tag: &str,
    goal_tag: &str,
    radius: f32,
) -> Result<Value, String> {
    let player = world
        .tagged(player_tag)
        .next()
        .ok_or_else(|| format!("no entity tagged '{player_tag}'"))?;
    let goal = world
        .tagged(goal_tag)
        .next()
        .ok_or_else(|| format!("no entity tagged '{goal_tag}'"))?;
    let dx = player.x - goal.x;
    let dy = player.y - goal.y;
    let dz = player.z - goal.z;
    let dist = (dx * dx + dy * dy + dz * dz).sqrt();
    let won = dist <= radius;
    Ok(json!({
        "won": won,
        "dist": round3(dist),
        "radius": round3(radius),
        "player_id": player.id,
        "goal_id": goal.id,
        "player_tag": player_tag,
        "goal_tag": goal_tag,
    }))
}

fn round3(n: f32) -> f32 {
    (n * 1000.0).round() / 1000.0
}
