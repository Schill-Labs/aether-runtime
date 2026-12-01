# Graph Report - aether-runtime  (2026-12-01)

## Corpus Check
- 173 files · ~126,185 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 7 file(s) not represented in the graph (top: (none) 3, .toml 2, .mdc 1)

## Summary
- 2068 nodes · 4112 edges · 103 communities (83 shown, 20 thin omitted)
- Extraction: 89% EXTRACTED · 11% INFERRED · 0% AMBIGUOUS · INFERRED: 437 edges (avg confidence: 0.85)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `26102920`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- Scripts.ts
- .dispatch
- Input
- scripts
- PhysicsEngine
- Synth
- bench-soa.mjs
- bench-verify.mjs
- .call
- index.ts
- Scorecard.ts
- LaneBake.ts
- aether-core/src/lib.rs
- manifest.json
- InstancedField.ts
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
- UndoStack
- .frame
- World
- bench-agent.mjs
- Clips.ts
- ToolRuntime
- ecs_catalog.rs
- InterpBuffer
- World
- PackLatch
- CommandLog
- Components.ts
- Renderer
- ReplicaBus
- FrameBudget.ts
- Materials.ts
- .values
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
- patrol.rs
- paid_pack.rs
- stability.rs
- pbr.rs
- .constructor
- eval-agent-game-build.mjs
- bench-nav.mjs
- pose_seal.rs
- GridNav
- RenderBackend
- bench-scorecard.mjs
- probe.rs
- steps
- ref_node_fs
- hash.rs
- density.rs
- ref_node_url
- .applySceneDoc
- aether-render/src/lib.rs
- json
- PaidPack.ts
- EcsCatalog.ts
- FlyCamera
- DensityGpu
- scripts
- main.rs
- StabilitySoak.ts
- GpuState
- AgentRuntime.ts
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
- observe.rs
- neon_grid
- bench-density.mjs
- DeltaSnapshot.ts
- Renderer.ts
- Gltf.ts
- ParticleField

## God Nodes (most connected - your core abstractions)
1. `AgentHost` - 82 edges
2. `Game` - 80 edges
3. `ToolRuntime` - 67 edges
4. `scripts` - 31 edges
5. `World` - 31 edges
6. `Renderer` - 29 edges
7. `Input` - 21 edges
8. `three` - 20 edges
9. `World` - 19 edges
10. `SoaStore` - 19 edges

## Surprising Connections (you probably didn't know these)
- `plan_goal()` --calls--> `list_scene_names()`  [INFERRED]
  crates/aether-agent/src/plan.rs → crates/aether-agent/src/catalog.rs
- `budget_observe()` --calls--> `world_hash()`  [INFERRED]
  crates/aether-agent/src/probe.rs → crates/aether-agent/src/hash.rs
- `lockstep_soak()` --calls--> `world_hash_layout()`  [INFERRED]
  crates/aether-agent/src/stability.rs → crates/aether-agent/src/hash.rs
- `recipe_author_tokens()` --calls--> `estimate_tokens()`  [INFERRED]
  crates/aether-agent/src/pose_seal.rs → crates/aether-agent/src/probe.rs
- `main()` --calls--> `demo_intent_grid()`  [INFERRED]
  crates/aether-host/src/main.rs → crates/aether-render/src/weave.rs

## Import Cycles
- 2-file cycle: `crates/aether-agent/src/dispatch.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/dispatch.rs`
- 2-file cycle: `crates/aether-agent/src/ecs_catalog.rs -> crates/aether-agent/src/lib.rs -> crates/aether-agent/src/ecs_catalog.rs`
- 2-file cycle: `crates/aether-agent/src/lib.rs -> crates/aether-agent/src/pack_latch.rs -> crates/aether-agent/src/lib.rs`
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

## Communities (103 total, 20 thin omitted)

### Community 0 - "Scripts.ts"
Cohesion: 0.22
Nodes (4): builtins, ScriptContext, ScriptFn, ScriptSystem

### Community 2 - "Input"
Cohesion: 0.12
Nodes (5): three, ActionMap, ActionName, DEFAULTS, Input

### Community 3 - "scripts"
Cohesion: 0.05
Nodes (46): dependencies, three@^0.187.0, devDependencies, assemblyscript@^0.28.21, @types/three@^0.187.0, typescript@~7.0.2, vite@^8.4.0, assemblyscript (+38 more)

### Community 4 - "PhysicsEngine"
Cohesion: 0.11
Nodes (6): hashCell(), MAX_BODIES, SoaStore, PhysicsBackend, PhysicsEngine, WasmExports

### Community 5 - "Synth"
Cohesion: 0.17
Nodes (3): AudioBus, BusChannel, Synth

### Community 6 - "bench-soa.mjs"
Cohesion: 0.12
Nodes (16): alive, baselines, cellHeads, cellNext, cellStamp, hashCell(), invMass, px (+8 more)

### Community 7 - "bench-verify.mjs"
Cohesion: 0.05
Nodes (33): floor, midX, pointInTri(), r, rasterize(), t0, triNormalY(), triOverlapsCell() (+25 more)

### Community 8 - ".call"
Cohesion: 0.15
Nodes (9): AgentRuntime, fail(), finish(), AgentEnvelope, AgentResult, ToolName, HOT_SCENES, Plan (+1 more)

### Community 9 - "index.ts"
Cohesion: 0.15
Nodes (11): alloc(), cellHeads, cellNext, cellStamp, data, freeEntity(), freeList, hashCell() (+3 more)

### Community 10 - "Scorecard.ts"
Cohesion: 0.20
Nodes (11): AGENT_GAME_BUILD_BASELINES, AGENT_GAME_BUILD_MEASURED, AGENT_GAME_BUILD_RUBRIC, agentScorecard(), axis(), BASELINE_SOURCE, beatsAll(), DEFAULTS (+3 more)

### Community 11 - "LaneBake.ts"
Cohesion: 0.05
Nodes (48): _ab, _ac, _n, _vA, _vB, _vC, perpDist(), simplifyContour() (+40 more)

### Community 12 - "aether-core/src/lib.rs"
Cohesion: 0.05
Nodes (33): main(), maze(), alloc_and_step(), cell_index(), GRID, GRID_CELLS, GRID_ORIGIN, GRID_U (+25 more)

### Community 13 - "manifest.json"
Cohesion: 0.13
Nodes (14): capabilities, designed_for, entry, agentsMd, browser, postMessage, toolsUrl, name (+6 more)

### Community 14 - "InstancedField.ts"
Cohesion: 0.29
Nodes (6): _color, _m, _p, _q, _s, _up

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
Cohesion: 0.18
Nodes (8): ascii_fbx_sniff(), FORMATS, latch_gltf_and_bind(), LatchedAsset, LICENSE_NOTE, PackLatch, uasset_needs_export_honesty(), unitypackage_needs_export()

### Community 20 - "Composer.ts"
Cohesion: 0.23
Nodes (13): accentFromPrompt(), compose(), ComposeContext, ComposeResult, countFromPrompt(), detectMood(), ringPositions(), spawnKind() (+5 more)

### Community 21 - "Game.ts"
Cohesion: 0.09
Nodes (18): captureCanvas(), BtNode, BtStatus, patrolTree(), Runtime, Job, LockstepInput, createEnvMap() (+10 more)

### Community 22 - "IntentWeaver"
Cohesion: 0.16
Nodes (11): main(), ATLAS_H, ATLAS_W, bench_720p_beats_unreal_fg_latency(), demo_intent_grid(), IntentSample, IntentWeaver, nearest_intent() (+3 more)

### Community 23 - "catalog.rs"
Cohesion: 0.11
Nodes (34): agent_scorecard(), apply_scene(), axis(), BenchMetrics, catalog_agent_ecs_wins(), CLIPS, dcc_author_rtt_measured_beats_all(), ecs_maturity_beats_all() (+26 more)

### Community 25 - "bench-navmesh.mjs"
Cohesion: 0.22
Nodes (5): cellPolys, { regions, regionCount }, result, spans, walk

### Community 26 - "UndoStack"
Cohesion: 0.15
Nodes (7): emptySnap(), UndoStack, CaptureOpts, captureWorld(), captureWorldInto(), entityRows(), WorldSnapshot

### Community 27 - ".frame"
Cohesion: 0.16
Nodes (4): Time, Schedule, SystemFn, loop()

### Community 28 - "World"
Cohesion: 0.10
Nodes (7): Entity, EntityId, World, Editor, Body, SimplePhysics, SceneDoc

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

### Community 35 - "PackLatch"
Cohesion: 0.21
Nodes (6): detectFormat(), LatchedAsset, PACK_LATCH_FORMATS, PackFormat, PackLatch, recipeFor()

### Community 37 - "Components.ts"
Cohesion: 0.29
Nodes (6): AnimateC, ComponentMap, ComponentName, RenderableC, RigidBodyC, TransformC

### Community 40 - "FrameBudget.ts"
Cohesion: 0.33
Nodes (4): FrameBudget, QualitySettings, QualityTier, TIERS

### Community 41 - "Materials.ts"
Cohesion: 0.33
Nodes (6): applyNamedMaterial(), cache, getMaterial(), listMaterials(), MaterialDef, MATERIALS

### Community 42 - ".values"
Cohesion: 0.13
Nodes (5): digestRows(), entitySnapshot(), queryEntities(), SpatialHash, collectWorldTriangles()

### Community 43 - ".listCatalog"
Cohesion: 0.10
Nodes (4): JobQueue, PathFollower, DeltaCodec, PredictionClock

### Community 44 - "mesh.rs"
Cohesion: 0.22
Nodes (9): centroid(), demo_arena_paths(), heuristic(), NavMesh, NavPoly, point_in_convex(), points_eq(), shared_edge() (+1 more)

### Community 45 - "aether-agent/src/lib.rs"
Cohesion: 0.05
Nodes (9): observe_schema_json(), PlanStep, RunPlanArgs, schemas_nonempty(), spawn_schema_json(), ProbeArgs, ProbeBranch, SealArgs (+1 more)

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
Cohesion: 0.08
Nodes (16): bytes_of(), ClearColor, .BLACK, .NEON, fill_rgba(), pack_tight_rgba(), Renderer, RenderError (+8 more)

### Community 56 - "patrol.rs"
Cohesion: 0.09
Nodes (11): need_leg_emits_start(), PatrolAction, StartLeg, PatrolRoute, PatrolSystem, Phase, EnRoute, NeedLeg (+3 more)

### Community 57 - "paid_pack.rs"
Cohesion: 0.10
Nodes (22): clips_from_args(), collect_paths(), DRM_SUFFIXES, EXPORT_SUFFIXES, first_drm(), is_drm_path(), is_export_path(), mesh_from_args() (+14 more)

### Community 58 - "stability.rs"
Cohesion: 0.13
Nodes (15): main(), apply_op(), ci_soak(), different_seed_may_differ(), FIXED_DT, fuzz_op(), KINDS, lockstep_agree_short() (+7 more)

### Community 59 - "pbr.rs"
Cohesion: 0.12
Nodes (14): RequestDevice, FrameUniforms, ground_plane(), INSTANCE_ATTRS, instance_layout(), InstanceGpu, MAX_INSTANCES, MeshInstance (+6 more)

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
Cohesion: 0.10
Nodes (18): aether, agent, axes, baselines, cold, dcc, density, ecsCompose (+10 more)

### Community 67 - "probe.rs"
Cohesion: 0.31
Nodes (6): budget_observe(), budget_observe_respects_token_cap(), digest_row(), dist2(), estimate_tokens(), estimate_tokens_scales_with_payload()

### Community 68 - "steps"
Cohesion: 0.10
Nodes (24): runs-on, steps, VK_ICD_FILENAMES, jobs, density-fps-lavapipe, js-benches, native-tool-runtime, runs-on (+16 more)

### Community 69 - "ref_node_fs"
Cohesion: 0.17
Nodes (8): buf, stride, t0, view, body, fn, src, tools

### Community 70 - "hash.rs"
Cohesion: 0.26
Nodes (14): feed_i32(), feed_str(), feed_u32(), fnv_byte(), fnv_digest(), HashScratch, material_changes_hash(), motion_digest_changes_hash() (+6 more)

### Community 71 - "density.rs"
Cohesion: 0.19
Nodes (16): cross(), DEFAULT_INSTANCES, DENSITY_WGSL, dot(), Instance, look_at_rh(), look_proj(), make_instances() (+8 more)

### Community 72 - "ref_node_url"
Cohesion: 0.11
Nodes (16): end, r, root, start, end, r, root, start (+8 more)

### Community 74 - "aether-render/src/lib.rs"
Cohesion: 0.13
Nodes (14): RenderStub, POST_WGSL_V2, PostUniformsV2, CaptureQuality, flat_clear_fails_gates(), ggx_only_scores_half(), measure_capture_quality(), photoreal_index() (+6 more)

### Community 75 - "json"
Cohesion: 0.06
Nodes (31): main(), mean(), percentile(), main(), mean(), percentile(), estimate_tokens(), main() (+23 more)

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

### Community 81 - "main.rs"
Cohesion: 0.31
Nodes (4): PROTOCOL, Baselines, main(), serde_json_like()

### Community 82 - "StabilitySoak.ts"
Cohesion: 0.24
Nodes (8): fuzzOp(), KINDS, MOODS, Rng, runPass(), sequentialLockstepSoak(), SoakCall, SoakReport

### Community 83 - "GpuState"
Cohesion: 0.29
Nodes (3): GpuState, PbrGpu, PostGpu

### Community 84 - "AgentRuntime.ts"
Cohesion: 0.11
Nodes (10): KINDS, Blackboard, DigestRow, ObserveDelta, ObserveDeltaTrack, ObserveDigest, packDelta(), packDigest() (+2 more)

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
Cohesion: 0.25
Nodes (7): data, end, env, r, result, root, start

### Community 92 - "bench-fill.mjs"
Cohesion: 0.40
Nodes (3): baselines, result, t0

### Community 93 - "aether-host"
Cohesion: 0.67
Nodes (4): aether-agent, aether-core, aether-host, aether-render

### Community 96 - "observe.rs"
Cohesion: 0.31
Nodes (5): EPS, ObserveDeltaTrack, pack_delta(), pack_digest(), Pose

### Community 97 - "neon_grid"
Cohesion: 0.43
Nodes (4): main(), bench(), main(), neon_grid()

### Community 98 - "bench-density.mjs"
Cohesion: 0.29
Nodes (6): baselines, cpuProxy(), lavapipeIcd(), native, root, tryNativeGpu()

### Community 99 - "DeltaSnapshot.ts"
Cohesion: 0.40
Nodes (4): DeltaSnapshot, EntityPose, filterInterest(), InterestEntity

### Community 100 - "Renderer.ts"
Cohesion: 0.40
Nodes (3): GrainShader, createSSRPass(), SSRShader

### Community 101 - "Gltf.ts"
Cohesion: 0.40
Nodes (3): cache, loader, loadGltf()

## Knowledge Gaps
- **19 isolated node(s):** `assemblyscript/std/assembly.json`, `Monolith`, `Crystal`, `Orb`, `Tower` (+14 more)
  These have ≤1 connection - possible missing edges. (Counts symbols only; 629 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **20 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `ToolRuntime` connect `ToolRuntime` to `ecs_catalog.rs`, `World`, `json`, `aether-core/src/lib.rs`, `aether-agent/src/lib.rs`, `assets.rs`, `main.rs`, `dispatch.rs`, `net.rs`, `catalog.rs`, `patrol.rs`, `paid_pack.rs`, `stability.rs`, `eval_game_build.rs`?**
  _High betweenness centrality (0.028) - this node is a cross-community bridge._
- **What connects `assemblyscript/std/assembly.json`, `Monolith`, `Crystal` to the rest of the system?**
  _19 weakly-connected nodes found - possible missing edges._
- **Should `.dispatch` be split into smaller, more focused modules?**
  _Cohesion score 0.04845679012345679 - nodes in this community are weakly interconnected._
- **Why does `three` connect `Input` to `scripts`, `Renderer.ts`, `Gltf.ts`, `ParticleField`, `Materials.ts`, `LaneBake.ts`, `InstancedField.ts`, `ClipGraph`, `AgentRuntime.ts`, `Composer.ts`, `Game.ts`, `World`?**
  _High betweenness centrality (0.023) - this node is a cross-community bridge._
- **Should `Input` be split into smaller, more focused modules?**
  _Cohesion score 0.11688311688311688 - nodes in this community are weakly interconnected._
- **Should `scripts` be split into smaller, more focused modules?**
  _Cohesion score 0.04521276595744681 - nodes in this community are weakly interconnected._
- **Should `PhysicsEngine` be split into smaller, more focused modules?**
  _Cohesion score 0.10588235294117647 - nodes in this community are weakly interconnected._