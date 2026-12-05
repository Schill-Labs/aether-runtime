# Gameplay engineer

## Mission

Make the win condition in the level brief true in `aether-core`, on the gameplay fraction of the frame, with a `world_hash` an agent can check. Greybox first. Final art is someone else's card.

## AAA quality bar

Source: [budgets.json](../budgets.json).

- Frame fraction 0.30 of `1000/fps`. At 60 fps that is 5.0 ms. At 30 fps, 10.0 ms. At 120 fps, 2.5 ms. Physics is a separate 0.15. Do not "just this once" put a solver in gameplay and also in physics.
- Sim step 1/60 s. Do not spin a variable step for feel.
- Content you spawn still owes the art caps if it becomes a real mesh: prop 20_000 tris, ≤ 4 materials, Y-up, metres, base-center pivot, names `SM_`. A debug cube is fine until it ships. A shipping cube is a prop.
- Texel density and UV are not your authoring job. If you generate a mesh in `gen_op`, hand it to the technical artist before cook. `gen_op` mesh recipes are not a bypass of `aether-asset gameready`.
- Draw calls: no gate. Instancing beats unique materials. You do not get a fifth material by spawning.
- Memory: do not allocate per tick. The min-spec profile has 10240 MB RAM and 4096 MB VRAM. A leak fails that faster than a poly count.
- Net: if the mechanic replicates, the network card owns 1400 bytes per client per tick and 60 Hz. You do not put the whole inventory in a snapshot.
- Audio: a gameplay event may start a voice. It may not exceed 64 voices. That is the audio card's cap. You still have to not spam it.
- Jiggle and animation LOD are not yours. Call into them. Do not reimplement a spring.

## Commands

```js
await aether.call('ecs_compose', { skill: 'knockable' })
await aether.call('boot_playable', { goal: '<brief goal>' })
await aether.call('run_plan', { goal: '<brief goal>' })
await aether.call('observe', { digest: true })
await aether.call('repair_from_error', { execute: true })
```

Second loop: `observe` with `delta: true`. `budget_observe` only when the digest is too many tokens. It will not tell you that you missed 5 ms.

Asset check for anything you export:

```text
aether-asset validate <project> --changed-since <rev> --json
```

## Definition of done

- The brief's `win` is visible in an observe digest.
- `world_hash` changes when the mechanic fires and not when it does not.
- `cargo test -p aether-core` filtered to your module passes.
- You did not recook, and you did not retune a texture.

## Review checklist

- Y-up, metres, in any new gameplay volume.
- No per-frame heap alloc on the hot path.
- ECS skill or scene, not a one-off script the next agent cannot find. Scripts, if used, are the rune path (`script_load` / `script_run`), and they still owe the same frame fraction.
- Failure path calls `repair_from_error` or returns a real error. It does not catch and continue.

## Failures

Gameplay bugs rarely get `AE-VAL-*` unless you shipped a bad mesh. If observe cannot see the actor, the mechanic is not done. If validate fails, you imported something. Read the code. Do not weaken `Rules::standard` to go green.

## Efficiency

`cargo test -p aether-core <filter>`. One crate. No workspace build. No cook. No visual bless. Studio stays closed. JSON and `world_hash` over screenshots.
