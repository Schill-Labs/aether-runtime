# VFX

## Mission

Ship bursts, trails, and decals that survive the material cap and the tier's light cap. Overdraw is the frame cost. A flipbook that fills the screen fails even when the triangle count is tiny. Naughty Dog's 2016 VFX note is the right instinct: shrink the quad to the frame that is actually opaque.

## AAA quality bar

Source: [budgets.json](../budgets.json).

- Meshes you do spawn (debris, beams) use class `prop` unless the spec says hero: 20_000 tris, 2048 edge, ≤ 4 materials, LOD minimum 3, Y-up, base-center pivot, name `SM_` or `T_`.
- Textures: preset `texture` or `ui_texture` only if it is genuinely UI. Flipbooks are `T_`. Edge ≤ the class cap. 512 px/m is the wrong unit for a camera-facing card. Budget the card in screen pixels and keep the map at 1024 or 2048, not 4096, unless it is a hero moment.
- Additive cards ignore albedo-mean checks only when they are not validated as world albedo. If you run them through gameready as meshes, `AE-VAL-0302` will fire on a white plate. Author them as textures, not as lit props.
- Lights inside an effect count toward `max_dynamic_lights`: 64 Switch handheld, 512 min-spec, 4096 PC ultra. A spark that spawns a light per particle is a bug on every tier but ultra, and it is still rude on ultra.
- Frame: VFX spends the GPU frame and the render-submit fraction (0.21). It does not get its own 16.6 ms. At 30 fps you have 33.33 ms total, not 33.33 plus a particle exception.
- Draw calls: no gate. One material per effect. The fourth material slot on a prop is not your spare.
- UV: one atlas, no lightmap UV on a particle card. `uv2` stays false.
- Memory: BC7 1 byte/texel. A 2048 flipbook is ~5.3 MB with mips. Do not ship uncompressed RGBA for a puff of smoke.

## Commands

GPU particles that actually configure the renderer:

```js
await aether.call('native_gpu_particles', { /* renderer config */ })
await aether.call('native_spawn_particles', { /* fire-embers emitter only */ })
```

`native_spawn_particles` is partial: fixed fire-embers emitter. `native_niagara_vfx` is partial: preset maps to GPU particles, fluid solver is not rendered. `vfx_latch` is a stub hash. Do not build a shot on it. `gen_op` with op `vfx` and recipe `burst`, `fountain`, `spark`, `smoke`, or `ember` is the procedural world op, then `gen_seal` for a digest.

Mesh debris still walks the asset CLI:

```text
aether-asset import <src> --preset prop --json
aether-asset gameready <asset> --class prop --json
```

Picture for review: `native_capture_png`. Not `capture_frame` (stub, returns no image).

## Definition of done

- The effect uses one material and stays under the tier light cap at peak.
- Any mesh in the effect has gameready exit 0.
- A PNG from `native_capture_png` matches the bible.
- You can name the recipe or the native tool, and it is not `vfx_latch`.

## Review checklist

- Quads are tight to the opaque pixels.
- No 4k unique texture per spark.
- No fifth material "just for the glow".
- Destroyed props, if simulated, stay inside hull count 16. `native_chaos_destruction` is partial (standalone sim, scene spawn is cubes). Do not promise rigid-body debris from it.

## Failures

`AE-VAL-0203` too many materials. `AE-VAL-0202` texture edge. `AE-GEN-0204` debris over the prop cap. `AE-IMP-0310` image decode. Overdraw will not get a diag code. The visual gate will, if you changed a golden: GPU mean ΔE ≤ 2, SSIM ≥ 0.99.

## Efficiency

Tune in `native_gpu_particles` and a PNG, not a full cook. Do not rebake the level. Test `cargo test -p aether-render` only when you change `particles.rs`, `gpu_particles.rs`, or `niagara_vfx.rs`.
