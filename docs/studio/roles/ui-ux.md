# UI / UX

## Mission

Ship HUD and menus that read at the tier's resolution and stay inside the ui class. Pretty plates that blow the texture cap are a bug.

## AAA quality bar

Source: [budgets.json](../budgets.json).

- Class `ui`: 2_000 tris, texture edge 4096, size `[0.01, 1]` m. That size band is for a mesh in the world. A screen-space widget still uses the tri and texture caps if it is validated as a mesh.
- Presets: `ui` and `ui_texture` (sRGB, no LOD chain, no collision). Do not run the HUD through `environment`.
- Names: the pattern has `SM_`, `T_`, `M_`. It does not have `WBP_`. A widget texture is `T_<Screen>_<Part>`. A mesh quad is `SM_`. An Epic `WBP_` name will fail `AE-VAL-0101` until a project rules file extends the regex. Extend it in `aether.rules.json` if the project truly needs the prefix. Do not silently rename the gate.
- Materials ≤ 4 per mesh. One atlas beats four plates.
- Texel density guidance does not map cleanly to UI. Budget in screen pixels: a 1920-wide bar does not need a 4096 map. 1024 is enough for most HUD. 4096 is the cap, not the target. Switch handheld output is 1280×720. A 4k plate there is memory, not sharpness.
- Memory: 4096 BC7 ≈ 21 MB with mips. Min-spec VRAM is 4096 MB for the whole frame. Do not spend it on nine-slice sources you could atlas.
- LODs: ui preset has empty `lods`. The validator's minimum of 3 applies to meshes that go through the mesh rules. A tiny HUD quad should still not invent three LODs of a button. If `AE-VAL-0405` fires, generate the levels or scope the rule in `aether.rules.json` for that folder. Do not ignore the code.
- Font and contrast are your quality bar beyond the engine. The engine will not fail a low-contrast label.
- Frame: UI submit sits in the 0.21 render fraction. A transparent stack of full-screen quads is overdraw, same as VFX.
- Pivot: if the mesh is in the world, base center and Y-up still apply (`AE-GEN-0103`). Screen-space widgets should not be run through `gameready --class ui` unless they are world meshes. Class `ui` will also try to fit them into `[0.01, 1]` m.
- Draw calls: no gate. One material per screen.

## Commands

```text
aether-asset import <src> --preset ui --json
aether-asset import <src> --preset ui_texture --json
aether-asset validate <project> --changed-since <rev> --json
aether-asset gameready <mesh> --class ui --json
```

Use gameready on world meshes only. Review pixels with `native_capture_png` at the tier resolution, not at 4k on a handheld layout.

## Definition of done

- Every shipped texture is `T_` or the project regex was updated on purpose.
- Validate exit 0.
- Atlas count and the 2_000-tri cap are true for any mesh.
- The screen is readable at `switch_handheld` resolution if that tier is in the pitch. If the pitch is PC-only, say so.

## Review checklist

- No baked lighting check on a flat color that is supposed to be flat UI. If you gameready it, `AE-VAL-0304` (flat roughness) and albedo range can fire. World-lit UI must satisfy them. Unlit HUD should stay on the texture preset and out of gameready.
- Hit targets are not implied by a 4k texture.
- Focus order exists for anything the player confirms. The engine will not test that for you.

## Failures

`AE-VAL-0101` name. `AE-VAL-0201` / `AE-GEN-0204` over 2_000 tris. `AE-VAL-0202` edge over 4096. `AE-IMP-0302` over 16384. `AE-GEN-0101` world mesh outside `[0.01, 1]` m.

## Efficiency

Import textures in a CLI loop. Do not lay out one icon in Studio at a time. Do not cook. No crate test unless you changed a UI renderer, then `cargo test -p aether-render` filtered to that module.
