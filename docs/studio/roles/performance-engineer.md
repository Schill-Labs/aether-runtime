# Performance engineer

## Mission

Spend the tier's frame and its memory, and prove it with a bench or a capture. A screenshot of a counter in Studio is not a result. `budget_observe` is a token cap. Do not put it in a perf report.

## AAA quality bar

Source: [budgets.json](../budgets.json).

- Frame: `1000/target_fps`. Worked splits use `guidance.frame_split_fraction`: gameplay 0.30, animation 0.12, physics 0.15, audio 0.06, network 0.06, render submit 0.21, slack 0.10. GPU is parallel and gets the whole frame. 16.67 ms is the 60 fps tier only. 33.33 ms is 30 fps. 8.33 ms is 120 fps. id's public line is holding above 60 Hz on the platforms they chose. Our Switch profiles chose 30. Report the tier you measured.
- Triangles and texture edges are the asset gates. A perf win that raises prop above 20_000 is an art-budget change, not a renderer trophy. Say so.
- `meshlet_pixel_error` is the LOD quality knob on mesh-shader tiers (1.0 ultra, 1.8 min-spec, 2.8 Switch handheld). Screen-size LOD switches are not in the engine. Do not file a bug that LOD1 should pop at "50% screen" unless you are proposing that feature in a TDD.
- Texel density guidance (512 / 1024 px/m) is a memory lever. The enforced lever is `texture.max_px` plus the cook clamp. BC7 ≈ 1 byte/texel, ×4/3 for mips.
- Draw calls: no enforced cap. Heuristic for review only, `guidance.draw_calls`: 1000 Switch handheld, 2500 min-spec, and only when `mesh_shaders` is false. Do not fail CI on it.
- VRAM and RAM: the profile fields. Ultra 12288 / 24576 MB. Switch handheld 1800 / 3200 MB.
- Audio 64 voices, 10 ms buffer. Net 1400 bytes/tick. Jiggle 32×64. Those are perf bugs when content crosses them, and they already have owners.
- Visual gate is the quality floor under a perf change. GPU SSIM ≥ 0.99, mean ΔE ≤ 2. A faster frame that fails the gate is a different image, not an optimization.

## Commands

```text
aether-bench pipeline-subsystems
aether-bench fg-quality <capture-dir> <report.json>
aether-bench preflight <contract.json> <left.json> <right.json>
aether-bench compare
aether-bench audit-retained <evidence-dir>
aether-cook --input <dir> --output <out> --target <tier>
```

`aether-bench subsystems` is the alias of `pipeline-subsystems`. Host stats: `native_render_status`, `native_meshlet_streaming_stats`, `native_graphics_capabilities`. Pixels: `native_capture_png`.

Asset side, when the cost is content:

```text
aether-asset validate <project> --changed-since <rev> --json
aether-asset gameready <asset> --class prop --json
```

## Definition of done

- The report names the tier, the frame time, and the command.
- A number moved, and the visual gate `expect` still holds if pixels were in play.
- You did not raise a triangle cap to buy the number.
- DDC was warm for the second cook, so you did not compare a cold cache to a hot one.

## Review checklist

- CPU fractions still sum to 1. You did not add a row without shrinking another.
- Light count versus `max_dynamic_lights`.
- No `--force` cook in the numbers you published.
- `phase4` output is labeled `phase4`, not "the bench".

## Failures

Cook exit 1 (string on stderr, not `AE-COOK-0001`, which is reserved). Gameready `AE-GEN-0204` when art is over budget and someone hoped the renderer would cope. Visual gate metric breach. A flake of the 150 ms net test is not your perf regression. Do not mix the two in one report.

## Efficiency

Bench the subsystem you changed. `cargo test -p aether-render` or `-p aether-host` with a filter. One cook of the fixture, then a cached cook. Do not package a player to read a CPU timer. JSON in, JSON out.
