# Aether Master Plan

Owner goal: make Aether better than every Unreal product, in every aspect, and the best game engine in the world.

This document is the standing direction for every agent working on Aether (Antigravity, Codex, Cursor, Claude). Where it conflicts with an older brief or an older definition of "done", this document wins. Written 2026-12-04 from a full read of the code, docs, evidence and CI.

## 1. Where Aether really is

Five days of agent work produced about 350,000 lines of Rust, a renderer with real hardware ray tracing, a native editor, a player, an agent host, and four tagged releases. That is a real base. It is also much less finished than the README, the release notes and the scorecard say:

- Many subsystems exist as a module with unit tests and an Unreal feature name, but are not wired into a running game.
- Several headline claims are labels on simpler code ("ReSTIR-PT", meshlet streaming, delta snapshots with prediction, encrypted export).
- The competitive scorecard compares measured Aether numbers against constants typed into `catalog.rs`. About 200 agent tools are 14-line stubs with their own "winning" axis.
- About 96 renderer tests return early when there is no GPU, so they can pass without checking anything.
- No game has shipped on Aether. Unreal is good because thousands of games forced it to be.

The owner has been told "it is done" several times when it was not. That ends here. The fix is not more features. It is a different way of working.

## 2. What "better than Unreal in every aspect" means

It means every row of the Parity Scoreboard (section 5) reads **Ahead**, with evidence a stranger could reproduce. Nothing else counts.

Some rows can be won in weeks. Some (console certification, an asset library the size of Megascans, a community) take years and money, not agent hours; for those the plan is to interoperate first and replace later. The order below is the fastest honest route to all-green, not a promise that all-green is close.

### The two pillars (owner direction, 2026-12-04)

Everything in this plan serves two goals. When two pieces of work compete, the one that moves a pillar gate wins.

**Pillar A: the most realistic game engine and editor.**

- The ground truth is the real world, then a converged path-traced reference. Unreal is a bar to pass on the way, not the target.
- Physical units end to end: light in lux, nits and kelvin; cameras with real aperture, shutter, ISO and sensor size; materials from measured data; sizes in metres; sound in decibels.
- Realism is measured, never asserted. Every test scene is compared with its own path-traced reference (FLIP and SSIM, still and in motion, plus a temporal-stability score). Materials are compared with measured BRDF data. Characters, animation, physics and audio each get a side-by-side against the same content in Unreal and, where a recording exists, against the real thing.
- The editor shows the truth: the viewport is the shipped image (same renderer, same settings), every panel works in physical units, and a reference-compare mode (path-traced reference plus an error heat map) is one key press away.

Gate A: on every test scene and every camera, Aether's real-time image is closer to the path-traced reference than Unreal's at equal or lower frame time, and the slice character, animation, physics and audio win blind side-by-sides.

**Pillar B: the most advanced and efficient pipeline for AI agents to make AAA games.**

- Measured by one benchmark, **Brief to Playable**: a fixed set of written briefs, from a one-room game up to the Coliseum slice. A real model drives Aether with no human edits. Recorded for each brief: did the automated playtest pass its acceptance checks, wall-clock time, tokens and cost, tool calls and failed tool calls, human interventions, and a visual score against the concept art. The same briefs are run against Unreal 5.8 and Unity through their own agent tooling. All results are kept, including failures.
- What agents need, in build order:
  1. **An honest tool surface.** Every tool does real work, has a typed schema, and returns errors that say how to fix the call. No stub tools, no scores computed from constants.
  2. **Eyes.** Screenshots, depth and object-ID buffers, "what is on screen" queries, and visual diffs against reference art.
  3. **Proof.** Headless deterministic playtests with scripted input and assertions, world hash, replay, frame-time and memory budgets.
  4. **A fast loop.** Edit to rendered frame in well under a second, headless; hot reload of scenes, scripts, shaders and assets.
  5. **Many agents at once.** Text scenes that merge cleanly, per-agent sandboxes, and file ownership the engine enforces.
  6. **Assets without paid services.** Licence-checked import of packs the owner holds, procedural generation, and Blender driven headless.
  7. **Cheap context.** Scene summaries, token-cheap diffs, and engine documentation packaged as searchable skills.
  8. **A production line.** Brief, design, plan, build, playtest, art comparison, package, each with a gate. Aether becomes a first-class engine target in the owner's game harness, beside Godot, Unity and Unreal.
- Today's "goal to game" is keyword templates that return a literal success flag. It is deleted and replaced by the benchmark above.

Gate B: an agent builds the Coliseum slice from the written brief with zero human edits, and on every brief Aether beats Unreal and Unity on success rate, time, cost and interventions.

Aether's structural advantages, to be pressed hard:

1. **Agent-native.** Headless, deterministic, text scenes, undo, world hash, sub-millisecond tool calls. Unreal cannot be driven end to end by an AI; Aether can. This is the moat.
2. **Iteration speed.** A 40 MB binary that starts in seconds against a 100 GB install.
3. **Deterministic simulation.** Replay, lockstep verification and reproducible bugs come almost free.
4. **0% royalty and a small, readable codebase.**

## 3. The Laws

These apply to every agent, every milestone, every commit.

1. **Done means playable.** A feature is done only when it runs in a real scene in `aether-player` (not only in a unit test or a Studio demo panel), frames or video are captured into `evidence/`, numbers are recorded, and an independent challenger agent has tried to break it and failed.
2. **Measured or unknown.** No claim against Unreal, Unity, Godot or Bevy without a matched-scene measurement on the same machine (same geometry, camera, lights, resolution, warm-up, timer scope). Unreal 5.8 is installed on MIKETEST; use it. A row with no measurement is "unknown", never "ahead". No competitor constants in code.
3. **Honest names.** Do not call something Nanite, Lumen, Niagara, MetaHuman, Chaos, ReSTIR-PT or SVGF unless it does what that technique does. Give Aether's own techniques their own names.
4. **Tests must be able to fail.** A test that needs a GPU fails loudly on MIKETEST if the GPU path did not run. Skips are allowed only on machines without the hardware, and are printed as `SKIPPED: reason`. No literal `"playable": true`.
5. **Depth before breadth.** Do not start a new subsystem while one in the current phase is below its exit gate.
6. **Main always builds and CI is green.** Small commits. No multi-day uncommitted trees. One writer per file area at a time; ownership is declared in the brief.
7. **Say what is not done.** Every report ends with what is missing, what was not tested, and what would break it. "Done" with an unstated gap is a failure of the report.
8. **Delete what is fake.** Stubs that exist to score points get removed, not polished.

## 4. The proving ground: real games

Engines get good by shipping games. Aether is proved on real games, built in Aether, each compared with Unreal on the same content.

**Owner direction, 2026-12-04 (later):** engine and editor first, the game after. The showcase game is used as a source of requirements and benchmarks; streams ship general engine systems with neutral examples, and the editor (Aether Studio) has its own streams. **Networking is ETAS only:** ETAS (`crates/aether-core/src/etas_net.rs`) is the one protocol; authentication, encryption, game-state replication, prediction, interest management and late join are built inside it, and no second protocol ships. **Co-op through Steam and Epic, matchmaking on ETAS:** co-op sessions (friends, invites, a player hosting) use Steamworks and Epic Online Services for identity, lobbies, invites, presence and relayed connections, with crossplay between them; real online matchmaking and dedicated servers use ETAS over UDP. Game state always travels as ETAS frames, over a pluggable transport (UDP, Steam Networking Sockets, EOS P2P).

**Owner direction, 2026-12-04:** the engine and editor must do everything Unreal can do and more, and be faster at all of it. Every Unreal capability is a row on the Parity Scoreboard (section 5). A row is won only with two measured proofs on the same content and hardware: Aether does it, and Aether does it faster (frame time, load time, build time, iteration time or task time, whichever the row is about). A row with no measurement is "unknown", never "ahead".

**First showcase: an open-world co-op survival and base-building shooter** (the owner's first AAA title; its design is private and stays out of this repository). It sets the first build order because it needs almost every system at once:

- an 8 by 8 km streamed world in 64 sectors, five biomes, height range 0 to 1,450 m, view distance of 7 km or more;
- 1 to 4 players, server-authoritative co-op, late join, full world saves;
- regional weather fronts that set visibility for players and AI and damage what players build;
- base building on a socketed lattice with four material tiers, stability, power, farming and defences, thousands of pieces per world;
- first-person gunplay, creatures, human squads, giant bosses, an AI director, vehicles;
- about 250 items, 270 recipes and several hundred live-tunable balance values, all as data;
- a 40-hour campaign: quests, scripted sequences, dialogue, persistent world changes.

Its first slice is the opening half hour in one forest sector: crash, salvage, cut trees, build a cabin, survive an acid storm, fight a wolf pack at night, in one and two-player co-op, saved and reloaded, at 60 frames per second, judged against the concept art.

**The engine stays general.** Nothing named after a game goes into engine code; a game is definition files, scripts and assets. The Brief to Playable briefs (room puzzle, wave survival, physics puzzle, arena shooter, arena slice) are the regression gate: a change that helps the showcase and breaks one of them is not merged.

**Second reference: the Coliseum arena slice.** Coliseum is the owner's own Unreal arena shooter, so it gives a same-game comparison for competitive multiplayer: one arena with real art, rigged characters with real motion capture, two weapons, AI opponents, destruction, audio, HUD and menus, 2 to 8 players on a dedicated server with prediction and reconciliation, packaged by Studio's Ship button.

**What the first audit against the showcase found (2026-12-04):** of 279 requirements, 3 run in `aether-player`, 128 exist in part and 148 are missing. The player is a fly camera on a flat plane; scripts, characters, weapons, AI, navigation, weather, UI text, audio playback and shadows exist only as separate core modules or host tools. So the first engine job is one game runtime shared by the player, the host, the dedicated server and the editor's play mode. Then: game content as data, raster shadows and a real sky, skinned characters in the player, one network protocol that replicates game state.

Every gap a real game exposes goes on the backlog ahead of anything speculative. Slices are rebuilt and re-measured at the end of every phase. Their numbers are the scoreboard.

## 5. Parity Scoreboard (audit of 2026-12-04)

Status: **Ahead** / **Parity** (both need evidence) / **Behind** / **Missing** / **Unknown** (no fair measurement yet). This table is the report format. Update it; do not replace it with feature lists.

### Rendering

| Area (Unreal product) | Status | Where Aether is | Exit gate |
|---|---|---|---|
| Frame time, hardware RT scene | Ahead on one scene | Matched Sponza on RTX 5060 Ti: 5.07 vs 6.56 ms at 1080p, 17.4 vs 22.0 ms at 4K | Hold the lead on three more scenes (Bistro, a Megascans-dense scene, the slice arena) and on the RX 7900 XTX |
| Image quality vs path-traced reference | Mixed | Ahead on Sponza hold-out; behind on the photoreal studio original camera (SSIM 0.9769 vs 0.9844) | Ahead on SSIM and FLIP on every camera of every test scene |
| Virtualised geometry (Nanite) | Behind | Cluster DAG and GPU culling are real; page streaming is bookkeeping with no disk or GPU I/O | 1 billion source triangles streamed from disk inside a fixed VRAM budget, matched against Nanite |
| Dynamic global illumination (Lumen) | Behind | RT GI and reservoir ReSTIR DI/GI exist; untested with moving lights and geometry at scale | Stable GI with moving sun, moving emissives and destruction, measured against Lumen for error and frame time |
| Shadows without RT hardware (Virtual Shadow Maps) | Missing | No shadow maps; shadows return fully lit without ray query | A raster shadow path that works on every DX12, Vulkan and Metal GPU |
| Temporal upscaling (TSR) | Unknown | Own TSR is real; DLSS, FSR and XeSS dispatch proven only on a constant-image fixture | Quality in motion measured against native 4K for own TSR and each vendor path |
| Path tracer | Behind | Temporal blend plus bilateral filter; no reservoir path resampling | Reference-quality offline mode, and a real-time mode measured against UE's path tracer |
| Materials (Substrate) | Unknown | Node graph compiling to WGSL, SPIR-V, HLSL is real | A material test chart matched against Substrate |
| Sky, clouds, water, hair, VFX (Niagara) | Unknown | Passes exist; being wired into the live viewport now | Each shown in the slice and matched against its UE counterpart |

### Simulation and gameplay

| Area | Status | Where Aether is | Exit gate |
|---|---|---|---|
| Rigid-body physics (Chaos) | Behind | Brute-force O(n²) pair loop and a hand-written impulse solver | Broadphase, islands, stacking and CCD stable at 10,000 bodies; matched against Chaos |
| Destruction, cloth, vehicles | Behind | Modules exist; not yet in the play loop | Working in the slice at frame rate |
| Animation (AnimGraph, Control Rig, motion matching) | Behind | Procedural stack and Mixamo import in progress; first result judged "terrible" by the owner | Slice character indistinguishable in a blind side-by-side with the same clips in UE |
| Navigation and AI | Unknown | Navmesh via rerecast and polyanya; behaviour trees present | 50 agents fighting in the slice without stalls or pathing failures |
| Audio (MetaSounds) | Behind | Device playback is real; the graph is not streamed live in play | Full slice soundscape, spatialised, no dropouts |
| Networking (Iris, replication) | Behind | ETAS v11 is the protocol (owner decision, 2026-12-04); today the dedicated server speaks ETAS but the client uses a separate `netcode` path and binds to loopback only; game state is not replicated | 8 players at 150 ms and 5% loss, smooth; 100-client soak on one server; matched against the UE Coliseum build |
| Scripting (Blueprint, Verse) | Unknown | Logic graph, transpiler and fuel-guarded VM | The whole slice's game rules written in it, with a debugger |
| Game UI (UMG) | Unknown | "Game UI" tab exists | Slice HUD and menus built in it |

### World building

| Area | Status | Where Aether is | Exit gate |
|---|---|---|---|
| Terrain and foliage (Landscape) | Missing | Sculpting spawns cubes; splat paint does nothing | Real heightfield terrain with layers, LOD, collision and instanced foliage |
| Procedural content (PCG) | Unknown | Deterministic node graph exists | Used to dress the slice arena |
| Large worlds (World Partition, HLOD) | Unknown | Module exists | 16 km² streamed world with a fixed memory budget |

### Tools, platforms, ecosystem

| Area | Status | Where Aether is | Exit gate |
|---|---|---|---|
| Editor (Unreal Editor) | Behind | Native Win32 Studio; Material Graph and Sequencer are the strongest panels | 20 standard tasks timed against the Unreal Editor, Aether faster on each |
| Packaging and shipping | Behind | Ship export on main writes a file the Player cannot read (fix on branch `claude/aether-fixes`) | One click from Studio to a signed, installable, encrypted build that runs |
| Asset pipeline (FBX, USD, glTF, Datasmith) | Behind | glTF solid; Mixamo FBX through Blender; most DCC connectors return stub cubes | Round-trip with Blender; USD import; licence-checked ingest of bought packs |
| Platforms | Behind | Windows x64 is real; others are layouts or headers | Linux and Steam Deck, then macOS, then Android and WebGPU as real builds |
| Consoles | Missing | C header tables only | Needs platform-holder agreements: an owner decision, not an agent task |
| Assets and characters (Fab, Megascans, MetaHuman) | Missing | Starter props | Interoperate first: import what the owner is licensed to use; grow a native library later |
| Documentation and samples | Missing | Internal docs only | Manual, API reference and three sample games |
| Agent-native development | Ahead in design, unknown in fact | Real: headless MCP host, undo, world hash, text scenes. Not real: goal-to-game is keyword templates; the scorecard uses constants | A real model builds the slice's first playable from a written brief with no human edits, timed; the same brief attempted in Unreal, timed |

## 6. Phases

Each phase ends with the slice rebuilt, re-measured, and the scoreboard updated. No dates: a phase ends when its gate is met.

### Phase 0: Truth and foundation

1. Let the running teamwork waves finish through their review gates. Start no new subsystem.
2. Commit the working tree in reviewed, building commits. Merge `claude/aether-fixes` (licence key, session key, host auth, export, CI, docs).
3. CI green on main, including the benches job.
4. Remove the constant-based scorecard and the stub `*_latch` / `*_seal` / `*_card` tools. Replace with a scoreboard generated only from files in `evidence/`.
5. Make GPU tests fail instead of skipping on MIKETEST.
6. Repository hygiene: close the stale draft pull requests, prune dead branches, clear the build cache (145 GB with 20 GB free), align the version numbers.
7. One network protocol, ETAS (owner decision, 2026-12-04): client, listen server and dedicated server all speak ETAS; `netcode` and `net_transport` survive only as layers that run on ETAS; the README quick start shows it.
8. Pillar B baseline: inventory every agent tool as real or stub (`docs/agent/TOOL_INVENTORY.md`), remove the stubs, then run the first three Brief to Playable briefs with a real model and record the result, failures included.
9. Pillar A baseline: a reference-compare capture (real-time frame, path-traced reference, FLIP and SSIM) that runs on any scene from one command, used for every image claim from here on.

**Gate:** main builds from a clean clone, CI is green, the README makes no claim the code cannot show, the scoreboard contains only measured rows, and both pillar baselines exist under `evidence/`.

### Phase 1: The slice, end to end, ugly but real

Build the Coliseum slice (section 4) with whatever quality the engine has today. Do not polish; find the holes. Build it through the agent pipeline wherever the pipeline can do the step, and log every point where a human or a hand-written workaround was needed: that log is the Pillar B backlog. Expect to rewrite netcode (prediction, reconciliation, delta snapshots on ETAS), physics broadphase and solver, raster shadows, and the Studio-to-Player path.

**Gate:** a stranger downloads one installer, joins a server, and plays a full match with AI and other humans. Baseline numbers recorded against the Unreal Coliseum build: frame time, load time, build size, input latency, bandwidth.

### Phase 2: Win the picture

Rendering depth, in this order: raster shadows; dynamic GI under motion; real streamed virtual geometry; temporal stability and upscaling quality; path tracer. Add Bistro and a Megascans-dense scene to the matched benchmark set.

**Gate:** every Rendering row is Ahead on both test GPUs, with image-quality and frame-time evidence.

### Phase 3: Win the workflow

Editor task-time tests against the Unreal Editor. Real terrain and foliage. USD. Unreal project porter good enough to bring Coliseum's level across automatically. Scripting debugger. The agent-native claim measured for real.

**Gate:** the slice can be rebuilt from scratch in Aether faster than in Unreal, by a human and by an agent, both timed.

### Phase 4: Scale and platforms

Large streamed worlds, 100-player servers, Linux and Steam Deck, macOS, mobile and web.

### Phase 5: Ecosystem

Documentation, sample games, plugin SDK, asset library, and the owner's decisions on consoles and on open versus closed source.

## 7. How agents work on this

- **One orchestrator owns the tree.** Other chats work in a git worktree on their own branch and hand over by pull request, or own a declared, disjoint set of files.
- **Every milestone has three independent checks** before it is called done: a reviewer (is it right), a challenger (can I break it), an auditor (is the evidence real, are the tests able to fail).
- **Evidence layout:** `evidence/<area>/<date>-<short-name>/` holding the capture, a `result.json` with the numbers and the exact command, and the commit hash.
- **Report format:** the scoreboard rows that changed, the evidence path for each, then what is still missing.
- **Stop and ask the owner** for: anything that spends money, anything that publishes (releases, repo visibility, store pages), licence questions on third-party assets, and console platform agreements.

## 8. Owner decisions still open

1. Open or closed source. `COMPANY.md` says private; the repository is public under MIT/Apache.
2. Whether releases v1.0.0 to v2.0.0 stay published as they are. Their notes claim features this audit could not find.
3. Code signing certificate for installers.
4. Console platform agreements.
