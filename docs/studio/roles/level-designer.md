# Level designer

## Mission

Turn the pitch into a space measured in metres, with a start, a win, and a count of each asset class. Blockout is legal art. Off-budget final art is not.

## AAA quality bar

Source: [budgets.json](../budgets.json).

- Longest axis in `[0.01, 500]` metres. Y-up. Pivot of each piece at the base center.
- Class caps you order against: prop 20_000 tris / 2048 px, hero 120_000 / 4096, character 80_000 / 4096, foliage 8_000 / 2048, ui 2_000 / 4096. Size bands: prop `[0.05, 4]` m, hero `[0.5, 25]`, character `[1.0, 2.5]`, foliage `[0.2, 30]`, ui `[0.01, 1]`.
- LOD minimum 3. Materials ≤ 4 per mesh. Preset `level` has empty `lods` and collision `none` because a map is not a prop.
- Texel density guidance: 512 px/m where the player walks, 256 px/m on shells the camera never reaches, 1024 px/m on the one hero set piece. Epic switches LODs by screen fraction, not distance. Aether does not store that fraction. You still place large and small props knowing a small prop drops LOD first if a screen-size scheme is added later. Today the keep-ratios are in the preset (`environment` is `1.0, 0.5`).
- Frame: your encounter count has to fit the tier. A Switch handheld layout does not get PC-ultra light counts (64 dynamic lights vs 4096).
- Naming: `SM_` for blockout meshes that ship as meshes. The pattern fails `AE-VAL-0101` otherwise.

Draw calls: no gate. Keep each prop to one or two materials so min-spec and Switch (`mesh_shaders: false`) do not drown in submits. Review heuristic in `guidance.draw_calls` is 1000 on Switch handheld and 2500 on min-spec, for the whole view, not per mesh.

## Commands

Author [templates/level-brief.md](../templates/level-brief.md). Then:

```text
aether-asset import <blockout> --preset level --json
aether-asset validate <project> --changed-since <rev> --json
aether-asset plan <project> --json
```

Greybox play: `load_scene` or `boot_playable`, then `observe({ digest: true })`.

## Definition of done

- `level-brief.json` validates against `templates/level-brief.schema.json`.
- Import exit 0. Validate exit 0 on the changed rev.
- `class_mix` × triangle caps is written in the brief notes if it is ugly.
- `world_hash` recorded for the greybox.

## Review checklist

- Player start is inside the metres box.
- Win and fail are observable, not vibes.
- No mesh uses a fifth material.
- Scale is metres. A 400 cm room is a 4 m room.

## Failures

| Code | Meaning |
| --- | --- |
| `AE-IMP-0605` | Map, LDtk, or Tiled file did not parse |
| `AE-VAL-0403` | Extent outside `[0.01, 500]` m |
| `AE-VAL-0404` | Dominant axis is not Y |
| `AE-VAL-0101` | Name failed the prefix pattern |
| `AE-REF-0001` | A reference does not resolve. There is no who-uses tool. `plan` lists actions. |

## Efficiency

One validate per brief revision, with `--changed-since` and `--json`. Do not recook the level to see a wall move. Test nothing in Rust unless you changed a parser. Studio GUI is slower than the CLI for the same import.
