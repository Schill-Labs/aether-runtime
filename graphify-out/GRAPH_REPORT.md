# Graph Report - aether-runtime  (2026-12-01)

## Corpus Check
- 199 files · ~163,928 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 7 file(s) not represented in the graph (top: (none) 3, .toml 2, .mdc 1)

## Summary
- 2413 nodes · 4962 edges · 110 communities (96 shown, 14 thin omitted)
- Extraction: 90% EXTRACTED · 10% INFERRED · 0% AMBIGUOUS · INFERRED: 486 edges (avg confidence: 0.85)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `5e8f08e3`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- rt_engine.rs
- .dispatch
- Input
- scripts
- PhysicsEngine
- .frame
- bench-soa.mjs
- bench-verify.mjs
- .call
- index.ts
- Scorecard.ts
- LaneBake.ts
- aether-core/src/lib.rs
- manifest.json
- rt.rs
- compilerOptions
- WorldHash.ts
- ClipGraph
- src/pack_latch.rs
- BehaviorForest
- Composer.ts
- Game.ts
- IntentWeaver
- catalog.rs
- .lockstepTick
- bench-navmesh.mjs
- .loadWorld
- ease.rs
- World.ts
- bench-agent.mjs
- server.mjs
- ToolRuntime
- ecs_catalog.rs
- src/game_port.rs
- World
- PackLatch
- CommandLog
- GamePort.ts
- three
- src/gen_ops.rs
- json
- UndoStack
- .values
- .publishReplica
- UndoStack
- aether-agent/src/lib.rs
- assembly/tsconfig.json
- assets.rs
- instantiate
- physics.d.ts
- memory
- dispatch.rs
- net.rs
- Renderer
- mesh.rs
- paid_pack.rs
- stability.rs
- aether-render/src/lib.rs
- .constructor
- eval-agent-game-build.mjs
- bench-nav.mjs
- pose_seal.rs
- GridNav
- density.rs
- bench-scorecard.mjs
- probe.rs
- steps
- ref_node_fs
- hash.rs
- package.json
- ref_node_url
- .applySceneDoc
- quality.rs
- compose.rs
- PaidPack.ts
- .listCatalog
- export_scene
- DensityGpu
- scripts
- btreemap
- StabilitySoak.ts
- GpuState
- AgentRuntime.ts
- eval_game_build.rs
- FlowField
- bench-ecs-compose.mjs
- bench-cold.mjs
- bench-net.mjs
- entitlements.mjs
- play.rs
- bench-fill.mjs
- aether-host
- .dispatchPaidImport
- ci-eval-game-build.sh
- self-check.mjs
- neon_grid
- bench-density.mjs
- usd_connect.rs
- bench-raster.mjs
- tool_dispatch.rs
- plan_goal
- jobs.rs
- dcc_author.rs
- benches/game_port.rs
- benches/gltf_latch.rs
- net_cal.rs
- benches/pack_latch.rs
- dependencies

## God Nodes (most connected - your core abstractions)
1. `ToolRuntime` - 85 edges
2. `AgentHost` - 84 edges
3. `Game` - 82 edges
4. `scripts` - 36 edges
5. `World` - 31 edges
6. `Renderer` - 29 edges
7. `agent_scorecard()` - 22 edges
8. `TraceSealer` - 21 edges
9. `Input` - 21 edges
10. `MeshInstance` - 20 edges

## Surprising Connections (you probably didn't know these)
- `main()` --calls--> `plan_goal()`  [INFERRED]
  crates/aether-agent/benches/tool_dispatch.rs → crates/aether-agent/src/plan.rs
- `main()` --calls--> `ease_measure_json()`  [INFERRED]
  crates/aether-agent/examples/ease_bench.rs → crates/aether-agent/src/ease.rs
- `plan_goal()` --calls--> `list_scene_names()`  [INFERRED]
  crates/aether-agent/src/plan.rs → crates/aether-agent/src/catalog.rs
- `author_tokens()` --calls--> `estimate_tokens()`  [INFERRED]
  crates/aether-agent/src/gen_ops.rs → crates/aether-agent/src/probe.rs
- `budget_observe()` --calls--> `world_hash()`  [INFERRED]
  crates/aether-agent/src/probe.rs → crates/aether-agent/src/hash.rs

## Import Cycles
- 2-file cycle: `crates/aether-agent/src/dispatch.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/dispatch.rs`
- 2-file cycle: `crates/aether-agent/src/ease.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/ease.rs`
- 2-file cycle: `crates/aether-agent/src/ecs_catalog.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/ecs_catalog.rs`
- 2-file cycle: `crates/aether-agent/src/lib.rs -> crates/aether-agent/src/net.rs -> crates/aether-agent/src/lib.rs`
- 2-file cycle: `crates/aether-agent/src/lib.rs -> crates/aether-agent/src/pack_latch.rs -> crates/aether-agent/src/lib.rs`
- 2-file cycle: `crates/aether-agent/src/lib.rs -> crates/aether-agent/src/plan.rs -> crates/aether-agent/src/lib.rs`
- 2-file cycle: `crates/aether-agent/src/lib.rs -> crates/aether-agent/src/pose_seal.rs -> crates/aether-agent/src/lib.rs`
- 2-file cycle: `crates/aether-agent/src/lib.rs -> crates/aether-agent/src/probe.rs -> crates/aether-agent/src/lib.rs`
- 2-file cycle: `crates/aether-agent/src/lib.rs -> crates/aether-agent/src/stability.rs -> crates/aether-agent/src/lib.rs`
- 2-file cycle: `crates/aether-agent/src/lib.rs -> crates/aether-agent/src/undo.rs -> crates/aether-agent/src/lib.rs`
- 2-file cycle: `crates/aether-agent/src/lib.rs -> crates/aether-agent/src/usd_connect.rs -> crates/aether-agent/src/lib.rs`
- 2-file cycle: `crates/aether-agent/src/catalog.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/catalog.rs`
- 2-file cycle: `crates/aether-agent/src/compose.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/compose.rs`
- 2-file cycle: `crates/aether-agent/src/gen_ops.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/gen_ops.rs`
- 2-file cycle: `crates/aether-agent/src/gltf_latch.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/gltf_latch.rs`
- 2-file cycle: `crates/aether-agent/src/hash.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/hash.rs`
- 2-file cycle: `crates/aether-core/src/nav/bake.rs -> crates/aether-core/src/nav/mod.rs -> crates/aether-core/src/nav/bake.rs`
- 2-file cycle: `crates/aether-render/src/density.rs -> crates/aether-render/src/lib.rs -> crates/aether-render/src/density.rs`
- 2-file cycle: `crates/aether-render/src/lib.rs -> crates/aether-render/src/quality.rs -> crates/aether-render/src/lib.rs`
- 2-file cycle: `crates/aether-render/src/lib.rs -> crates/aether-render/src/rt_engine.rs -> crates/aether-render/src/lib.rs`

## Communities (110 total, 14 thin omitted)

### Community 0 - "rt_engine.rs"
Cohesion: 0.08
Nodes (19): aligned_bytes_per_row(), build_gpu(), bytes_of(), map_rt(), rebuild_tlas(), traceseal_cpu_and_gpu_verify(), TraceSealer, TraceSealGpu (+11 more)

### Community 2 - "Input"
Cohesion: 0.09
Nodes (6): ActionMap, ActionName, DEFAULTS, CharacterController, FlyCamera, Input

### Community 3 - "scripts"
Cohesion: 0.06
Nodes (36): scripts, agent:manifest, asbuild, bench:agent, bench:agent-loop, bench:cold, bench:dcc, bench:density (+28 more)

### Community 4 - "PhysicsEngine"
Cohesion: 0.11
Nodes (6): hashCell(), MAX_BODIES, SoaStore, PhysicsBackend, PhysicsEngine, WasmExports

### Community 5 - ".frame"
Cohesion: 0.08
Nodes (7): AudioBus, BusChannel, Synth, Time, Schedule, SystemFn, loop()

### Community 6 - "bench-soa.mjs"
Cohesion: 0.12
Nodes (16): alive, baselines, cellHeads, cellNext, cellStamp, hashCell(), invMass, px (+8 more)

### Community 7 - "bench-verify.mjs"
Cohesion: 0.08
Nodes (23): a, b, baselines, chk, feedI32(), feedStr(), feedU32(), fnvByte() (+15 more)

### Community 8 - ".call"
Cohesion: 0.12
Nodes (13): AgentRuntime, fail(), finish(), AGENT_TOOLS, AgentEnvelope, AgentResult, ToolName, bootParams (+5 more)

### Community 9 - "index.ts"
Cohesion: 0.15
Nodes (11): alloc(), cellHeads, cellNext, cellStamp, data, freeEntity(), freeList, hashCell() (+3 more)

### Community 10 - "Scorecard.ts"
Cohesion: 0.20
Nodes (11): AGENT_GAME_BUILD_BASELINES, AGENT_GAME_BUILD_MEASURED, AGENT_GAME_BUILD_RUBRIC, agentScorecard(), axis(), BASELINE_SOURCE, beatsAll(), DEFAULTS (+3 more)

### Community 11 - "LaneBake.ts"
Cohesion: 0.06
Nodes (42): perpDist(), simplifyContour(), simplifySection(), FlowField, GridNav, heuristic(), NavPoint, neighbors (+34 more)

### Community 12 - "aether-core/src/lib.rs"
Cohesion: 0.05
Nodes (33): main(), maze(), alloc_and_step(), cell_index(), GRID, GRID_CELLS, GRID_ORIGIN, GRID_U (+25 more)

### Community 13 - "manifest.json"
Cohesion: 0.13
Nodes (14): capabilities, designed_for, entry, agentsMd, browser, postMessage, toolsUrl, name (+6 more)

### Community 14 - "rt.rs"
Cohesion: 0.12
Nodes (21): Camera, InstanceGpu, Light, MeshInstance, any_hit(), build_rt_uniforms(), camera_ray(), closest_hit() (+13 more)

### Community 15 - "compilerOptions"
Cohesion: 0.14
Nodes (13): compilerOptions, isolatedModules, lib, module, moduleDetection, moduleResolution, noEmit, noUncheckedIndexedAccess (+5 more)

### Community 16 - "WorldHash.ts"
Cohesion: 0.38
Nodes (10): createHashScratch(), ensureCap(), feedI32(), feedStr(), feedU32(), fnvByte(), fnvDigest(), HashScratch (+2 more)

### Community 17 - "ClipGraph"
Cohesion: 0.13
Nodes (7): ClipBlend, ClipEdge, ClipGraph, ClipNode, gateOk(), findClip(), GltfAnimator

### Community 18 - "src/pack_latch.rs"
Cohesion: 0.15
Nodes (12): ascii_fbx_sniff(), FORMATS, latch_gltf_and_bind(), LatchedAsset, LICENSE_NOTE, pack_digest_changes_on_bind(), pack_seal_index(), pack_seal_literature_baselines() (+4 more)

### Community 19 - "BehaviorForest"
Cohesion: 0.19
Nodes (5): BehaviorForest, BtNode, BtStatus, patrolTree(), Runtime

### Community 20 - "Composer.ts"
Cohesion: 0.21
Nodes (13): accentFromPrompt(), compose(), ComposeContext, ComposeResult, countFromPrompt(), detectMood(), ringPositions(), spawnKind() (+5 more)

### Community 21 - "Game.ts"
Cohesion: 0.05
Nodes (36): captureCanvas(), HOT_SCENES, Plan, planGoal(), AnimClip, AnimSample, CLIPS, listClips() (+28 more)

### Community 22 - "IntentWeaver"
Cohesion: 0.10
Nodes (17): observe_schema_json(), PROTOCOL, Baselines, main(), serde_json_like(), main(), main(), ATLAS_H (+9 more)

### Community 23 - "catalog.rs"
Cohesion: 0.15
Nodes (28): agent_ease_beats_all_append_only(), agent_scorecard(), axis(), BenchMetrics, cal_netcode_beats_all_defaults(), catalog_agent_ecs_wins(), CLIPS, dcc_author_rtt_measured_beats_all() (+20 more)

### Community 24 - ".lockstepTick"
Cohesion: 0.17
Nodes (6): CalCommand, compactFingerprint(), packCommandBatch(), wireBytes(), Lockstep, LockstepInput

### Community 25 - "bench-navmesh.mjs"
Cohesion: 0.22
Nodes (5): cellPolys, { regions, regionCount }, result, spans, walk

### Community 26 - ".loadWorld"
Cohesion: 0.07
Nodes (14): emptySnap(), UndoStack, _color, InstancedField, _m, _p, _q, _s (+6 more)

### Community 27 - "ease.rs"
Cohesion: 0.13
Nodes (30): main(), boot_playable_has_load(), boot_playable_json(), boot_playable_steps(), clarity_beats_margin(), clarity_literature(), default_schema_clarity(), ease_measure_json() (+22 more)

### Community 28 - "World.ts"
Cohesion: 0.07
Nodes (14): Entity, EntityId, _ab, _ac, _n, _vA, _vB, _vC (+6 more)

### Community 29 - "bench-agent.mjs"
Cohesion: 0.11
Nodes (19): baselines, benchSamples(), compact, deltaIdle, digest, digestRows(), entityCompact(), entityFull() (+11 more)

### Community 30 - "server.mjs"
Cohesion: 0.18
Nodes (23): bootSnippet(), FIRST_PLAYABLE_GOAL, firstPlayablePath(), bearer(), handleWebhook(), json(), MIME, PORT (+15 more)

### Community 31 - "ToolRuntime"
Cohesion: 0.12
Nodes (5): known_sound(), entity_json(), num_f32(), RebuildNavResult, ToolRuntime

### Community 32 - "ecs_catalog.rs"
Cohesion: 0.09
Nodes (37): BEVY_COMPOSE_MS, GODOT_COMPOSE_MS, main(), percentile(), UNITY_COMPOSE_MS, UNREAL_COMPOSE_MS, BEVY_COMPOSE_MS, bind_last() (+29 more)

### Community 33 - "src/game_port.rs"
Cohesion: 0.17
Nodes (24): build_port(), content_value(), detect_engine(), DRM_SUFFIXES, entity_to_spawn(), export_recipe(), game_port_one_shot_beats_rewrite_steps(), godot_and_bevy_bridges() (+16 more)

### Community 34 - "World"
Cohesion: 0.14
Nodes (4): Camera, Entity, World, WorldSnap

### Community 35 - "PackLatch"
Cohesion: 0.21
Nodes (6): detectFormat(), LatchedAsset, PACK_LATCH_FORMATS, PackFormat, PackLatch, recipeFor()

### Community 37 - "GamePort.ts"
Cohesion: 0.16
Nodes (16): bindLast(), buildPort(), demoFixture(), detectEngine(), DRM, Ent, entityStep(), exportRecipe() (+8 more)

### Community 38 - "three"
Cohesion: 0.18
Nodes (5): three, GrainShader, Renderer, createSSRPass(), SSRShader

### Community 39 - "src/gen_ops.rs"
Cohesion: 0.19
Nodes (11): author_tokens(), gen_ops_index(), GenRecord, GenStore, index_beats_spark_generators(), literature_axis_baselines(), literature_baselines(), OPS (+3 more)

### Community 40 - "json"
Cohesion: 0.18
Nodes (4): main(), percentile(), main(), percentile()

### Community 41 - "UndoStack"
Cohesion: 0.23
Nodes (3): pool_reuses_after_undo(), UndoEntry, UndoStack

### Community 42 - ".values"
Cohesion: 0.11
Nodes (11): digestRows(), entitySnapshot(), QueryArgs, queryEntities(), AnimateC, ComponentMap, ComponentName, RenderableC (+3 more)

### Community 43 - ".publishReplica"
Cohesion: 0.07
Nodes (10): DeltaCodec, DeltaSnapshot, EntityPose, filterInterest(), InterestEntity, InterpBuffer, PoseSample, PredictionClock (+2 more)

### Community 44 - "UndoStack"
Cohesion: 0.22
Nodes (9): centroid(), demo_arena_paths(), heuristic(), NavMesh, NavPoly, point_in_convex(), points_eq(), shared_edge() (+1 more)

### Community 45 - "aether-agent/src/lib.rs"
Cohesion: 0.05
Nodes (4): schemas_nonempty(), SimStepArgs, spawn_schema_json(), UndoCheckpointArgs

### Community 46 - "assembly/tsconfig.json"
Cohesion: 0.50
Nodes (3): extends, include, assemblyscript/std/assembly.json

### Community 47 - "assets.rs"
Cohesion: 0.09
Nodes (12): AnimState, AssetStore, AudioBus, ClipBlend, ClipEdge, ClipGraph, ClipNode, clips_for_url() (+4 more)

### Community 53 - "dispatch.rs"
Cohesion: 0.05
Nodes (24): FoundPath, kind_name(), mean(), parse_clip_edges(), parse_clip_nodes(), path_json(), percentile(), QUALITY_TIERS (+16 more)

### Community 54 - "net.rs"
Cohesion: 0.11
Nodes (17): command_batch_smaller_than_snapshot(), compact_fingerprint(), DeltaCodec, EntityPose, filter_interest(), InterpBuffer, Lockstep, LockstepInput (+9 more)

### Community 55 - "Renderer"
Cohesion: 0.09
Nodes (16): bytes_of(), ClearColor, .BLACK, .NEON, fill_rgba(), pack_tight_rgba(), Renderer, RenderError (+8 more)

### Community 56 - "mesh.rs"
Cohesion: 0.07
Nodes (16): EPS, ObserveDeltaTrack, pack_delta(), pack_digest(), Pose, need_leg_emits_start(), PatrolAction, StartLeg (+8 more)

### Community 57 - "paid_pack.rs"
Cohesion: 0.17
Nodes (20): clips_from_args(), collect_paths(), DRM_SUFFIXES, EXPORT_SUFFIXES, first_drm(), is_drm_path(), is_export_path(), mesh_from_args() (+12 more)

### Community 58 - "stability.rs"
Cohesion: 0.13
Nodes (15): main(), apply_op(), ci_soak(), different_seed_may_differ(), FIXED_DT, fuzz_op(), KINDS, lockstep_agree_short() (+7 more)

### Community 59 - "aether-render/src/lib.rs"
Cohesion: 0.14
Nodes (14): RenderStub, FrameUniforms, ground_plane(), INSTANCE_ATTRS, instance_layout(), MAX_INSTANCES, PBR_WGSL, unit_cube() (+6 more)

### Community 60 - ".constructor"
Cohesion: 0.06
Nodes (7): Blackboard, World, Editor, Game, collectWorldTriangles(), SceneDoc, loadSceneDoc()

### Community 61 - "eval-agent-game-build.mjs"
Cohesion: 0.09
Nodes (17): cases, defineEvalShape(), fixturesDir, loadFixture(), root, catalogSrc, enrichments, enrichRecordingPath (+9 more)

### Community 62 - "bench-nav.mjs"
Cohesion: 0.13
Nodes (18): bake(), baked, baselines, buildMs, dirtyObs, funnel(), mergeSpans(), obstacles (+10 more)

### Community 63 - "pose_seal.rs"
Cohesion: 0.15
Nodes (12): clip_amp(), HUMANOID8, index_beats_unreal_when_compact(), joint_sample(), LIT_AUTHOR_TOKENS, LIT_VERIFY_MS, literature_baselines(), pose_seal_index() (+4 more)

### Community 64 - "GridNav"
Cohesion: 0.20
Nodes (8): blocked_goal_fails(), GridNav, heuristic(), hypot(), NavPoint, NEIGHBORS, open_grid_paths(), reconstruct()

### Community 65 - "density.rs"
Cohesion: 0.08
Nodes (29): json_str(), main(), serde_like_baselines(), cross(), default_instance_count(), DEFAULT_INSTANCES, DENSITY_DECENT_MARGIN_FPS, DensityMeasure (+21 more)

### Community 66 - "bench-scorecard.mjs"
Cohesion: 0.09
Nodes (20): aether, agent, axes, baselines, cold, dcc, density, ease (+12 more)

### Community 67 - "probe.rs"
Cohesion: 0.19
Nodes (11): PlanStep, RunPlanArgs, budget_observe(), budget_observe_respects_token_cap(), digest_row(), dist2(), estimate_tokens(), estimate_tokens_scales_with_payload() (+3 more)

### Community 68 - "steps"
Cohesion: 0.10
Nodes (24): runs-on, steps, VK_ICD_FILENAMES, jobs, density-fps-lavapipe, js-benches, native-tool-runtime, runs-on (+16 more)

### Community 69 - "ref_node_fs"
Cohesion: 0.15
Nodes (7): native, root, tips, body, fn, src, tools

### Community 70 - "hash.rs"
Cohesion: 0.14
Nodes (17): GltfLatch, latch_seal(), feed_i32(), feed_str(), feed_u32(), fnv_byte(), fnv_digest(), HashScratch (+9 more)

### Community 71 - "package.json"
Cohesion: 0.17
Nodes (13): devDependencies, assemblyscript@^0.28.21, @types/three@^0.187.0, typescript@~7.0.2, vite@^8.4.0, assemblyscript, name, private (+5 more)

### Community 72 - "ref_node_url"
Cohesion: 0.08
Nodes (24): end, r, root, start, r, end, r, root (+16 more)

### Community 73 - ".applySceneDoc"
Cohesion: 0.09
Nodes (12): sampleClip(), wrap01(), cache, loader, loadGltf(), ComponentStore, applyNamedMaterial(), cache (+4 more)

### Community 74 - "quality.rs"
Cohesion: 0.19
Nodes (11): CaptureQuality, flat_clear_fails_gates(), ggx_only_scores_half(), measure_capture_quality(), photoreal_index(), PHOTOREAL_INDEX_GGX_ONLY, PHOTOREAL_INDEX_MEASURED, PhotorealFeatures (+3 more)

### Community 75 - "compose.rs"
Cohesion: 0.30
Nodes (9): accent_from_prompt(), compose(), contains_any(), count_from_prompt(), detect_mood(), pick_prefab(), Rng, twelve_monoliths() (+1 more)

### Community 76 - "PaidPack.ts"
Cohesion: 0.22
Nodes (13): clipsFrom(), collectPaths(), DRM, EXPORT, isDrmPath(), isExportPath(), meshFrom(), PaidPrefab (+5 more)

### Community 77 - ".listCatalog"
Cohesion: 0.14
Nodes (3): Job, JobQueue, PathFollower

### Community 78 - "export_scene"
Cohesion: 0.19
Nodes (11): apply_scene(), export_scene(), get_scene(), list_scene_names(), prefab_of(), round3(), SceneDoc, SceneEntityDoc (+3 more)

### Community 79 - "DensityGpu"
Cohesion: 0.18
Nodes (3): BufferInit, DensityGpu, wgpu::Device

### Community 80 - "scripts"
Cohesion: 0.18
Nodes (11): devDependencies, assemblyscript@^0.28.21, exports, assemblyscript, scripts, asbuild, asbuild:debug, asbuild:release (+3 more)

### Community 82 - "StabilitySoak.ts"
Cohesion: 0.24
Nodes (8): fuzzOp(), KINDS, MOODS, Rng, runPass(), sequentialLockstepSoak(), SoakCall, SoakReport

### Community 83 - "GpuState"
Cohesion: 0.29
Nodes (3): GpuState, PbrGpu, PostGpu

### Community 84 - "AgentRuntime.ts"
Cohesion: 0.13
Nodes (16): KINDS, bootPlayableSteps(), easeMeasure(), HEAL_FIXTURES, measureSelfHealRate(), RepairPlan, repairPlan(), schemaClarityIndex() (+8 more)

### Community 85 - "eval_game_build.rs"
Cohesion: 0.33
Nodes (6): compose_yard_playable_loop(), hash_of(), nav_physics_enrichment_loop(), neon_arena_playable_loop(), orb_rush_full_game_hard_gate(), recordings_dir()

### Community 87 - "bench-ecs-compose.mjs"
Cohesion: 0.28
Nodes (7): ecsMaturityIndex(), native, PACKS, percentile(), root, runJsFallback(), SKILLS

### Community 88 - "bench-cold.mjs"
Cohesion: 0.14
Nodes (9): baselines, require, result, tBoot, warm, buf, stride, t0 (+1 more)

### Community 89 - "bench-net.mjs"
Cohesion: 0.18
Nodes (7): baselines, beats, fnv(), jsFallback(), native, result, root

### Community 90 - "entitlements.mjs"
Cohesion: 0.32
Nodes (11): db, ensureWorkspace(), hashKey(), isEntitled(), loadEntitlements(), lookupByApiKey(), mintApiKey(), persist() (+3 more)

### Community 92 - "bench-fill.mjs"
Cohesion: 0.40
Nodes (3): baselines, result, t0

### Community 93 - "aether-host"
Cohesion: 0.67
Nodes (4): aether-agent, aether-core, aether-host, aether-render

### Community 96 - "self-check.mjs"
Cohesion: 0.18
Nodes (3): child, ROOT, STORE

### Community 97 - "neon_grid"
Cohesion: 0.33
Nodes (5): main(), bench(), main(), main(), neon_grid()

### Community 98 - "bench-density.mjs"
Cohesion: 0.29
Nodes (6): baselines, cpuProxy(), lavapipeIcd(), native, root, tryNativeGpu()

### Community 99 - "usd_connect.rs"
Cohesion: 0.22
Nodes (7): FIXTURE_GLTF_URL, index_beats_literature_margin(), MODES, OPS, SOURCES, usd_connect_index(), usd_connect_literature()

### Community 100 - "bench-raster.mjs"
Cohesion: 0.24
Nodes (10): floor, midX, pointInTri(), r, rasterize(), t0, triNormalY(), triOverlapsCell() (+2 more)

### Community 101 - "tool_dispatch.rs"
Cohesion: 0.36
Nodes (5): estimate_tokens(), main(), mean(), percentile(), sample_rtt_ms()

### Community 102 - "plan_goal"
Cohesion: 0.36
Nodes (8): count_3_to_5(), crowd_burst(), empty_goal_observes(), HOT_SCENES, neon_yard_loads_scene(), plan_goal(), regex_any(), verify_plan_uses_world_hash()

### Community 103 - "jobs.rs"
Cohesion: 0.46
Nodes (3): job_fires_after_delay(), JobQueue, ScheduledJob

### Community 104 - "dcc_author.rs"
Cohesion: 0.53
Nodes (3): main(), mean(), percentile()

### Community 106 - "benches/gltf_latch.rs"
Cohesion: 0.60
Nodes (4): main(), mean(), percentile(), round6()

### Community 107 - "net_cal.rs"
Cohesion: 0.60
Nodes (4): main(), mean(), percentile(), round4()

### Community 108 - "benches/pack_latch.rs"
Cohesion: 0.53
Nodes (3): main(), mean(), percentile()

## Knowledge Gaps
- **26 isolated node(s):** `assemblyscript/std/assembly.json`, `Monolith`, `Crystal`, `Orb`, `Tower` (+21 more)
  These have ≤1 connection - possible missing edges. (Counts symbols only; 715 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **14 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `ToolRuntime` connect `ToolRuntime` to `aether-core/src/lib.rs`, `IntentWeaver`, `catalog.rs`, `ease.rs`, `ecs_catalog.rs`, `World`, `src/gen_ops.rs`, `json`, `aether-agent/src/lib.rs`, `assets.rs`, `dispatch.rs`, `net.rs`, `mesh.rs`, `paid_pack.rs`, `stability.rs`, `hash.rs`, `eval_game_build.rs`, `tool_dispatch.rs`, `dcc_author.rs`, `benches/game_port.rs`, `benches/gltf_latch.rs`, `net_cal.rs`, `benches/pack_latch.rs`?**
  _High betweenness centrality (0.026) - this node is a cross-community bridge._
- **What connects `assemblyscript/std/assembly.json`, `Monolith`, `Crystal` to the rest of the system?**
  _26 weakly-connected nodes found - possible missing edges._
- **Should `rt_engine.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.07676767676767676 - nodes in this community are weakly interconnected._
- **Why does `three` connect `three` to `Input`, `package.json`, `.applySceneDoc`, `dependencies`, `.constructor`, `ClipGraph`, `Composer.ts`, `AgentRuntime.ts`, `Game.ts`, `.loadWorld`, `World.ts`?**
  _High betweenness centrality (0.016) - this node is a cross-community bridge._
- **Should `.dispatch` be split into smaller, more focused modules?**
  _Cohesion score 0.04787714543812105 - nodes in this community are weakly interconnected._
- **Why does `IntentWeaver` connect `IntentWeaver` to `aether-render/src/lib.rs`?**
  _High betweenness centrality (0.014) - this node is a cross-community bridge._
- **Should `Input` be split into smaller, more focused modules?**
  _Cohesion score 0.09475806451612903 - nodes in this community are weakly interconnected._