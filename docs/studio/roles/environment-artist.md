# Environment artist

## Mission

Build the sets, kits, and foliage the level brief counted. Hit the class cap, the preset, and the UV rules. Do not restyle the bible.

## AAA quality bar

Source: [budgets.json](../budgets.json).

| Class | Tris | Texture edge | Size, m | Preset |
| --- | --- | --- | --- | --- |
| prop | 20_000 | 2048 | 0.05–4 | `prop` (same mesh defaults: collision box, uv2 false, lods `1, 0.5, 0.25`) |
| hero set | 120_000 | 4096 | 0.5–25 | `hero` or `environment` |
| foliage | 8_000 | 2048 | 0.2–30 | `foliage` (lods `1, 0.25`, collision none) |

`environment` preset: lods `1.0, 0.5`, `uv2: true`, `tex_max_px` 4096, BC7. Use it for shells and kits that need lightmaps. Use `prop` for dressing that does not.

Texel density guidance: 512 px/m on the kit, 1024 px/m on the hero set piece, 256 px/m on distant shells. A 2 m module at 512 px/m is a 1024 map, under the prop cap. Do not ship a unique 4k for every crate.

LODs: minimum 3 files (`_LOD1`, `_LOD2`) or `AE-VAL-0405`. Ratios are triangle keep fractions. Fix generates `0.5^level`. Screen-size switches are not a field you can set.

Materials ≤ 4. Y-up, metres, pivot at base center. UV0 for albedo. UV2 required for hero and environment, quality ≥ 0.85 or `AE-GEN-0410` and the UV2 file is not written. Normal maps: preset `normal_map`.

Draw calls: no gate. Four materials is the cap that protects min-spec. Memory: a 2048 BC7 map is ~5.3 MB with mips. Switch cook clamps the edge to 1024 even if you authored 2048.

Frame: you do not own a millisecond. You own triangle and lightmap cost the renderer has to chew inside the tier frame.

Names: `SM_<Kit>_<Piece>`, `T_<Kit>_<Map>`, `M_<Kit>`.

## Commands

```text
aether-asset import <src> --preset environment --json
aether-asset import <src> --preset prop --json
aether-asset import <src> --preset foliage --json
aether-asset gameready <asset> --class prop --json
aether-asset validate <project> --changed-since <rev> --json
```

`--class hero` only when the spec says hero. `--apply` after the report is clean. Collision hulls ≤ 16 (`AE-GEN-0301` if there is no hull).

## Definition of done

- Spec class matches the preset and the `--class` you passed.
- gameready exit 0. `stats.hash` and `uv2_quality` written on the spec.
- Validate exit 0 for your paths.
- Texel density is even across the kit at the guidance number. You checked with a checker, because the engine will not.

## Review checklist

- No centimetre export (gameready will divide by 100 and warn, and you should not need that).
- No baked AO in albedo.
- Foliage is not a 20k prop wearing a leaf texture.
- Lightmap UV on shells, not on small debris.

## Failures

`AE-GEN-0204` over triangle budget. `AE-GEN-0101` size band. `AE-GEN-0102` up axis. `AE-GEN-0103` pivot. `AE-GEN-0201` degenerate tris. `AE-GEN-0203` flipped normals over 5%. `AE-GEN-0410` UV2. `AE-VAL-0202` texture edge. `AE-IMP-0302` over the 16384 decoder cap. `AE-IMP-0602` FBX parse. Binary FBX needs Blender or you export glTF (`AE-IMP-0101`).

## Efficiency

Import and gameready in a script over the changed files only. `--json` into a folder of reports. Do not open Studio per mesh. Do not cook the level to see a material. `cargo test -p aether-assetkit` only if you changed the tool, which you should not.
