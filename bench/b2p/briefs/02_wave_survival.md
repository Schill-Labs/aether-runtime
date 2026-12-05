# Brief 02: Top-Down Wave Survival

## Overview
Build a top-down arcade wave-survival game in an enclosed 20 m x 20 m arena. Enemies spawn in waves from the perimeter and pursue the player. The player moves in 2D (XZ plane), fires attacks to eliminate enemies for score, and loses the match if enemy attacks reduce player health to zero.

## Spatial Layout & Camera (Right-Handed, Y-Up, Metres)
- **Arena:** 20 m x 20 m flat floor centered at `(0, 0, 0)` with low perimeter walls (`x = ±10`, `z = ±10`, `height = 1.5 m`).
- **Camera:** Elevated top-down angle (`y >= 14 m`, pitched down toward origin) framing the full arena.
- **Player (`player`):** Spawns at `(0.0, 0.0, 0.0)` with `health = 100`.
- **Initial Wave (`enemy`):** At least 3 enemies spawn on the perimeter (`r >= 7 m`) at:
  - Enemy 1: `(0.0, 0.0, -7.5)`
  - Enemy 2: `(7.5, 0.0, 0.0)`
  - Enemy 3: `(-7.5, 0.0, 0.0)`

## Player Movement & Controls
- **Grounded speed:** `8.0 m/s` (un-sprinted, `crates/aether-agent/src/play.rs:17`; sprint `1.8x`).
- **Cardinal WASD at `yaw = 0.0`:** `KeyW = -Z`, `KeyS = +Z`, `KeyD = +X`, `KeyA = -X`; primary attack on `Space`.

## Core Rules
1. **Movement & Combat:** WASD moves the player; primary fire (`Space` or weapon fire action) damages/eliminates enemies in range.
2. **Wave & Score Loop:** Defeating an enemy removes it, increments `score` (e.g. +100 per kill), and clearing wave 1 transitions `won` from `false` to `true`.
3. **Health & Lose State:** Enemies touching or attacking the player deal damage to player health. When player health reaches `0`, the game transitions `lost` from `false` to `true` and stops normal play.
4. **HUD:** Displays current score, wave number, and player health.

## Presentation & Performance
- High-contrast top-down readability: distinct silhouettes/colors for player, enemies, projectiles, and arena boundaries.
- Mean frame time <= 16.67 ms with zero engine errors.
- Saves to `.aether` and reloads cleanly into a fresh process with full gameplay rules intact.
