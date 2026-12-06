# Greybox

`aether-design` blocks out a level from a [level brief](LEVEL_BRIEF.md): spaces, a connection graph, and the player capsule. The result is scene JSON the engine loader accepts, plus `GreyboxBrush` meshes (`aether_core::build_greybox_mesh`).

## Command

```
aether-design greybox|validate|revise|report --brief FILE [--scene FILE] [--patch FILE] [--out FILE] [--json]
```

| command | what it writes |
|---|---|
| `greybox` | Scene JSON to `--out`, report on stdout. |
| `validate` | Report for `--scene`, or for a fresh generate when `--scene` is omitted. |
| `revise` | JSON Patch (add, remove, replace, test) applied to the brief, then a new scene. |
| `report` | Same check as validate. `--json` prints the report document; otherwise markdown. |

Exit `0` when the report has no errors. Exit `1` on `AE-LVL` errors. Exit `2` on usage, missing files, or JSON that does not parse. Warnings stay in the report and still exit `0`.

The JSON report is `aether.levelreport.v1`. It embeds the `aether.diag.v1` report, the pacing curve, sightline lengths, critical-path seconds, and a top-down SVG map.

## What the generator builds

Rooms are boxes on a  grid (`snap`, default 1 m). The join axis between a door and its neighbour stays flush even when that leaves the snap, so the opening is not a crack. Seed picks which end of a long room the next space grows from. Disconnected spaces are parked to the east so they show up as unreachable instead of being dropped.

| piece | rule |
|---|---|
| Walls, floor, ceiling | 0.2 m thick. Floor is the walk surface at the room pivot. |
| Door | Width and height from the brief, or from the capsule. Cut through both facing walls. |
| Stairs | Riser is `rise / steps` with `steps` chosen so the riser is at most `step_height`. Tread is 0.3 m. The flight is omitted when the run does not fit the room. |
| Ramp | Depth is `rise / tan(max_slope_deg)`. |
| Cover | Heights cycle 0.5 m, 1.0 m, 1.4 m. Count is `cover_density * floor_area / 16`, capped at 8. |
| Spawn block | 1.4 m tall, on the sightline, when `block_spawn_los` is set. |

Materials are a 1 m checker (`uv_scale` 1 on every brush) tinted by role: floor, wall, cover, ramp, stairs, spawn, threat, objective, landmark. The palette is the scene `materials` array.

Brush ids are `gb_{space}_{role}` plus a stable suffix. They do not depend on layout order. `revise` reuses previous room pivots for space ids that still exist, reapplies the scene `hand` map (`material`, `position`, `yaw`) onto matching brush ids, and keeps entities tagged `hand` that the generator did not emit.

`shortcut: stacked RoomShell floors are not used. Stairs cut a shaft out of the lower ceiling and the upper floor; two flights from the same room share that shaft only if they exceed the side slots. A playable hole wider than the 1.2 m flight needs a hand edit.`

## Checks (`AE-LVL`)

The traversal graph walks `door` links when the floor step is within `step_height` (or a jump covers the gap), `stairs` when the riser and run fit, `ramp` when the slope fits, and `jump` when the gap and rise fit the jump stats. On a single storey that fits the 128 m grid, the engine `GridNav` must also path from a player spawn to every objective. Vertical stacks skip that grid (`navmesh: skipped_vertical`).

| code | check |
|---|---|
| `AE-LVL-0001` | Brief schema or field checks. |
| `AE-LVL-0002` | An objective is not reachable, or the navmesh has no walk. |
| `AE-LVL-0003` | A space is not reachable from the player spawn. |
| `AE-LVL-0004` | Critical-path seconds are outside `critical_s` / `min_s`, or the sequence is broken. |
| `AE-LVL-0005` | Doorway narrower or shorter than the capsule. |
| `AE-LVL-0006` | Corridor or choke interior narrower than the capsule diameter. |
| `AE-LVL-0007` | Ceiling under standing height, or under crouch height when `crouch` is set. |
| `AE-LVL-0008` | Cover nearest-neighbour spacing outside `cover_spacing`. Warning. |
| `AE-LVL-0009` | Longest sightline in a space over `sightlines.max_m`. Warning. Tall cover is 1.0 m and up. |
| `AE-LVL-0010` | A player spawn can see an enemy spawn. |
| `AE-LVL-0011` | Adjacent beats differ by more than 0.75 intensity. Warning. |

The pacing curve is always in the report: beat id, space, intensity, and seconds from the player space along the traversal graph.

## Samples

`crates/aether-design/briefs/arena.json` is one shooter room. `corridor_hub.json` is entry → hall → hub. `tower.json` is three stacked landings. All three load through the scene graph and pass the checks.

There is no `samples/gate_sample` on this branch. `gap/ci-gates` is not merged here.
