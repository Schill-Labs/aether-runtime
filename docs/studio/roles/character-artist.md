# Character artist

## Mission

Deliver a skinned mesh in the character size band, under the triangle cap, with a rig the gate can score. Clothing detail that blows the cap becomes a hero prop or it goes.

## AAA quality bar

Source: [budgets.json](../budgets.json) `validate_rules` and `gameready`.

- Class `character`: 80_000 tris, texture edge 4096, size `[1.0, 2.5]` m. A mount or a giant is class `hero` (120_000 tris, `[0.5, 25]` m) and the spec must say so.
- Preset `character`: capsule collision, mesh-default lods `1, 0.5, 0.25`, uv2 false unless the spec demands lightmaps. Faces that need unique pixels use 1024 px/m guidance on the head chart and 512 px/m on the body. 2048 px/m is first-person hands only.
- LODs: minimum 3. Keep-ratios, not screen coverage. Hair cards count toward the 80_000.
- Materials ≤ 4. Head, body, eyes, and one extra is the whole budget. A fifth material is `AE-VAL-0203`.
- Bones ≤ 256 (`AE-GEN-0601`). Humanoid map coverage ≥ 0.95 (`AE-GEN-0602`). Zero-weight vertices `AE-GEN-0603`.
- Jiggle chains, if you author them, are the animator's budget too: 32 chains, 64 bones each, 32 colliders. Hair that needs more is a tech-art problem, not a quiet override.
- Y-up, metres, pivot at the base center (feet). Name `SK_<Who>`. Textures `T_<Who>_<Map>`.
- Albedo `[30, 240]`, metal binary, roughness varied, no baked light. Normals via preset `normal_map`.
- Memory: 4096 BC7 ≈ 21 MB with mips, per map. Four maps are already most of a min-spec character.
- Draw calls: no gate. Four materials is the limit that matters.
- Frame: skinning runs in the animation fraction (0.12 of the tier frame). A 200-bone crowd is how that fraction disappears. LOD the skeleton with the mesh.

Naughty Dog's weapon cap of 25_000 tris is a useful face/prop target. It is not the character cap.

## Commands

```text
aether-asset import <src> --preset character --json
aether-asset gameready <asset> --class character --json
aether-asset validate <project> --changed-since <rev> --json
```

FBX skin: Studio's own note says binary FBX skinned meshes import as static unless the path you used preserves skin. Prefer glTF with joints. `AE-IMP-0602` is a parse failure. `AE-IMP-0101` is missing Blender.

## Definition of done

- gameready exit 0, `humanoid_coverage` ≥ 0.95, `stats.hash` on the spec.
- Bone count ≤ 256 in the report.
- Validate exit 0.
- Pivot at the feet in metres, not at the pelvis in centimetres.

## Review checklist

- Capsule collision, hulls ≤ 16.
- No zero weights on the silhouette.
- LOD1 is about half the triangles, not a hidden copy of LOD0.
- Materials named `M_` and ≤ 4.

## Failures

`AE-GEN-0601`, `AE-GEN-0602`, `AE-GEN-0603` rig. `AE-GEN-0204` triangles. `AE-GEN-0101` height. `AE-GEN-0103` pivot. `AE-VAL-0405` missing LODs. `AE-VAL-0202` a 8192 face map.

## Efficiency

One character per gameready invocation. JSON, not the viewport, for the coverage number. Do not recook the game to see the mesh. Do not run net tests. `play_anim` only after the mesh validates, and that is the animator's loop.
