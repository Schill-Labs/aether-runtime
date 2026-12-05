# Physics parity: status and evidence

Status words: **done** (implemented, tested), **partial** (works within stated limits),
**not started**. Evidence is a test name or benchmark scenario in `aether-core`.

| Id | Item | Status | Evidence / gap |
| --- | --- | --- | --- |
| P1 | Rigid core: `ParryPhysicsWorld` as a real rigid solver, retire `physics.rs`, switch studio PIE | **not started** | `ParryPhysicsWorld` is unchanged (position-only). Chaos debris uses its own box solver (`chaos/rigid.rs`): `debris_settles_and_energy_does_not_explode` passes; the 10-high stack in `chaos_benchmark --scenario stack10` **does not stand**; the 1,000-body pile (`debris1k`) settles and sleeps (322 of 1,000 asleep after 10 s, p99 13.4 ms) |
| P2 | Constraints / ragdoll | partial | Ragdoll joints (ball, cone-twist, hinge, powered motors, get-up) in `chaos/ragdoll.rs`; tests `ragdoll_falls_settles_respects_limits_and_world`, `powered_ragdoll_holds_pose_and_getup_blends_out`. No general rigid-body joints |
| P3 | True Voronoi destruction | done | `chaos/fracture.rs` half-space clipping; tests `voronoi_partitions_the_box_volume`, `all_patterns_author_and_roundtrip`, `incremental_support_matches_full_recompute`, `replication_roundtrip_reproduces_structure`; 10k-brick wall runs but p99 275 ms (over frame budget) |
| P4 | Cloth | done | `chaos/cloth.rs` XPBD with tearing and self-collision; tests `cloth_drapes_over_sphere_without_passing_through`, `cloth_tears_when_overstretched`, `cloth_self_collision_keeps_layers_apart`; 10k particles p99 10.1 ms (timing only; the benchmark scene is wind-blown, not a draping check) |
| P5 | Soft bodies | done | `chaos/soft.rs`; tests `soft_cube_squashes_on_impact_preserves_volume_and_never_inverts`, `soft_ball_pressure_inflates_and_rests_on_sphere_without_penetration` |
| P6 | Physics recorder / volumes | **not started** | Force/kill/strain *fields* exist (`chaos/fields.rs`); there is no recorder and no general physics-volume component |
| P7 | Integration | partial | `ChaosScene` sidecar document and the `native_chaos_scene` agent tool exist; stepping from `sim.rs` / the player runtime is not wired |
