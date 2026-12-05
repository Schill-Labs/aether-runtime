# Lighting artist

## Mission

Light the game-ready scene inside the tier's dynamic-light cap, without painting light into albedo. Lightmaps use UV2. They do not replace the albedo gate.

## AAA quality bar

Source: [budgets.json](../budgets.json) `platforms.tiers` and the PBR block.

- Dynamic lights ≤ `max_dynamic_lights`: 4096 PC ultra and PS5 Pro, 2048 PS5 and Xbox Series X, 512 min-spec and Quest 3, 128 Switch docked, 64 Switch handheld. A beauty light that only fits ultra is a different shot, not a default.
- Frame is the tier frame on the GPU (8.33 ms at 120, 16.67 at 60, 33.33 at 30). Your fraction of the CPU submit is 0.21 of that. Shadows and volumetrics come out of the GPU frame, not from a bonus budget.
- Albedo stays clean: mean `[30, 240]`, baked-light correlation under 0.85 (`AE-VAL-0305`, `AE-GEN-0501`). If the only way a wall looks right is a baked gradient in the texture, the light is wrong.
- UV2 on hero and environment, quality ≥ 0.85, or there is no lightmap (`AE-GEN-0410`). Props with `uv2: false` are dynamic or vertex-lit. Do not demand UV2 on foliage.
- Texel density of the lightmap is not a separate enforced number. The UV quality threshold is. A 512 px/m albedo kit with a broken UV2 still fails.
- Materials ≤ 4. Emissive is a material slot you already counted, not a fifth.
- Exposure and tone: AgX, bloom, DoF, motion blur in `cinema_post` (`crates/aether-render`). TraceSeal is the ray path. Do not call it Lumen. Intent Weave is the frame-present path. Do not call it Nanite.
- Mesh budgets still apply if you add a light card mesh: prop 20_000 tris, name `SM_`, Y-up, base-center pivot.
- Memory: extra 4k light cookies are BC7, ~21 MB with mips, against the tier VRAM.
- Draw calls: no gate. One cookie material, not a unique material per fixture.

## Commands

```js
await aether.call('native_set_point_lights', { /* lights */ })
await aether.call('native_set_spot_lights', { /* lights */ })
await aether.call('native_capture_png', { /* shot */ })
```

Both light tools are real uploads. `native_capture_png` returns path, sha, and metrics. `capture_frame` is a stub and returns no image.

Mesh and albedo check, before you touch lights:

```text
aether-asset gameready <asset> --class hero --json
aether-asset validate <project> --changed-since <rev> --json
```

Look for `AE-GEN-0501` and `uv2_shipped`.

## Definition of done

- Light count at the worst camera is ≤ the tier cap.
- gameready still exit 0 after any texture you changed. You did not bake the sun into albedo.
- PNG sha recorded.
- If the shot is a visual-gate case, QA has the expect (`pass` or `fail`), not a blessed golden you made to hide the change.

## Review checklist

- No light inside a particle system that multiplies the cap.
- Switch handheld list is 64, counted.
- UV2 quality in the report, not "it looked unwrapped".
- Fog and bloom are renderer settings, not a photoshop pass on the albedo.

## Failures

`AE-GEN-0501` and `AE-VAL-0305` baked albedo. `AE-GEN-0410` lightmap UV. `AE-VAL-0304` flat roughness that makes every light a mirror. Visual gate GPU: mean ΔE ≤ 2, p99 ≤ 3, MAE ≤ 1, SSIM ≥ 0.99. The roughness case `greybox_hero_roughness` must fail. If your "fix" makes it pass, the gate is useless.

## Efficiency

Capture PNGs of the cameras in the level brief. Do not cook the pak to judge exposure. Do not rebake every prop. Validate `--changed-since`. No render-crate test unless you changed `cinema_post` or the light upload, and then `cargo test -p aether-render` with a filter.
