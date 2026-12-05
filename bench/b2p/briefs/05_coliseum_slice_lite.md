# Brief 05: Coliseum Slice Lite (Single-Player)

## Overview
Build a single-player vertical slice of the Coliseum arena from Section 4 of the Aether Master Plan. Unlike earlier greybox briefs, this arena combines multi-elevation Coliseum architecture, a rigged player character, two distinct weapons, navmesh-driven behavior-tree AI opponents, a destructible set piece, spatialized audio, and a live game HUD.

## Arena & Content Requirements (Right-Handed, Y-Up, Metres)
- **Coliseum arena:** Circular or octagonal multi-elevation arena (~40 m diameter, `x = ±20`, `z = ±20`) with tiered perimeter walls/arches, ramps or stairs, central cover landmarks, and authored/imported materials (not bare unlit boxes).
- **Rigged character (`player`):** Third-person player character spawning at `(0.0, 0.0, 12.0)` with skeletal rig/locomotion, aim, and hit reaction support.
- **Two weapons:** Primary rifle (`Digit1`) and secondary sidearm/shotgun (`Digit2`) with weapon switch, ammo tracking, hit detection, and damage.
- **AI opponents (`enemy`):** At least 3 AI combatants at `(-8.0, 0.0, -8.0)`, `(0.0, 0.0, -10.0)`, `(8.0, 0.0, -8.0)` using baked navmesh pathfinding and a behavior tree (patrol/approach, take cover, attack, retreat/reposition).
- **Destructible set piece (`destructible`):** At least 1 architectural pillar or barricade at `(0.0, 1.5, 0.0)` that fractures/breaks when damaged by weapon fire, altering cover and sightlines.
- **Spawn points (`spawn_point`):** At least 2 distinct spawn/respawn anchors at `(0.0, 0.0, 12.0)` and `(0.0, 0.0, -12.0)`.
- **Spatialized audio:** Weapon fire, footsteps, and arena ambience routed through the audio system.
- **HUD & menus:** Live HUD displaying health, active weapon & ammo, score/eliminations, plus start/end state.

## Player Movement & Controls
- **Grounded speed:** `8.0 m/s` (un-sprinted, `crates/aether-agent/src/play.rs:17`; sprint `1.8x`).
- **Cardinal WASD at `yaw = 0.0`:** `KeyW = -Z`, `KeyS = +Z`, `KeyD = +X`, `KeyA = -X`; weapon switch `Digit1`/`Digit2`; fire via `native_fire_weapon`.

## Core Rules
1. Idle at spawn: `won = false`, destructible set piece intact, `eliminations = 0`.
2. Weapon switching and firing damages both the destructible set piece (`destructible_broken`: `false -> true`) and AI opponents.
3. AI opponents actively navigate the Coliseum navmesh and attack the player (`player_damage_taken > 0`); health and respawn (`respawns >= 1`) function for both player and AI.
4. Eliminating the target wave/score (5 eliminations) transitions `won` from `false` to `true`.

## Presentation & Performance
- Cohesive sunlit or dramatic Coliseum lighting with readable architectural landmarks, character silhouette, destruction feedback, and legible HUD.
- Mean frame time <= 16.67 ms with zero engine errors.
- Saves cleanly to `.aether` and reloads into a fresh engine process with all systems operational.
