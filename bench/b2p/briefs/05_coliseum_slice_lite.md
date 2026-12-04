# Brief 05: Coliseum Slice Lite (Single-Player)

## Overview
Build a single-player vertical slice of the Coliseum arena from Section 4 of the Aether Master Plan. Unlike earlier greybox briefs, this arena combines multi-elevation Coliseum architecture, a rigged player character, two distinct weapons, navmesh-driven behavior-tree AI opponents, a destructible set piece, spatialized audio, and a live game HUD.

## Arena & Content Requirements
- **Coliseum arena:** Circular or octagonal multi-elevation arena (~40 m diameter) with tiered perimeter walls/arches, ramps or stairs, central cover landmarks, and authored/imported materials (not bare unlit boxes).
- **Rigged character (`player`):** Third-person player character with skeletal rig/locomotion, aim, and hit reaction support.
- **Two weapons:** Primary rifle and secondary sidearm/shotgun with weapon switch, ammo tracking, hit detection, and damage.
- **AI opponents (`enemy`):** At least 3 AI combatants using baked navmesh pathfinding and a behavior tree (patrol/approach, take cover, attack, retreat/reposition).
- **Destructible set piece (`destructible`):** At least 1 architectural pillar or barricade that fractures/breaks when damaged by weapon fire, altering cover and sightlines.
- **Spatialized audio:** Weapon fire, footsteps, and arena ambience routed through the audio system.
- **HUD & menus:** Live HUD displaying health, active weapon & ammo, score/eliminations, plus start/end state.

## Core Rules
1. Idle at spawn: `won = false`, destructible set piece intact, eliminations = 0.
2. Weapon switching and firing damages both the destructible set piece (triggering destruction state change) and AI opponents.
3. AI opponents actively navigate the Coliseum navmesh and attack the player; health and respawn function for both player and AI.
4. Eliminating the target wave/score (e.g., 5 eliminations) sets `won = true`.

## Presentation & Performance
- Cohesive sunlit or dramatic Coliseum lighting with readable architectural landmarks, character silhouette, destruction feedback, and legible HUD.
- Mean frame time <= 16.67 ms with zero engine errors.
- Saves cleanly to `.aether` and reloads into a fresh engine process with all systems operational.
