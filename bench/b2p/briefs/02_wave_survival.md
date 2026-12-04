# Brief 02: Top-Down Wave Survival

## Overview
Build a top-down arcade wave-survival game in an enclosed 20 m x 20 m arena. Enemies spawn in waves from the perimeter and pursue the player. The player moves in 2D (XZ plane), fires attacks to eliminate enemies for score, and loses the match if enemy attacks reduce player health to zero.

## Spatial Layout & Camera
- **Arena:** 20 m x 20 m flat floor centered at `(0, 0, 0)` with low perimeter walls (`height = 1.5 m`).
- **Camera:** Elevated top-down angle (`y >= 14 m`, pitched down toward origin) framing the full arena.
- **Player (`player`):** Spawns at `(0, 0, 0)` with `health = 100`.
- **Wave Spawners / Initial Wave (`enemy`):** At least 3 enemies spawn on the perimeter (`r >= 7 m`) at wave 1 and move toward the player.

## Core Rules
1. **Movement & Combat:** WASD moves the player; primary fire (`Space` or weapon fire action) damages/eliminates enemies along the player's facing direction.
2. **Wave & Score Loop:** Defeating an enemy removes it, increments `score` (e.g. +100 per kill), and when all enemies in wave 1 are defeated, advances the wave counter (`wave >= 2`) or triggers the wave-1 clear win state for the benchmark.
3. **Health & Lose State:** Enemies touching or attacking the player deal damage to player health. When player health reaches `0`, the game transitions to `lost = true` and stops normal play.
4. **HUD:** Displays current score, wave number, and player health.

## Presentation & Performance
- High-contrast top-down readability: distinct silhouettes/colors for player, enemies, projectiles, and arena boundaries.
- Mean frame time <= 16.67 ms with zero engine errors.
- Saves to `.aether` and reloads cleanly into a fresh process with full gameplay rules intact.
