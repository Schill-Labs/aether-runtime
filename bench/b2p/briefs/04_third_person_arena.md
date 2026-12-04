# Brief 04: Third-Person Combat Arena

## Overview
Build a single-player third-person combat arena (30 m x 30 m) with cover geometry, one ranged weapon for the player, AI opponents that navigate around cover and attack the player, health tracking, and respawn on death.

## Spatial Layout (Right-Handed, Y-Up, Metres)
- **Arena:** 30 m x 30 m enclosed court with at least 4 waist-to-head-high cover blocks/pillars providing sightline breaks and flanking lanes.
- **Camera:** Third-person over-the-shoulder/trailing camera behind the player.
- **Spawn points (`spawn_point`):** At least 2 distinct spawn locations (player spawn and opponent spawn/respawn anchors).
- **Player (`player`):** Spawns with `health = 100` and 1 ranged weapon (`weapon`) with ammo and reload.
- **AI Opponents (`enemy`):** At least 2 AI combatants equipped to navigate the arena via navmesh around cover and engage the player with ranged or melee attacks.

## Core Rules
1. **Combat & Weapon:** Firing the weapon produces real hit detection (raycast or projectile ballistics), decrements ammo, and deals damage to hit AI opponents.
2. **AI Navigation & Attack:** AI opponents pathfind around cover toward sightlines (not walking through solid walls) and attack the player, reducing player health.
3. **Health & Respawn:** When an AI opponent's health reaches 0, it is eliminated (incrementing player eliminations) and respawns at a spawn point after a short delay (or next wave). When player health reaches 0, the player respawns at a player spawn point with restored health.
4. **Win Condition:** Reaching the target elimination count (3 eliminations) sets `won = true`. Before firing any weapon, eliminations remain 0 and `won = false`.

## Presentation & Performance
- Readable third-person framing showing player silhouette, cover lanes, and distant opponents.
- Mean frame time <= 16.67 ms with zero engine errors.
- Saves to `.aether` and reloads cleanly with navmesh, cover, weapon, and AI combat active.
