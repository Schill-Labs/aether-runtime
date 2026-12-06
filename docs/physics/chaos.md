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
| Rigid solver | `chaos/solver`: SoA 6-DOF bodies with generational handles; box, sphere and plane shapes; dynamic AABB tree broadphase with a persistent pair cache; box-box SAT with clipping to 4-point manifolds, sphere-sphere, sphere-box, shape-plane; persistent manifolds with feature ids; TGS-soft substepping with warm starting, patch friction (2 tangent rows + twist), rolling resistance on single-point contacts, restitution with a velocity threshold, deterministic constraint order; union-find islands, per-island and partial (rubble) sleeping, wake propagation; state hash | done (debris and `ChaosScene` run on it; `chaos/debris.rs` adds destruction metadata and mirrors host planes/boxes/spheres; other host shapes and destructible hulls feed contacts through a `ContactSource`) |

## What is not done (read this before relying on it)

- **The rigid solver is not yet the engine's general rigid core.** It drives chaos debris only.
  `ParryPhysicsWorld` is unchanged (position-only, no rotation or inertia); retiring `physics.rs`
  and switching studio PIE onto `chaos::solver::RigidWorld` is not done.
- Solver shapes are box, sphere and plane only (debris chunks use their bounding box as the proxy).
  No capsule, convex hull, GJK/EPA, CCD, scene queries (raycast/sweep/overlap) or general joints.
- Single-threaded. A rayon narrowphase was tried and measured slower on the shared benchmark PC;
  a graph-coloured parallel solve is not written.
- Mass destruction misses the frame budget (see the numbers below): `wall10k` and `building2k`
  are well over target, `debris1k` p99 is over target on the busy machine.
- Partial (rubble) sleeping is a heuristic: an island of 32+ bodies in which at most 1 in 50 is
  still moving sleeps its quiet members. Large piles still sometimes stay awake for many seconds.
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
world step; percentiles are nearest-rank via `aether_core::bench_support::FrameStats`):

```
cargo run --release -p aether-core --example chaos_benchmark            # all scenarios
cargo run --release -p aether-core --example chaos_benchmark -- --scenario wall10k --trace
```

The benchmark prints the system CPU load sampled before the run. **Both columns were measured on a
shared developer PC that other agents kept busy** (the "after" runs report 100 % CPU load before
the run; several concurrent cargo builds), so p99 values carry large noise and are pessimistic.
"Before" is the old box-proxy solver (`chaos/rigid.rs`, removed); "after" is `chaos/solver`
(debris config: 4 substeps, 60 Hz soft contacts, 1 relax pass).

| Scenario | Before p50 / p99 ms | After p50 / p99 ms | Target p99 | Notes (after) |
| --- | --- | --- | --- | --- |
| stack10 (10 cubes) | 0.027 / 0.076, **collapses** | 0.015 / 0.059 | - | stands: top 4.743 m (ideal 4.750), drift 1.5 mm, sleeps |
| debris1k (1,000 boxes) | 6.2 / 13.4 (322 asleep at 10 s) | 1.17 / 9.9 | < 4 | all 1,000 asleep at 10 s; p50 is 5x lower, p99 misses the target on the loaded machine |
| building2k (2,000 slices) | 25.2 / 30.7 | 11.2 / 28.8 | < 8 | collapse p99 28.4; 1,563 of 1,900 still awake at 10 s |
| wall10k (10,042 bricks) | 151 / 275 | 64.1 / 199 | < 16 settled, < 33 collapse | collapse p99 309 (261 steps), settled p99 173; ~8,100 bodies; all asleep at the end |
| cloth100 | 7.6 / 10.1 | 7.6 / 21.3 | - | cloth code unchanged; p99 difference is machine load |

Notes:

- The wall10k cut was widened to the full 24 m wall width (`0..=30` discs instead of `0..30`). The old
  cut left an uncut 0.1 m strip at the +x edge; the old solver still collapsed the wall because its
  jittering debris kept breaking bonds, the new solver lets the cut bricks rest, so the upper wall
  stood. With the full cut both solvers face the same collapse.
- Per-phase solver means (wall10k, after): broadphase 2.4 ms, narrowphase 14.5 ms, plane/external
  contacts 4.0 ms, constraint solve 45.2 ms, islands 1.2 ms. The constraint solve dominates; the next
  steps are a graph-coloured parallel solve and cheaper box-box manifolds for resting contacts.
- **Verdict: the frame-budget targets are not met** for debris1k p99, building2k and wall10k.
  Stability targets are met (stacks, pyramid, pile sleep; see the solver tests).

Solver acceptance tests (`cargo test -p aether-core chaos::solver`, each run 3 times with an
identical state hash): 10-box stack stands 10 s with the top within 1 cm; 30-box stack stands;
210-box pyramid moves < 5 cm and sleeps; box on a 30 degree incline holds with mu 0.7 and slides
~4.7 m in 2 s with mu 0.3; spinning asymmetric body keeps bounded energy; 1,000-body pile settles
with >= 98 % asleep; a restless body does not keep a 100-body pile awake and a new touch wakes it.

## Gaps versus Unreal Chaos

- Geometry collection authoring is box-clipping Voronoi only (no mesh-authored internal faces,
  no per-cluster damage thresholds UI, no convex decomposition of arbitrary meshes beyond the convex
  source option).
- Rigid solver: warm-started manifolds and islands now exist, but no joints between arbitrary
  bodies, no CCD, no convex hulls/capsules, no scene queries and no parallel solve; Unreal's Chaos
  rigid solver remains far ahead on features and on multi-core throughput.
- Cloth: no GPU cloth, no painted max-distance maps, no mesh LOD blending.
- Soft bodies: no FEM materials beyond XPBD compliance, no cutting.
- Ragdolls: physical animation is joint-space motors only (no per-bone profile editor).
- Fields: a fixed set of field kinds, no field graphs or per-frame field networks.
- Networking: destruction state replication only (broken bonds), not full rigid state.
