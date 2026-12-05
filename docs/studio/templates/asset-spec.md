# Asset spec

One asset, one file. This is the brief Guerrilla-style outsourcing needs, filled with Aether fields so `gameready` can grade it.

- **Name:** must match `^(SM|SK|T|M|A|VO)_[A-Za-z0-9_]+$`.
- **Class:** `prop`, `hero`, `character`, `foliage`, or `ui`.
- **Preset:** `prop`, `hero`, `character`, `foliage`, `environment`, `ui`, `ui_texture`, `mesh`, `normal_map`, `texture`, `audio`, `material`, or `level`.
- **Tris, LOD0:** the class cap in `budgets.json` (`mesh.tris.max`). LOD keep-ratios: preset `lods`, or cook `1.0, 0.75, 0.5, 0.25`. Not screen-size fractions.
- **Texture edge:** class `texture.max_px`. State texel density as guidance (512 or 1024 px/m) and the chart size in metres.
- **Materials:** ≤ 4 (`AE-VAL-0203`).
- **Size, metres:** class band in `gameready.class_size_m`. Longest axis also inside `[0.01, 500]`.
- **Pivot / up:** base center, Y-up.
- **Collision:** preset value (`box`, `convex`, `capsule`, `none`). Hulls ≤ 16.
- **UV:** UV0 for the material. UV2 required when the preset has `uv2: true` (hero, environment). Quality ≥ 0.85.
- **Rig, characters only:** ≤ 256 bones, humanoid coverage ≥ 0.95, no zero weights.
- **Tier note:** if the ship target is Switch, cook clamps textures to 1024 even when the class allows 4096.
- **Done command:**

```text
aether-asset import <src> --preset <preset> --json
aether-asset gameready <asset> --class <class> --json
```

Exit 1 on any error in that JSON. Warnings (`AE-GEN-0102`, `AE-GEN-0103`, `AE-GEN-0202`, `AE-GEN-0203`, `AE-GEN-0301`, `AE-GEN-0501`, `AE-GEN-0601`–`0603`) are fixed before `--apply` unless the art director has accepted that specific code in writing.

Reference: the art bible section this asset must satisfy. No new style in the spec.
