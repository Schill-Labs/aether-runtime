# Brief 06: Hold the Outpost

## Overview
Build a single-player slice set at a desert research station at midday. A dust front is crossing the salt basin while a survey is still transmitting. Recover the backup power cell, harvest scrap from discarded instrument housings, and assemble a field hut around the survey beacon. Divert four malfunctioning patrol drones with a portable noise decoy and keep the station online until the front passes.

## Spatial Layout (Right-Handed, Y-Up, Metres)
- **Salt basin (`terrain`)** spans 52 m × 36 m and is centered at `(0, 0, 0)`. Use a collidable heightfield with low ridges outside the test routes. Keep the routes and build pad level.
- **Player (`player`)** starts at `(2, 0, 10)` facing `-Z` and carries one noise decoy.
- **Survey supply crate (`supply_crate`)** sits at `(-7, 0, -2)` and contains one backup power cell.
- **Harvestable debris piles (`debris_pile`)** sit at `(-7, 0, 5)`, `(13, 0, 6)`, and `(5, 0, -9)`. Keep the crate and pile interaction points walkable.
- **Hut pad** is centered at `(2, 0, 1)`. Stage six unplaced modules in the saved scene: one floor (`hut_floor`), four walls (`hut_wall`, one with a closable door), and one roof (`hut_roof`). The unpowered survey beacon (`survey_beacon`) sits at `(2.75, 0.5, 1)`, inside the completed hut and clear of the player's assembly position.
- **Patrol drones (`patrol_drone`)** start at `(8, 1, -12)`, `(14, 1, -10)`, `(17, 1, -6)`, and `(19, 1, -1)`.

## Player Movement & Controls
- **Grounded speed** is `8.0 m/s` without sprinting.
- **Cardinal WASD at `yaw = 0.0`** maps `KeyW` to `-Z`, `KeyS` to `+Z`, `KeyD` to `+X`, and `KeyA` to `-X`.
- **Actions** use `KeyE` to search the crate or harvest debris, `KeyH` to assemble the complete hut and power the beacon, `KeyJ` to assemble the powered roofless variant, and `KeyQ` to deploy the noise decoy.

## Benchmark Timing & Action Contract
Use elapsed simulation time from a fresh load. Each playtest starts with zero harvested scrap, damage and installed modules, with the beacon off and the win flag unset.

- **Crate and debris interaction** works within `2.0 m`. One `KeyE` press at the crate sets `power_cell_recovered = true`. One press at an unharvested pile yields `7` scrap and increments the cumulative `scrap_collected` counter. Resolve each interaction within `0.125 s`.
- **Complete hut assembly (`KeyH`)** works within `1.5 m` of the pad center after collecting 7 scrap and the power cell. One press installs all six modules, closes the door, and powers the beacon within `0.25 s`. Set `hut_modules_placed = 6`, `hut_roofed = true`, `hut_intact = true`, and `beacon_powered = true`. Keep the player in the interior at the pad, clear of the modules.
- **Roofless hut assembly (`KeyJ`)** has the same requirements and timing. One press installs exactly five modules and powers the beacon while leaving the roof uninstalled and `hut_roofed = false`. The player waits inside those walls for the full dust front.
- **Patrols and decoy** let the drones start pursuing exposed players by `3.0 s`. Their attacks register separate `patrol_damage_taken` before `6.5 s` on the eastward guard path. A single `KeyQ` press at about `4.6 s` deploys the decoy from inside the hut. Its signal reaches all four drones and makes them retreat, yielding `patrol_drones_repelled = 4` before the front passes.
- **Dust cycle** issues an alert by `5.75 s` (`dust_alert_issued = true`), applies exposure damage from `7.0 s` through `13.5 s`, and returns to clear midday conditions by `15.0 s` (`dust_front_passed = true`). Calibrate damage so the roofless guard can take damage and still be alive at the end, and the open-ground guard can register at least one dust damage tick.

## Core Rules
1. Harvest debris on the heightfield and find the crate's backup cell. Spend the scrap on the hut and use the cell to power the interior beacon.
2. Calculate enclosure from installed modules, including the roof and the closed door. Apply dust damage to exposed actors and incomplete modules. An actor inside the intact roofed hut takes zero dust damage.
3. The `open_ground_dust` and `roofless_hut_dust` guards must each show positive `dust_damage_taken` and finish without winning. The roofless guard also verifies that five modules were installed, the beacon was powered, all four drones retreated, and the player was still alive after the front passed.
4. The `patrol_without_decoy` guard verifies drone movement and patrol damage before the front arrives. The decoy causes the four drones to break pursuit and move away.
5. When the dust front passes, set `won` only if the player is alive (`player_health > 0`) inside the intact roofed hut with the beacon powered.

## Presentation & Performance
- Show the salt basin and instrument scrap in bright midday light, a visibly advancing and receding dust front, a modular hut with a readable beacon, and distinct patrol drones.
- Mean frame time must be at most 16.67 ms at benchmark resolution with zero engine errors.
- The scene saves to `.aether` and reloads in a fresh process with the systems operational.
