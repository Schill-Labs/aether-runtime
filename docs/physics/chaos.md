# Chaos physics suite (`aether_core::chaos`)

A universal destruction / cloth / soft-body / ragdoll / field suite stepped by one fixed-timestep
driver, `ChaosScene`, against `ParryPhysicsWorld`. The older `chaos_physics.rs` is untouched and
still compiles; vehicles were deliberately not extended.

## What exists

| Area | Implementation | Status |
| --- | --- | --- |
| Architecture | `ChaosScene` fixed-step accumulator (`step`, `step_fixed`), generational `Handle`s, preallocated `Pool<T>` with fallible `alloc` (`PoolFull`), FNV-1a `state_hash`, SplitMix64 RNG | done |
| Fracture authoring | Voronoi (uniform, clustered, radial, slice, brick patterns) by half-space clipping of convex polyhedra, cluster hierarchy (farthest-point + Lloyd), bonds from touching faces, anchors, JSON asset round trip, topology hash | done |
| Damage model | Per-bond strength from material, radial/point/line damage with falloff, impact damage from rigid collisions, strain fields, break and spawn budgets (FIFO queues spread a collapse over frames), incremental support / island split, tiny fragments become particles | done |
| Materials | Concrete, Brick, Wood (grain-oriented), Glass (radial), Metal (ductile, plastic strain) | done |
| Replication | `CDS1` payload: topology hash + sorted delta-varint broken-bond ids; decode rejects wrong topology | done |
| Cloth | XPBD stretch/shear/bend, long-range attachments, self-collision, world collision (planes analytic, others via parry point projection), analytic character colliders, tearing, wind, bone pins | done |
| Soft bodies | Tetrahedral XPBD: edge + tet-volume constraints and a global pressure constraint | done |
| Ragdolls | Ball, cone-twist and limited-hinge joints (Mueller-style angle limits), powered pose-matching motors, get-up blend, settle events | done |
| Fields | Radial (impulse or acceleration), directional wind with value noise, vortex, attractor, kill, strain; shapes global/sphere/box/capsule; falloffs; per-class masks | done |
| Scene document | `<scene>.chaos.json` sidecar (destructibles, cloths, softs, fields) | done |
| Agent tool | `native_chaos_scene` (aether-host): fracture, set_material, apply_damage, add_field, step, stats | done (own sandbox world) |

## What is not done (read this before relying on it)

- **Rigid contacts are a debris-grade solver, not a general one.** Bodies are oriented-box proxies
  with corner-in-box contacts and position-level friction. A perfectly aligned **10-high stack does
  not stand** (the `stack10` benchmark scenario reports the collapse honestly: top height
  0.25 m against an ideal 4.75 m). Short stacks and piles settle and sleep; tall stacks need a real
  manifold/warm-started solver.
- `ParryPhysicsWorld` itself is unchanged: it is still position-only, with no rotation or inertia.
  The package P1 rewrite (a real rigid core, retiring `physics.rs`, switching studio PIE) was **not**
  started. Chaos debris uses its own `RigidPool`.
- No `ChaosScene::step` wiring into `sim.rs` or the player runtime yet, and the editor scene is not
  mirrored by the agent tool sandbox.
- Ragdolls collide with the world one way only (no push-back on dynamic world bodies).
- Cloth keeps its own world-collision code (the shared `worldcol` helper is used by soft bodies and
  ragdolls).
- No GPU path, no continuous collision detection, no allocation-free guarantee test.
- Tight tolerance: with the default (stiff) soft-body compliance a high drop squashes only a few
  percent; the squash test uses a softer compliance. Very soft settings can invert tetrahedra on hard
  impacts (`stats().min_tet_ratio` reports it).

## Measured numbers

Command (release build, single thread, fixed dt = 1/60 s, 600 steps, wall-clock per step including the
world step), on a shared, busy developer PC (numbers carry noise):

```
cargo build --release -p aether-core --example chaos_benchmark
target/release/examples/chaos_benchmark.exe            # all scenarios
target/release/examples/chaos_benchmark.exe --scenario debris1k --assert-p99-ms 16
```

| Scenario | p50 ms | p99 ms | max ms | Notes |
| --- | --- | --- | --- | --- |
| wall10k (10,042 bricks, cut at 3 m) | 151 | 275 | 383 | ~8,000 bodies peak; far over a 16 ms frame budget |
| building2k (2,000 slices) | 25.2 | 30.7 | 37.0 | 1,900 bodies peak |
| cloth100 (100x100 cloth, sphere, wind) | 7.6 | 10.1 | 11.4 | 10,000 particles; the scenario's own quality metrics (max_stretch 2.6, min gap to sphere 12.1 m, wind-driven) show the cloth is blown far off rather than draped, so only the timing is meaningful; draping is covered by the unit tests |
| stack10 | 0.027 | 0.076 | 0.088 | stack collapses (see above) |
| debris1k (1,000 boxes) | 6.2 | 13.4 | 19.3 | 322 asleep at the end of 10 s |

Verdict: cloth100 and debris1k fit a 16 ms frame; building2k and wall10k do not. A frame-budget
claim for mass destruction is **not** supported by these numbers. Tests: 42 chaos unit tests pass;
clippy (`-D warnings`) is clean for aether-core and aether-host.

## Gaps versus Unreal Chaos

- Geometry collection authoring is box-clipping Voronoi only (no mesh-authored internal faces,
  no per-cluster damage thresholds UI, no convex decomposition of arbitrary meshes beyond the convex
  source option).
- Rigid solver: no warm starting, islands, joints between arbitrary bodies, CCD or contact
  manifolds; Unreal's PBD rigid solver with collision constraint rule graph is far ahead.
- Cloth: no GPU cloth, no painted max-distance maps, no mesh LOD blending.
- Soft bodies: no FEM materials beyond XPBD compliance, no cutting.
- Ragdolls: physical animation is joint-space motors only (no per-bone profile editor).
- Fields: a fixed set of field kinds, no field graphs or per-frame field networks.
- Networking: destruction state replication only (broken bonds), not full rigid state.
