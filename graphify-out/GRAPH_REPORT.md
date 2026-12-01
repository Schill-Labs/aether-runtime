# Graph Report - aether-runtime  (2026-12-01)

## Corpus Check
- cluster-only mode — file stats not available

## Summary
- 797 nodes · 1553 edges · 53 communities (34 shown, 19 thin omitted)
- Extraction: 80% EXTRACTED · 20% INFERRED · 0% AMBIGUOUS · INFERRED: 309 edges (avg confidence: 0.85)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `714eb711`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- Community 0
- Community 1
- Community 2
- Community 3
- Community 4
- Community 5
- Community 6
- Community 7
- Community 8
- Community 9
- Community 10
- Community 11
- Community 12
- Community 13
- Community 14
- Community 15
- Community 16
- Community 17
- Community 18
- Community 19
- Community 20
- Community 21
- Community 22
- Community 23
- Community 24
- Community 25
- Community 26
- Community 27
- Community 28
- Community 29
- Community 30
- Community 31
- Community 32
- Community 33
- Community 34
- Community 35
- Community 36
- Community 37
- Community 38
- Community 39
- Community 40
- Community 41
- Community 42
- Community 43
- Community 44
- Community 45
- Community 46
- Community 47
- Community 48
- Community 49
- Community 51

## God Nodes (most connected - your core abstractions)
1. `AgentHost` - 69 edges
2. `Game` - 68 edges
3. `World` - 30 edges
4. `Input` - 21 edges
5. `three` - 20 edges
6. `Renderer` - 17 edges
7. `GridNav` - 15 edges
8. `scripts` - 14 edges
9. `PhysicsEngine` - 13 edges
10. `FlyCamera` - 13 edges

## Surprising Connections (you probably didn't know these)
- `assemblyscript@^0.28.21` --declares--> `assemblyscript`  [EXTRACTED]
  assembly/package.json → package.json
- `Game` --references--> `AgentRuntime`  [EXTRACTED]
  src/engine/Game.ts → src/engine/agent/AgentRuntime.ts
- `Game` --references--> `FlyCamera`  [EXTRACTED]
  src/engine/Game.ts → src/engine/core/FlyCamera.ts
- `Game` --references--> `Input`  [EXTRACTED]
  src/engine/Game.ts → src/engine/core/Input.ts
- `Game` --references--> `Mood`  [EXTRACTED]
  src/engine/Game.ts → src/engine/render/Environment.ts

## Import Cycles
- None detected.

## Communities (53 total, 19 thin omitted)

### Community 0 - "Community 0"
Cohesion: 0.05
Nodes (11): entitySnapshot(), queryEntities(), ComponentStore, Entity, World, Editor, ParticleField, Game (+3 more)

### Community 2 - "Community 2"
Cohesion: 0.06
Nodes (7): ActionMap, ActionName, DEFAULTS, CharacterController, FlyCamera, Input, Renderer

### Community 3 - "Community 3"
Cohesion: 0.05
Nodes (39): devDependencies, assemblyscript@^0.28.21, exports, scripts, asbuild, asbuild:debug, asbuild:release, start (+31 more)

### Community 4 - "Community 4"
Cohesion: 0.11
Nodes (6): hashCell(), MAX_BODIES, SoaStore, PhysicsBackend, PhysicsEngine, WasmExports

### Community 5 - "Community 5"
Cohesion: 0.08
Nodes (7): AudioBus, BusChannel, Synth, Time, Schedule, SystemFn, loop()

### Community 6 - "Community 6"
Cohesion: 0.07
Nodes (23): alive, cellHeads, cellNext, cellStamp, hashCell(), invMass, px, py (+15 more)

### Community 7 - "Community 7"
Cohesion: 0.09
Nodes (14): floor, midX, pointInTri(), r, rasterize(), t0, triNormalY(), triOverlapsCell() (+6 more)

### Community 8 - "Community 8"
Cohesion: 0.13
Nodes (12): AgentRuntime, fail(), finish(), AGENT_TOOLS, AgentEnvelope, AgentResult, ToolName, canvas (+4 more)

### Community 9 - "Community 9"
Cohesion: 0.15
Nodes (11): alloc(), cellHeads, cellNext, cellStamp, data, freeEntity(), freeList, hashCell() (+3 more)

### Community 10 - "Community 10"
Cohesion: 0.18
Nodes (11): captureCanvas(), cache, loader, loadGltf(), agentScorecard(), ScoreAxis, createEnvMap(), createGrid() (+3 more)

### Community 11 - "Community 11"
Cohesion: 0.20
Nodes (3): FlowField, GridNav, reconstruct()

### Community 12 - "Community 12"
Cohesion: 0.24
Nodes (9): bakeHeightfield(), BakeObstacle, spansShareEdge(), NavMesh, MergedSpan, mergeRegionSpans(), RegionMap, spanToVerts() (+1 more)

### Community 13 - "Community 13"
Cohesion: 0.13
Nodes (14): capabilities, designed_for, entry, agentsMd, browser, postMessage, toolsUrl, name (+6 more)

### Community 14 - "Community 14"
Cohesion: 0.20
Nodes (6): three, ClipEdge, ClipNode, GrainShader, createSSRPass(), SSRShader

### Community 15 - "Community 15"
Cohesion: 0.14
Nodes (13): compilerOptions, isolatedModules, lib, module, moduleDetection, moduleResolution, noEmit, noUncheckedIndexedAccess (+5 more)

### Community 16 - "Community 16"
Cohesion: 0.15
Nodes (6): QueryArgs, EntityId, builtins, ScriptContext, ScriptFn, hashWorld()

### Community 18 - "Community 18"
Cohesion: 0.24
Nodes (7): KINDS, LoggedCommand, createPrefab(), mat(), PrefabKind, shared, captureWorld()

### Community 19 - "Community 19"
Cohesion: 0.20
Nodes (5): BehaviorForest, BtNode, BtStatus, patrolTree(), Runtime

### Community 20 - "Community 20"
Cohesion: 0.31
Nodes (9): accentFromPrompt(), compose(), ComposeContext, ComposeResult, countFromPrompt(), detectMood(), ringPositions(), spawnKind() (+1 more)

### Community 21 - "Community 21"
Cohesion: 0.22
Nodes (8): HOT_SCENES, Plan, planGoal(), DEMO_SCENES, listScenes(), SceneEntityDoc, listSceneFiles(), loadSceneDoc()

### Community 22 - "Community 22"
Cohesion: 0.24
Nodes (5): heuristic(), NavPoint, neighbors, Follow, PathFollower

### Community 23 - "Community 23"
Cohesion: 0.29
Nodes (7): centroid(), heuristic(), NavPoly, pointInConvex(), pointsEq(), sharedEdge(), triArea()

### Community 25 - "Community 25"
Cohesion: 0.22
Nodes (5): cellPolys, { regions, regionCount }, result, spans, walk

### Community 27 - "Community 27"
Cohesion: 0.22
Nodes (8): _ab, _ac, collectWorldTriangles(), _n, _vA, _vB, _vC, TriXZ

### Community 29 - "Community 29"
Cohesion: 0.32
Nodes (6): compact, entitySnapshot(), full, observeCompact(), observeFull(), result

### Community 30 - "Community 30"
Cohesion: 0.29
Nodes (6): AnimClip, AnimSample, CLIPS, listClips(), sampleClip(), wrap01()

### Community 32 - "Community 32"
Cohesion: 0.50
Nodes (7): edgeHitsBox(), inBox(), pointInTri(), rasterizeTriangles(), sign(), triNormalY(), triOverlapsCell()

### Community 34 - "Community 34"
Cohesion: 0.25
Nodes (7): _color, _m, _obj, _p, _q, _s, _up

### Community 37 - "Community 37"
Cohesion: 0.29
Nodes (6): AnimateC, ComponentMap, ComponentName, RenderableC, RigidBodyC, TransformC

### Community 40 - "Community 40"
Cohesion: 0.33
Nodes (4): FrameBudget, QualitySettings, QualityTier, TIERS

### Community 41 - "Community 41"
Cohesion: 0.33
Nodes (6): applyNamedMaterial(), cache, getMaterial(), listMaterials(), MaterialDef, MATERIALS

### Community 44 - "Community 44"
Cohesion: 0.40
Nodes (4): DeltaSnapshot, EntityPose, filterInterest(), InterestEntity

### Community 46 - "Community 46"
Cohesion: 0.50
Nodes (3): extends, include, assemblyscript/std/assembly.json

### Community 47 - "Community 47"
Cohesion: 0.83
Nodes (3): perpDist(), simplifyContour(), simplifySection()

## Knowledge Gaps
- **2 isolated node(s):** `assemblyscript/std/assembly.json`, `memory`
  These have ≤1 connection - possible missing edges. (Counts symbols only; 261 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **19 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `three` connect `Community 14` to `Community 0`, `Community 34`, `Community 3`, `Community 41`, `Community 10`, `Community 16`, `Community 18`, `Community 20`, `Community 27`?**
  _High betweenness centrality (0.091) - this node is a cross-community bridge._
- **What connects `assemblyscript/std/assembly.json`, `memory` to the rest of the system?**
  _2 weakly-connected nodes found - possible missing edges._
- **Should `Community 0` be split into smaller, more focused modules?**
  _Cohesion score 0.05078469405748545 - nodes in this community are weakly interconnected._
- **Why does `Game` connect `Community 0` to `Community 2`, `Community 5`, `Community 38`, `Community 8`, `Community 10`, `Community 43`, `Community 24`, `Community 26`?**
  _High betweenness centrality (0.084) - this node is a cross-community bridge._
- **Should `Community 1` be split into smaller, more focused modules?**
  _Cohesion score 0.055130784708249496 - nodes in this community are weakly interconnected._
- **Why does `AgentRuntime` connect `Community 8` to `Community 0`, `Community 1`, `Community 18`, `Community 10`?**
  _High betweenness centrality (0.063) - this node is a cross-community bridge._
- **Should `Community 2` be split into smaller, more focused modules?**
  _Cohesion score 0.06201550387596899 - nodes in this community are weakly interconnected._