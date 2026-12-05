# Animator

## Mission

Clips, state, and secondary motion that stay on the rig the character card delivered. Retarget is a function in `aether-core`, not a hope that Mixamo "just works" at runtime without a coverage score.

## AAA quality bar

Source: [budgets.json](../budgets.json) `animation`, `gameready`, and the character row of `validate_rules`.

- Skeleton: ≤ 256 bones, humanoid coverage ≥ 0.95, no zero weights. Those are `AE-GEN-0601`–`0603` on the mesh, measured before you animate.
- Clip files that enter the asset tree: `A_<Name>`. The pattern has no `ANIM_` prefix.
- Sim step is 1/60 s. Animation update LOD is 60 / 30 / 15 Hz (`docs/ANIMATION_HANDOFF.md`). Author at 60. Distance drops the update. Do not author a 120 Hz clip and expect the sim to sample it that way.
- Jiggle (`crates/aether-core/src/jiggle.rs`) is spring chains on bones (hair, cape, tail), not cloth. Caps: 32 chains, 64 bones per chain, 32 colliders, 8 substeps, 12 m/s particle speed. Defaults: stiffness 0.55, damping 10, `fixed_dt` 1/60. Codes `AE-JIG-0001`–`0015` are in that file and **not** in `docs/diag/codes.json` yet. Read the log. Do not wait for `AE-GEN` to mention hair.
- Frame fraction 0.12. At 60 fps that is 2.0 ms. At 30 fps, 4.0 ms. A crowd of full-rate 256-bone rigs will not fit. Use the update LOD.
- The mesh under the clip still owes 80_000 tris (character) or 120_000 (hero), 3 LODs, ≤ 4 materials, Y-up, feet at the base-center pivot. You do not get to add bones by splitting the face into a second skeleton that skips the cap.
- Root motion in metres, Y-up. A centimetre clip on a metre mesh is a pop, and gameready will not fix the clip for you.
- UV and texel density: not yours, unless you are asking for a face ROM texture. Then it is `T_` and the character edge cap.

## Commands

```text
aether-asset gameready <mesh> --class character --json
aether-asset import <clip-or-mesh> --preset character --json
```

Runtime, after the mesh is in a scene:

```js
await aether.call('play_anim', { /* clip */ })
await aether.call('native_anim_editor', { /* clips, states */ })
```

`play_anim` and `native_anim_editor` are real. `native_control_rig` is partial and not bound to the scene skeleton. Do not block a cinematic on it. Retarget lives in `crates/aether-core/src/anim_editor.rs` and `smart_anim.rs` (`retarget_mixamo_clip`). Scene fixture: `scenes/smart_anim_sandbox.aether`, `scenes/jiggle_demo.json` (`aether.jiggle.v1`).

## Definition of done

- Coverage ≥ 0.95 on the rig you animated.
- Jiggle chain counts are inside the caps, or you did not add jiggle.
- `play_anim` on the greybox changes `world_hash`.
- Clip names match `A_`.
- You did not add a bone to cheat a deformation the mesh budget should have held.

## Review checklist

- Feet stay on the ground at the base pivot.
- LOD update rates still read at 15 Hz. If the clip only works at 60, it is a face cinematic, not locomotion.
- No `AE-JIG` limit diag in the jiggle log.
- Blend spaces and the graph are data in `anim_graph_data`, not an unreproducible editor session.

## Failures

Rig codes above. `AE-IMP-0602` if the clip's FBX did not parse. `AE-GEN-0101` if you scaled the character to fit a scene. Jiggle limit diags from `jiggle.rs`. A visual pop that is actually a 100× root is not a "feel" bug.

## Efficiency

Iterate with `play_anim` and `observe({ digest: true, delta: true })`. Do not cook. Do not open the Win32 sequencer for a curve you can put in the clip. Test `cargo test -p aether-core` with a filter for the animation module you touched, not the net suite.
