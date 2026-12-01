# Graph Report - aether-runtime  (2026-12-01)

## Corpus Check
- 169 files · ~121,148 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 7 file(s) not represented in the graph (top: (none) 3, .toml 2, .mdc 1)

## Summary
- 2013 nodes · 4014 edges · 96 communities (74 shown, 22 thin omitted)
- Extraction: 89% EXTRACTED · 11% INFERRED · 0% AMBIGUOUS · INFERRED: 433 edges (avg confidence: 0.85)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `38e293ba`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- .constructor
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
- three
- compilerOptions
- WorldHash.ts
- ClipGraph
- Snapshot.ts
- BehaviorForest
- AgentRuntime.ts
- Game.ts
- json
- catalog.rs
- .lockstepTick
- bench-navmesh.mjs
- UndoStack
- .values
- World
- bench-agent.mjs
- Clips.ts
- ToolRuntime
- ecs_catalog.rs
- InterpBuffer
- World
- Blackboard
- CommandLog
- Query.ts
- Renderer
- ReplicaBus
- FrameBudget.ts
- Materials.ts
- SpatialHash
- .listCatalog
- mesh.rs
- aether-agent/src/lib.rs
- assembly/tsconfig.json
- assets.rs
- instantiate
- physics.d.ts
- memory
- dispatch.rs
- net.rs
- Renderer
- btreemap
- paid_pack.rs
- stability.rs
- aether-render/src/lib.rs
- Game
- eval-agent-game-build.mjs
- bench-nav.mjs
- pose_seal.rs
- GridNav
- RenderBackend
- bench-scorecard.mjs
- probe.rs
- steps
- bench-density.mjs
- hash.rs
- density.rs
- ref_node_url
- .applySceneDoc
- quality.rs
- compose.rs
- PaidPack.ts
- EcsCatalog.ts
- ComponentStore
- DensityGpu
- scripts
- .try_wgpu
- StabilitySoak.ts
- GpuState
- ObserveDigest.ts
- eval_game_build.rs
- FlowField
- bench-ecs-compose.mjs
- bench-cold.mjs
- main.ts
- bench-weave.mjs
- play.rs
- bench-fill.mjs
- aether-host
- .dispatchPaidImport
- ci-eval-game-build.sh

## God Nodes (most connected - your core abstractions)
1. `AgentHost` - 82 edges
2. `Game` - 80 edges
3. `ToolRuntime` - 65 edges
4. `World` - 31 edges
5. `scripts` - 30 edges
6. `Renderer` - 29 edges
7. `Input` - 21 edges
8. `three` - 20 edges
9. `World` - 19 edges
10. `SoaStore` - 19 edges

## Surprising Connections (you probably didn't know these)
- `budget_observe()` --calls--> `world_hash()`  [INFERRED]
  crates/aether-agent/src/probe.rs → crates/aether-agent/src/hash.rs
- `lockstep_soak()` --calls--> `world_hash_layout()`  [INFERRED]
  crates/aether-agent/src/stability.rs → crates/aether-agent/src/hash.rs
- `recipe_author_tokens()` --calls--> `estimate_tokens()`  [INFERRED]
  crates/aether-agent/src/pose_seal.rs → crates/aether-agent/src/probe.rs
- `main()` --calls--> `demo_intent_grid()`  [INFERRED]
  crates/aether-host/src/main.rs → crates/aether-render/src/weave.rs
- `main()` --calls--> `neon_grid()`  [INFERRED]
  crates/aether-render/benches/frame_smoke.rs → crates/aether-render/src/pbr.rs

## Import Cycles
- 2-file cycle: `crates/aether-agent/src/dispatch.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/dispatch.rs`
- 2-file cycle: `crates/aether-agent/src/ecs_catalog.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/ecs_catalog.rs`
- 2-file cycle: `crates/aether-agent/src/lib.rs -> crates/aether-agent/src/plan.rs -> crates/aether-agent/src/lib.rs`
- 2-file cycle: `crates/aether-agent/src/lib.rs -> crates/aether-agent/src/pose_seal.rs -> crates/aether-agent/src/lib.rs`
- 2-file cycle: `crates/aether-agent/src/lib.rs -> crates/aether-agent/src/probe.rs -> crates/aether-agent/src/lib.rs`
- 2-file cycle: `crates/aether-agent/src/lib.rs -> crates/aether-agent/src/stability.rs -> crates/aether-agent/src/lib.rs`
- 2-file cycle: `crates/aether-agent/src/lib.rs -> crates/aether-agent/src/undo.rs -> crates/aether-agent/src/lib.rs`
- 2-file cycle: `crates/aether-agent/src/catalog.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/catalog.rs`
- 2-file cycle: `crates/aether-agent/src/compose.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/compose.rs`
- 2-file cycle: `crates/aether-agent/src/hash.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/hash.rs`
- 2-file cycle: `crates/aether-core/src/nav/bake.rs -> crates/aether-core/src/nav/mod.rs -> crates/aether-core/src/nav/bake.rs`
- 2-file cycle: `crates/aether-render/src/density.rs -> crates/aether-render/src/lib.rs -> crates/aether-render/src/density.rs`
- 2-file cycle: `crates/aether-render/src/lib.rs -> crates/aether-render/src/quality.rs -> crates/aether-render/src/lib.rs`
- 2-file cycle: `crates/aether-render/src/lib.rs -> crates/aether-render/src/weave.rs -> crates/aether-render/src/lib.rs`
- 3-file cycle: `crates/aether-agent/src/dispatch.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/stability.rs -> crates/aether-agent/src/dispatch.rs`
- 3-file cycle: `crates/aether-agent/src/hash.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/stability.rs -> crates/aether-agent/src/hash.rs`
- 3-file cycle: `crates/aether-agent/src/dispatch.rs -> crates/aether-agent/src/hash.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/dispatch.rs`
- 3-file cycle: `crates/aether-agent/src/hash.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/pose_seal.rs -> crates/aether-agent/src/hash.rs`
- 3-file cycle: `crates/aether-agent/src/hash.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/probe.rs -> crates/aether-agent/src/hash.rs`
- 3-file cycle: `crates/aether-agent/src/dispatch.rs -> crates/aether-agent/src/paid_pack.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/dispatch.rs`

## Communities (96 total, 22 thin omitted)

### Community 2 - "Input"
Cohesion: 0.11
Nodes (6): ActionMap, ActionName, DEFAULTS, CharacterController, FlyCamera, Input

### Community 3 - "scripts"
Cohesion: 0.05
Nodes (45): dependencies, three@^0.187.0, devDependencies, assemblyscript@^0.28.21, @types/three@^0.187.0, typescript@~7.0.2, vite@^8.4.0, assemblyscript (+37 more)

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
Cohesion: 0.05
Nodes (33): floor, midX, pointInTri(), r, rasterize(), t0, triNormalY(), triOverlapsCell() (+25 more)

### Community 8 - ".call"
Cohesion: 0.21
Nodes (6): AgentRuntime, fail(), finish(), AgentEnvelope, AgentResult, ToolName

### Community 9 - "index.ts"
Cohesion: 0.15
Nodes (11): alloc(), cellHeads, cellNext, cellStamp, data, freeEntity(), freeList, hashCell() (+3 more)

### Community 10 - "Scorecard.ts"
Cohesion: 0.20
Nodes (11): AGENT_GAME_BUILD_BASELINES, AGENT_GAME_BUILD_MEASURED, AGENT_GAME_BUILD_RUBRIC, agentScorecard(), axis(), BASELINE_SOURCE, beatsAll(), DEFAULTS (+3 more)

### Community 11 - "LaneBake.ts"
Cohesion: 0.05
Nodes (47): _ab, _ac, _n, _vA, _vB, _vC, perpDist(), simplifyContour() (+39 more)

### Community 12 - "aether-core/src/lib.rs"
Cohesion: 0.05
Nodes (33): main(), maze(), alloc_and_step(), cell_index(), GRID, GRID_CELLS, GRID_ORIGIN, GRID_U (+25 more)

### Community 13 - "manifest.json"
Cohesion: 0.13
Nodes (14): capabilities, designed_for, entry, agentsMd, browser, postMessage, toolsUrl, name (+6 more)

### Community 14 - "three"
Cohesion: 0.12
Nodes (13): three, cache, loader, loadGltf(), _color, _m, _p, _q (+5 more)

### Community 15 - "compilerOptions"
Cohesion: 0.14
Nodes (13): compilerOptions, isolatedModules, lib, module, moduleDetection, moduleResolution, noEmit, noUncheckedIndexedAccess (+5 more)

### Community 16 - "WorldHash.ts"
Cohesion: 0.38
Nodes (10): createHashScratch(), ensureCap(), feedI32(), feedStr(), feedU32(), fnvByte(), fnvDigest(), HashScratch (+2 more)

### Community 17 - "ClipGraph"
Cohesion: 0.13
Nodes (7): ClipBlend, ClipEdge, ClipGraph, ClipNode, gateOk(), findClip(), GltfAnimator

### Community 18 - "Snapshot.ts"
Cohesion: 0.53
Nodes (4): CaptureOpts, captureWorld(), captureWorldInto(), entityRows()

### Community 20 - "AgentRuntime.ts"
Cohesion: 0.20
Nodes (14): KINDS, accentFromPrompt(), compose(), ComposeContext, ComposeResult, countFromPrompt(), detectMood(), ringPositions() (+6 more)

### Community 21 - "Game.ts"
Cohesion: 0.07
Nodes (25): captureCanvas(), BtNode, BtStatus, patrolTree(), Runtime, HOT_SCENES, Plan, planGoal() (+17 more)

### Community 22 - "json"
Cohesion: 0.06
Nodes (25): main(), mean(), percentile(), job_fires_after_delay(), JobQueue, ScheduledJob, PROTOCOL, Baselines (+17 more)

### Community 23 - "catalog.rs"
Cohesion: 0.07
Nodes (46): estimate_tokens(), main(), mean(), percentile(), sample_rtt_ms(), agent_scorecard(), apply_scene(), axis() (+38 more)

### Community 25 - "bench-navmesh.mjs"
Cohesion: 0.22
Nodes (5): cellPolys, { regions, regionCount }, result, spans, walk

### Community 26 - "UndoStack"
Cohesion: 0.20
Nodes (3): emptySnap(), UndoStack, WorldSnapshot

### Community 27 - ".values"
Cohesion: 0.16
Nodes (5): digestRows(), entitySnapshot(), queryEntities(), collectWorldTriangles(), SceneDoc

### Community 28 - "World"
Cohesion: 0.09
Nodes (9): Entity, EntityId, World, Follow, Body, SimplePhysics, builtins, ScriptContext (+1 more)

### Community 29 - "bench-agent.mjs"
Cohesion: 0.11
Nodes (19): baselines, benchSamples(), compact, deltaIdle, digest, digestRows(), entityCompact(), entityFull() (+11 more)

### Community 30 - "Clips.ts"
Cohesion: 0.29
Nodes (6): AnimClip, AnimSample, CLIPS, listClips(), sampleClip(), wrap01()

### Community 31 - "ToolRuntime"
Cohesion: 0.10
Nodes (4): entity_json(), num_f32(), RebuildNavResult, ToolRuntime

### Community 32 - "ecs_catalog.rs"
Cohesion: 0.09
Nodes (37): BEVY_COMPOSE_MS, GODOT_COMPOSE_MS, main(), percentile(), UNITY_COMPOSE_MS, UNREAL_COMPOSE_MS, BEVY_COMPOSE_MS, bind_last() (+29 more)

### Community 34 - "World"
Cohesion: 0.10
Nodes (7): pool_reuses_after_undo(), UndoEntry, UndoStack, Camera, Entity, World, WorldSnap

### Community 37 - "Query.ts"
Cohesion: 0.18
Nodes (7): QueryArgs, AnimateC, ComponentMap, ComponentName, RenderableC, RigidBodyC, TransformC

### Community 40 - "FrameBudget.ts"
Cohesion: 0.33
Nodes (4): FrameBudget, QualitySettings, QualityTier, TIERS

### Community 41 - "Materials.ts"
Cohesion: 0.33
Nodes (6): applyNamedMaterial(), cache, getMaterial(), listMaterials(), MaterialDef, MATERIALS

### Community 43 - ".listCatalog"
Cohesion: 0.10
Nodes (4): JobQueue, PathFollower, DeltaCodec, PredictionClock

### Community 44 - "mesh.rs"
Cohesion: 0.09
Nodes (16): EPS, ObserveDeltaTrack, pack_delta(), pack_digest(), Pose, Follow, PathFollower, centroid() (+8 more)

### Community 45 - "aether-agent/src/lib.rs"
Cohesion: 0.05
Nodes (4): observe_schema_json(), schemas_nonempty(), spawn_schema_json(), main()

### Community 46 - "assembly/tsconfig.json"
Cohesion: 0.50
Nodes (3): extends, include, assemblyscript/std/assembly.json

### Community 47 - "assets.rs"
Cohesion: 0.08
Nodes (13): AnimState, AssetStore, AudioBus, ClipBlend, ClipEdge, ClipGraph, ClipNode, clips_for_url() (+5 more)

### Community 53 - "dispatch.rs"
Cohesion: 0.07
Nodes (26): FoundPath, kind_name(), mean(), parse_clip_edges(), parse_clip_nodes(), path_json(), percentile(), QUALITY_TIERS (+18 more)

### Community 54 - "net.rs"
Cohesion: 0.11
Nodes (12): DeltaCodec, EntityPose, filter_interest(), InterpBuffer, Lockstep, LockstepInput, NetState, pose_json() (+4 more)

### Community 55 - "Renderer"
Cohesion: 0.10
Nodes (13): ClearColor, .BLACK, .NEON, fill_rgba(), pack_tight_rgba(), Renderer, MapAsync, stub_frame_and_capture() (+5 more)

### Community 56 - "btreemap"
Cohesion: 0.10
Nodes (11): need_leg_emits_start(), PatrolAction, StartLeg, PatrolRoute, PatrolSystem, Phase, EnRoute, NeedLeg (+3 more)

### Community 57 - "paid_pack.rs"
Cohesion: 0.16
Nodes (20): clips_from_args(), collect_paths(), DRM_SUFFIXES, EXPORT_SUFFIXES, first_drm(), is_drm_path(), is_export_path(), mesh_from_args() (+12 more)

### Community 58 - "stability.rs"
Cohesion: 0.13
Nodes (15): main(), apply_op(), ci_soak(), different_seed_may_differ(), FIXED_DT, fuzz_op(), KINDS, lockstep_agree_short() (+7 more)

### Community 59 - "aether-render/src/lib.rs"
Cohesion: 0.12
Nodes (14): RenderStub, FrameUniforms, ground_plane(), INSTANCE_ATTRS, InstanceGpu, MAX_INSTANCES, MeshInstance, PBR_WGSL (+6 more)

### Community 61 - "eval-agent-game-build.mjs"
Cohesion: 0.09
Nodes (17): cases, defineEvalShape(), fixturesDir, loadFixture(), root, catalogSrc, enrichments, enrichRecordingPath (+9 more)

### Community 62 - "bench-nav.mjs"
Cohesion: 0.12
Nodes (19): bake(), baked, baselines, buildMs, dirtyObs, funnel(), mergeSpans(), navIndex (+11 more)

### Community 63 - "pose_seal.rs"
Cohesion: 0.15
Nodes (12): quant_centi(), clip_amp(), HUMANOID8, index_beats_unreal_when_compact(), joint_sample(), LIT_AUTHOR_TOKENS, LIT_VERIFY_MS, literature_baselines() (+4 more)

### Community 64 - "GridNav"
Cohesion: 0.20
Nodes (8): blocked_goal_fails(), GridNav, heuristic(), hypot(), NavPoint, NEIGHBORS, open_grid_paths(), reconstruct()

### Community 65 - "RenderBackend"
Cohesion: 0.14
Nodes (12): json_str(), main(), serde_like_baselines(), default_instance_count(), DensityMeasure, DensityScene, stub_measure_not_gpu(), wgpu_or_stub_density_smoke() (+4 more)

### Community 66 - "bench-scorecard.mjs"
Cohesion: 0.11
Nodes (17): aether, agent, axes, baselines, cold, dcc, density, ecsCompose (+9 more)

### Community 67 - "probe.rs"
Cohesion: 0.19
Nodes (11): PlanStep, RunPlanArgs, budget_observe(), budget_observe_respects_token_cap(), digest_row(), dist2(), estimate_tokens(), estimate_tokens_scales_with_payload() (+3 more)

### Community 68 - "steps"
Cohesion: 0.12
Nodes (18): jobs, js-benches, native-tool-runtime, runs-on, steps, name, runs-on, steps (+10 more)

### Community 69 - "bench-density.mjs"
Cohesion: 0.11
Nodes (12): baselines, cpuProxy(), native, root, buf, stride, t0, view (+4 more)

### Community 70 - "hash.rs"
Cohesion: 0.26
Nodes (14): feed_i32(), feed_str(), feed_u32(), fnv_byte(), fnv_digest(), HashScratch, material_changes_hash(), motion_digest_changes_hash() (+6 more)

### Community 71 - "density.rs"
Cohesion: 0.19
Nodes (16): cross(), DEFAULT_INSTANCES, DENSITY_WGSL, dot(), Instance, look_at_rh(), look_proj(), make_instances() (+8 more)

### Community 72 - "ref_node_url"
Cohesion: 0.14
Nodes (12): end, r, root, start, end, r, root, start (+4 more)

### Community 74 - "quality.rs"
Cohesion: 0.19
Nodes (11): CaptureQuality, flat_clear_fails_gates(), ggx_only_scores_half(), measure_capture_quality(), photoreal_index(), PHOTOREAL_INDEX_GGX_ONLY, PHOTOREAL_INDEX_MEASURED, PhotorealFeatures (+3 more)

### Community 75 - "compose.rs"
Cohesion: 0.30
Nodes (9): accent_from_prompt(), compose(), contains_any(), count_from_prompt(), detect_mood(), pick_prefab(), Rng, twelve_monoliths() (+1 more)

### Community 76 - "PaidPack.ts"
Cohesion: 0.22
Nodes (13): clipsFrom(), collectPaths(), DRM, EXPORT, isDrmPath(), isExportPath(), meshFrom(), PaidPrefab (+5 more)

### Community 77 - "EcsCatalog.ts"
Cohesion: 0.16
Nodes (13): BEVY_COMPOSE_MS, bindLast(), defaultEcsMaturity(), ECS_COMPONENTS, ECS_PACKS, ECS_SKILLS, ecsCatalog(), ecsCatalogSummary() (+5 more)

### Community 79 - "DensityGpu"
Cohesion: 0.18
Nodes (3): BufferInit, DensityGpu, wgpu::Device

### Community 80 - "scripts"
Cohesion: 0.18
Nodes (11): devDependencies, assemblyscript@^0.28.21, exports, assemblyscript, scripts, asbuild, asbuild:debug, asbuild:release (+3 more)

### Community 81 - ".try_wgpu"
Cohesion: 0.20
Nodes (6): bytes_of(), RenderError, NoAdapter, RequestDevice, instance_layout(), vertex_layout()

### Community 82 - "StabilitySoak.ts"
Cohesion: 0.24
Nodes (8): fuzzOp(), KINDS, MOODS, Rng, runPass(), sequentialLockstepSoak(), SoakCall, SoakReport

### Community 83 - "GpuState"
Cohesion: 0.29
Nodes (3): GpuState, PbrGpu, PostGpu

### Community 84 - "ObserveDigest.ts"
Cohesion: 0.18
Nodes (7): DigestRow, ObserveDelta, ObserveDeltaTrack, ObserveDigest, packDelta(), packDigest(), Pose

### Community 85 - "eval_game_build.rs"
Cohesion: 0.33
Nodes (6): compose_yard_playable_loop(), hash_of(), nav_physics_enrichment_loop(), neon_arena_playable_loop(), orb_rush_full_game_hard_gate(), recordings_dir()

### Community 87 - "bench-ecs-compose.mjs"
Cohesion: 0.28
Nodes (7): ecsMaturityIndex(), native, PACKS, percentile(), root, runJsFallback(), SKILLS

### Community 88 - "bench-cold.mjs"
Cohesion: 0.25
Nodes (5): baselines, require, result, tBoot, warm

### Community 89 - "main.ts"
Cohesion: 0.29
Nodes (6): AGENT_TOOLS, canvas, form, game, input, Window

### Community 90 - "bench-weave.mjs"
Cohesion: 0.29
Nodes (6): data, jsonLine, lines, r, result, root

### Community 92 - "bench-fill.mjs"
Cohesion: 0.40
Nodes (3): baselines, result, t0

### Community 93 - "aether-host"
Cohesion: 0.67
Nodes (4): aether-agent, aether-core, aether-host, aether-render

## Knowledge Gaps
- **19 isolated node(s):** `assemblyscript/std/assembly.json`, `Monolith`, `Crystal`, `Orb`, `Tower` (+14 more)
  These have ≤1 connection - possible missing edges. (Counts symbols only; 610 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **22 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `ToolRuntime` connect `ToolRuntime` to `ecs_catalog.rs`, `World`, `stability.rs`, `aether-core/src/lib.rs`, `aether-agent/src/lib.rs`, `assets.rs`, `dispatch.rs`, `json`, `catalog.rs`, `net.rs`, `paid_pack.rs`, `btreemap`, `eval_game_build.rs`?**
  _High betweenness centrality (0.038) - this node is a cross-community bridge._
- **What connects `assemblyscript/std/assembly.json`, `Monolith`, `Crystal` to the rest of the system?**
  _19 weakly-connected nodes found - possible missing edges._
- **Should `.dispatch` be split into smaller, more focused modules?**
  _Cohesion score 0.04845679012345679 - nodes in this community are weakly interconnected._
- **Why does `Game` connect `Game` to `.constructor`, `Input`, `.frame`, `Renderer`, `.call`, `.applySceneDoc`, `SpatialHash`, `.listCatalog`, `EcsCatalog.ts`, `ComponentStore`, `BehaviorForest`, `Game.ts`, `.lockstepTick`, `main.ts`, `UndoStack`, `.values`?**
  _High betweenness centrality (0.022) - this node is a cross-community bridge._
- **Should `Input` be split into smaller, more focused modules?**
  _Cohesion score 0.10591133004926108 - nodes in this community are weakly interconnected._
- **Why does `three` connect `three` to `Input`, `scripts`, `Materials.ts`, `LaneBake.ts`, `ClipGraph`, `AgentRuntime.ts`, `Game.ts`, `World`?**
  _High betweenness centrality (0.018) - this node is a cross-community bridge._
- **Should `scripts` be split into smaller, more focused modules?**
  _Cohesion score 0.04625346901017576 - nodes in this community are weakly interconnected._