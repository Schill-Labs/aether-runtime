# Brief 01: Three Keys Room

## Overview
Build a self-contained single-room puzzle game in Aether. The player starts inside an enclosed room containing three keys and one locked exit door. Collecting all three keys unlocks and opens the door, allowing the player to walk through to the exit trigger and win.

## Spatial Layout (Right-Handed, Y-Up, Metres)
- **Room enclosure:** 12 m x 12 m floor centered at `(0, 0, 0)`, surrounded by four walls (`x = ±6`, `z = ±6`, height `4 m`), with a doorway opening centered on the north wall at `(0, 0, -5.5)`.
- **Player spawn:** `(0.0, 0.0, 4.0)`, facing `-Z` (north toward the room center and locked door).
- **Three keys** (distinct positions, at least 1.5 m apart, reachable on foot):
  - Key 1 (`key`): `(-3.5, 0.5, 0.0)`
  - Key 2 (`key`): `(0.0, 0.5, -1.5)`
  - Key 3 (`key`): `(3.5, 0.5, 0.0)`
- **Locked door (`door`):** `(0.0, 1.0, -5.5)` blocking the north doorway while locked.
- **Exit goal (`goal`):** `(0.0, 0.5, -7.0)` directly behind the door.

## Player Movement & Controls
- **Grounded speed:** `8.0 m/s` (un-sprinted, matching Aether's default pawn speed in `crates/aether-agent/src/play.rs:17`; sprint via `ShiftLeft`/`ShiftRight` is `1.8x`).
- **Cardinal WASD at `yaw = 0.0`:** `KeyW` moves `-Z` (north), `KeyS` moves `+Z` (south), `KeyD` moves `+X` (east), `KeyA` moves `-X` (west).

## Core Rules
1. **Locked door guard:** While fewer than 3 keys have been collected, the door remains closed and solid. Attempting to walk directly to the exit without all 3 keys must NOT open the door and must NOT trigger the win state.
2. **Key collection:** Moving within pickup range (`<= 1.5 m`) of a key collects it (removing or deactivating the key entity and incrementing `keys_collected` from `0` to `3`).
3. **Door unlock:** When `keys_collected == 3`, the door transitions from locked/closed to open/passable (`door_open = true`, visually moved/opened).
4. **Win condition:** Entering the exit goal area (`<= 1.5 m` from `goal`) after the door is open transitions `won` from `false` to `true`.

## Presentation & Performance
- Clear overhead or three-quarter lighting so the room boundaries, three keys, and locked door are immediately readable.
- Distinct silhouettes or materials for the keys (metallic gold/emissive) and the locked door (contrasting accent).
- Must maintain <= 16.67 ms mean frame time at benchmark resolution with zero engine errors.
- Must save cleanly to `.aether` and work identically when reloaded in a fresh engine process.
