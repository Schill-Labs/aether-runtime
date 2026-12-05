# Game design document

Keep it short enough that an agent will read it. Link the pitch. Do not paste the pitch.

## Fantasy and pillars

Three pillars from the one-page pitch. Each pillar names what the player does, what the camera sees, and which budget class carries it (`hero`, `prop`, `character`, `foliage`, `ui`).

## Loop

Moment to moment, in five lines or fewer. The loop has to be buildable with `ecs_compose`, `run_plan`, or a scene in `scenes/` or `public/scenes/`. If it needs a system this repo does not have, say so in the technical design instead of hiding it here.

## Space and camera

Metres, Y-up. Camera distance decides texel density (guidance, not a gate): 512 px/m for the space the camera walks through, 1024 px/m for objects it inspects, 2048 px/m only for first-person hands. Cite the art bible. Do not invent a fourth density.

## Systems

For each system, the crate and the frame-split fraction it may spend (`guidance.frame_split_fraction` × the tier's `1000/fps`):

| System | Crate | Fraction |
| --- | --- | --- |
| Gameplay | `aether-core` | 0.30 |
| Animation | `aether-core` animation, jiggle | 0.12 |
| Physics | `aether-core` | 0.15 |
| Audio | `aether-core` `game_audio` | 0.06 |
| Network | `aether-core` net, `aether-server` | 0.06 |
| Render submit | `aether-render` | 0.21 |

GPU gets the full frame in parallel. A 30 fps tier has 33.33 ms. A 120 fps tier has 8.33 ms. Do not write "16.6 ms" unless the tier is 60 fps.

## Content

Point at level briefs and asset specs. Counts belong in the level brief `class_mix`, where they can be checked against triangle caps.

## UI and narrative

Name the HUD (class `ui`, 2_000 tris) and the VO prefix `VO_`. Dialogue that needs a new bus does not get one. Buses are Master, Voice, Player, Sfx, World, Ambience, Music, Ui.

## Out of scope

The list from the pitch, plus anything that would need a draw-call gate, a texel-density gate, or an asset-graph move command. Those do not exist. Do not design a pipeline that depends on them.

## Done

A stranger can boot a greybox with `boot_playable` and the goal sentence, and `observe({ digest: true })` shows the win condition's actors.
