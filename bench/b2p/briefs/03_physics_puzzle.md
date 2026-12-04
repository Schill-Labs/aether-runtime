# Brief 03: Physics Puzzle — Stack or Knock Down to Reach the Goal

## Overview
Build a single-chamber physics puzzle where the exit goal sits on an elevated ledge (`y >= 2.2 m`) that the player cannot reach by walking directly. The room provides dynamic rigid-body objects (stackable crates or a tall knock-down pillar/bridge) that respond to real physics forces and collisions, enabling the player to push, stack, or topple them to create a traversable path to the goal.

## Spatial Layout (Right-Handed, Y-Up, Metres)
- **Chamber:** 16 m x 16 m enclosed room with solid floor (`y = 0`) and perimeter walls.
- **Player spawn (`player`):** `(0.0, 0.0, 5.0)`.
- **Elevated ledge (`platform`):** Raised platform along the north end (`z = -5.5`, top surface at `y >= 2.2 m`).
- **Exit goal (`goal`):** Placed on top of the elevated ledge at `(0.0, 2.5, -6.0)`.
- **Dynamic physics props (`physics_body` / `crate` / `bridge`):** At least 2 dynamic rigid bodies on the main floor (e.g., pushable/stackable crates or a tall freestanding pillar at `(0.0, 2.0, -2.5)` that falls across the gap/ledge when struck or pushed).

## Core Rules
1. **Unreachable by default:** Walking straight north toward the ledge without moving or toppling the physics objects must NOT reach the goal (`won = false`).
2. **Real rigid-body physics:** Pushing, colliding with, or applying an impulse/interact action to the dynamic objects moves them via the physics solver (`delta_pos > 0.5 m`, deterministic `world_hash` change, resting stably on floor/ledge without tunnelling).
3. **Traversal & Win:** Once the bridge is knocked down or blocks are stacked against the ledge, the player traverses up onto the elevated ledge and enters the goal radius (`<= 1.5 m`) to trigger `won = true`.

## Presentation & Performance
- Clear visual affordance distinguishing movable physics props (wood/crate or highlighted stone pillar) from static architecture and the elevated goal beacon.
- Mean frame time <= 16.67 ms with zero engine errors and zero physics NaNs/explosions.
- Saves cleanly to `.aether` with rigid-body physics configuration preserved across reload.
