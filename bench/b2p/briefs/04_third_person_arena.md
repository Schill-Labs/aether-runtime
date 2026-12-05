# Brief 04: Third-Person Combat Arena

## Overview
Build a single-player third-person combat arena (30 m x 30 m) with cover geometry, one ranged weapon for the player, AI opponents that navigate around cover and attack the player, health tracking, and respawn on death.

## Spatial Layout (Right-Handed, Y-Up, Metres)
- **Arena:** 30 m x 30 m enclosed court (`x = ±15`, `z = ±15`) with at least 4 waist-to-head-high cover blocks/pillars at `(-5, 1, 2)`, `(5, 1, 2)`, `(-5, 1, -4)`, `(5, 1, -4)`.
- **Camera:** Third-person over-the-shoulder/trailing camera behind the player.
- **Spawn points (`spawn_point`):** At least 2 distinct spawn locations: `(0.0, 0.0, 10.0)` and `(0.0, 0.0, -10.0)`.
- **Player (`player`):** Spawns at `(0.0, 0.0, 10.0)` with `health = 100` and 1 ranged weapon (`weapon`) with ammo and reload.
- **AI Opponents (`enemy`):** At least 2 AI combatants at `(-6.0, 0.0, -8.0)` and `(6.0, 0.0, -8.0)` navigating via navmesh around cover and attacking the player.

## Player Movement & Controls
- **Grounded speed:** `8.0 m/s` (un-sprinted, `crates/aether-agent/src/play.rs:17`; sprint `1.8x`).
- **Cardinal WASD at `yaw = 0.0`:** `KeyW = -Z`, `KeyS = +Z`, `KeyD = +X`, `KeyA = -X`; weapon fire via `native_fire_weapon` / fire action.

## Core Rules
1. **Combat & Weapon:** Firing the weapon produces real hit detection (raycast or projectile ballistics), decrements ammo, and deals damage to hit AI opponents.
2. **AI Navigation & Attack:** AI opponents pathfind around cover toward sightlines (not walking through solid walls) and attack the player, increasing `player_damage_taken` / reducing `player_health`.
3. **Health & Respawn:** When an AI opponent's health reaches 0, it is eliminated (incrementing `eliminations`) and respawns at a spawn point (incrementing `respawns`). When player health reaches 0, the player respawns at a player spawn point with restored health.
4. **Win Condition:** Reaching the target elimination count (3 eliminations) transitions `won` from `false` to `true`. Before firing any weapon, `eliminations == 0` and `won == false`.

## Presentation & Performance
- Readable third-person framing showing player silhouette, cover lanes, and distant opponents.
- Mean frame time <= 16.67 ms with zero engine errors.
- Saves to `.aether` and reloads cleanly with navmesh, cover, weapon, and AI combat active.
