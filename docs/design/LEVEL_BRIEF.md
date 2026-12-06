# Level brief (`aether.levelbrief.v1`)

A level brief is the blockout spec an AI designer edits. `aether-design` turns it into a greybox scene. The sample briefs live in `crates/aether-design/briefs/`.

```json
{
  "schema": "aether.levelbrief.v1",
  "name": "arena_room",
  "seed": 7,
  "snap": 1,
  "pillars": ["fair fights"],
  "player_fantasy": "a duelist who wins the angle",
  "metrics": {
    "capsule_height": 1.8,
    "capsule_radius": 0.3,
    "jump_height": 1.2,
    "jump_distance": 3.0,
    "walk_speed": 4.5,
    "sprint_speed": 7.0,
    "step_height": 0.4,
    "max_slope_deg": 40,
    "crouch_height": 1.1
  },
  "spaces": [
    { "id": "yard", "kind": "arena", "size": [20, 4, 20] }
  ],
  "connections": [],
  "beats": [
    { "id": "hold", "space": "yard", "intensity": 0.4, "encounter": "skirmish" }
  ],
  "sightlines": { "max_m": 40 },
  "cover_density": 0.12,
  "cover_spacing": { "min": 1.25, "max": 18 },
  "paths": { "critical": ["yard"], "optional": [] },
  "landmarks": [{ "id": "spire", "space": "yard", "at": [0.5, 0.12] }],
  "spawns": [
    { "id": "player", "space": "yard", "role": "player", "at": [0.18, 0.5] }
  ],
  "objectives": [{ "id": "cache", "space": "yard", "at": [0.5, 0.55] }],
  "time_to_traverse": { "critical_s": 30, "min_s": 1, "speed": "walk" },
  "block_spawn_los": true
}
```

`size` is `[width, ceiling, depth]` in meters. `at` is a normalized interior point, `[u, v]` in 0..1. Ids are 1–64 characters: ascii letters, digits, underscore.

| field | meaning |
|---|---|
| `pillars`, `player_fantasy` | Why the space exists. Copied into the report, not into the mesh. |
| `metrics` | Capsule, jump, step, slope, speeds. Clearance and traversal use these. |
| `spaces[].kind` | `arena`, `corridor`, `hub`, `vertical`, `choke`. Corridor and choke must fit the capsule between the walls. |
| `spaces[].crouch` | Ceiling is checked against `crouch_height` instead of `capsule_height`. |
| `spaces[].floor` | Optional floor height. Unset rooms inherit height from the layout. |
| `connections[].kind` | `door` and `jump` are planar. `stairs` and `ramp` stack the child on the parent. |
| `connections[].width` / `height` | Opening size. Omitted values come from the capsule (`radius * 2 + 0.4` wide, `height + 0.2` tall). |
| `beats` | Encounter curve in list order. Intensity is 0..1. |
| `paths.critical` | Ordered space ids. Walk time is distance along that sequence at `speed`. |
| `paths.optional` | Extra routes. They still have to be reachable. |
| `time_to_traverse.critical_s` | Upper bound in seconds. `min_s` is the optional lower bound. |
| `block_spawn_los` | When true (the default), a 1.4 m slab is placed on each player/enemy sightline. |
| `seed`, `snap` | Layout direction and grid. `snap` is meters. `1` is the default. |

`scenes/jiggle_demo.json` is a jiggle-chain document (`aether.jiggle.v1`), not a level. The playable scene the engine loads is `version: 1` with `name` and `entities`, the same shape as `public/scenes/arena.json`.

A brief that fails these field checks is `AE-LVL-0001`. JSON that does not parse is a usage error (exit 2), not a level code.
