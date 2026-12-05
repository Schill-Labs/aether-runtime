# Engine and rendering engineer

## Mission

Keep `aether-render` inside the platform profile: resolution, fps, VRAM, mesh-shader error, lights. Name the techniques with Aether's names. FrameGraph (Frostbite, O'Donnell, GDC 2017) is the prior art for a pass graph with transient targets. Intent Weave is ours. Do not port the talk's vocabulary into the crate names.

## AAA quality bar

Source: [budgets.json](../budgets.json) `platforms`, `cook`, `visual_gate`. The table in `platform.rs` is authoritative. The JSON is the copy agents read.

- `frame_budget_ms` = `1000 / target_fps`. PC ultra 8.33 ms at 120 fps, 3840×2160, 12288 MB VRAM, `meshlet_pixel_error` 1.0, 4096 lights, mesh shaders on. Switch handheld 33.33 ms at 30 fps, 1280×720, 1800 MB, error 2.8, 64 lights, mesh shaders off.
- CPU split is guidance (fractions in `guidance.frame_split_fraction`). The governor scales quality from fps. It does not schedule gameplay vs audio. Do not pretend a new pass is free because the fraction spreadsheet had slack.
- Triangle caps remain the asset gate (prop 20_000 … ui 2_000). The renderer does not get to ignore `AE-GEN-0204` by "handling it in mesh shaders".
- LOD: cook ratios `1, 0.75, 0.5, 0.25` are triangle keeps. Screen-size LOD is not implemented. Do not add a second undocumented switch.
- Texel density is not enforced. Streaming and the cook edge cap are. Cook clamps to 4096 / 2048 / 1024 by target. Quest 3 and Vision Pro return an error: no ASTC encoder. Do not silently emit BC for them.
- Draw calls: no cap in code. Mesh-shader tiers are costed by meshlets and triangles. On `mesh_shaders: false`, submits still hurt. Do not add a magic 2000-draw assert. Unity's batching manual is why people ask. Our answer is the material cap of 4 plus the mesh-shader flag.
- Memory: `max_vram_mb` and `max_ram_mb` on the profile. BC7 is 1 byte per texel. A pass that allocates a 4k RGBA16 target is 64 MB before you have drawn a mesh. Transient targets are the Frostbite lesson worth keeping.
- Visual gate, GPU: ΔE mean ≤ 2, p99 abs ≤ 3, MAE ≤ 1, SSIM ≥ 0.99, 512×288. Software profile is looser and is not a ship bar for a GPU change.
- PBR: GGX, IBL, the albedo and metal gates. You do not bypass `AE-VAL-0303` in the cooker to make a material "more forgiving".

Names, pivot, UV: you do not author them. You do not break Y-up or the UV2 threshold in a cooker change.

## Commands

```bash
cargo test -p aether-render
cargo test -p aether-host --test visual_regression -- --test-threads=1
```

```text
aether-bench fg-quality <capture-dir> <report.json>
aether-bench pipeline-subsystems
aether-cook --input <dir> --output <out> --target pc_min_spec
```

`aether-bench phase4` exists. Do not run it as a substitute for the visual gate. Agent eyes: `native_capture_png`, `native_render_status`, `native_meshlet_streaming_stats`. Not `budget_observe`.

## Definition of done

- The profile you changed still matches `budgets.json` or you updated the JSON in the same change. The test `studio_budgets_match_engine_rules` only locks validate rules and gameready sizes. Platform numbers can drift if you edit one side. Do not drift them.
- Visual gate matches `expect`.
- No new public name that says Lumen, Nanite, or FrameGraph.
- DLSS/FSR/XeSS stay behind their features and still require the vendor DLL.

## Review checklist

- `meshlet_pixel_error` moved only with a reason you can see in a capture.
- ASTC targets still error.
- Cook default lods unchanged unless the change is the cooker.
- A 120 fps tier was not "fixed" by dropping the profile to 60.

## Failures

`AE-COOK-0001` is reserved and not what the cooker returns today. Cook errors are strings from `aether-cook`, exit 1. Import texture overflow `AE-IMP-0302`, non-power-of-two BC warning `AE-IMP-0403`. Visual gate failure is a metric, not an `AE-` code. Read `report.json`.

## Efficiency

`cargo test -p aether-render <filter>`. One crate. GPU visual test only when pixels changed, `--test-threads=1`. Do not cook the full game. Cook a fixture directory. The DDC is there so you do not rebuild the world.
