## 2026-12-01 (AE-36 stability soak)
- Tool-Loop Lockstep Soak: `stability_soak` + `cargo bench-stability`; scorecard `agent_stability_soak` beats_all vs Unreal (1.0>0.35)
- ZERO-LOSE: deterministic_sim_step also measured beats_all; CI crash-free gate

## 2026-12-01 (AE-31 agent editor zero-lose)
- editor_apply + material/hash closed-loop; in_engine_editor 0.96 beats_all (agent-native vs MCP/DCC scripts)
- Catalog: in_engine_editor + dcc_editor → wins_at (not loses_at); AE-39 may deepen evidence
- Rebased onto main@a15a459 (#21/#28/#29/…)

## 2026-12-01 (AE-26 observe digests)
- observe({digest:true}): schema-min rows + coupled world_hash `h`; delta for loops
- before/after: compact 173 tok → digest 94 tok (delta idle 15); beats_all vs Bevy 2500
- PR #21 cursor/observe-token-digests-bc31; reconciles with budget_observe/probe/seal

## 2026-12-01 (AE-25 density_fps_5k)
- wgpu DensityScene: 5k unlit instanced quads, GPU time anim, one draw @ 1280x720
- lavapipe ~206–213 FPS ≥ Unreal 120; bench:density + scorecard force_lose only if !gpu_measured
- Catalog density_fps_native → wins_at; not Lumen/Nanite

## 2026-12-01 (AE-27 instanced_fill_5k)
- InstanceSoa lean fill: native ~0.06ms/5k; JS bench:fill ~0.35ms; beats Bevy 2ms lit.
- Wired into bench:scorecard; native instance_fill + tool_dispatch burst_5k
- Unmeasured default still 8ms (lose) until benchmark runs — honest

## 2026-12-01 (AE-32 agent ECS catalog)
- Invented `ecs_catalog` + `list_catalog.ecs` (SoA schemas + skill snippets)
- shipping_not_winning: agent_ecs_catalog; ecs_ecosystem_maturity still loses (not Bevy parity)
- Skill: .agents/skills/aether-ecs; tests in ecs_catalog.rs + catalog honesty

## 2026-12-01 (AE-24 soa_step_ms)
- aether-core: direct 2D grid + counting-sort buckets + AVX2 integrate + ground sleep
- cargo bench soa_step ≈ 0.026ms/2k sustained (beats Bevy lit. 0.25); scorecard prefers native
- JS SoA still ~1ms — not the published win path

## 2026-12-01 (AE-23 agent-loop RTT benches)
- ToolRuntime p50/p99 + observe_tokens + verify_loop; `npm run bench:agent-loop` / `cargo bench-agent`; competitors literature/est

## 2026-12-01 (AE-22 PBR first pass)
- aether-render: GGX MR PBR + GPU mesh instancing (unit cube); set_instances/camera/light
- Benches: frame_smoke + pbr_instances (1/256/1k/4k); lavapipe ~6ms @4k 640×360
- Scorecard photoreal 0.50 — still loses; no IBL/SSR/Lumen/Nanite; docs/pbr.md
- Branch cursor/wgpu-pbr-instancing-5004

## 2026-12-01 (AE-17 inventions)
- Novel opcodes: budget_observe / probe / seal (not Unreal/Unity/Bevy ports)
- Bench probe_seal: budget digests ≪ full observe tokens; probe accounts rollback_us
- Docs: Project store docs/inventions.md · branch cursor/agent-probe-invention-df14 on main@d81462c

## 2026-12-01 (P2 wgpu render)
- MSRV 1.87 via rust-toolchain.toml; docs/msrv.md; pin ordered-float 5.1.0 (5.5 wants 1.90)
- aether-render: real wgpu offscreen clear+RGBA readback; Stub fallback; MIT/Apache (wgpu+bytemuck+pollster)
- Bench: cargo bench -p aether-render --bench frame_smoke (lavapipe OK with VK_ICD_FILENAMES)
- Superseded for fidelity by AE-22 PBR path (clear still used)

## 2026-12-01 (AE-15 hard done-gate)
- Invented: check_goal + character→tagged player on sim_step + command_log recording
- Hard gate: orb-rush-full-game won; recording evals/recordings/orb-rush-full-game.json
- Native: query/inspect/set_control_mode/command_log/check_goal
- Report: docs/agent-game-build-eval.md (market-takeover item 2)

## 2026-12-01 (AE-15 agent game-build eval)
- Harness: evals/ + scripts/eval-agent-game-build.mjs + Rust tests/eval_game_build.rs
- Loop proven: goal → run_plan/compose → world_hash/undo → inject/sim
- Report: Project store docs/agent-game-build-eval.md

## 2026-12-01 (AE-28 verify_loop_ms)
- Compact FNV (centi i32 LE) + SoA transform pack + checkpoint pooling in TS + Rust ToolRuntime
- Measured win vs Unity/Unreal/Bevy/Godot literature baselines (`bench:verify` + native `tool_dispatch`)

## 2026-12-01
- Free-stack research → PR `cursor/free-stack-research-b892`: glam+serde/schemars only; custom SoA; wgpu deferred (MSRV)
- Report: Project store docs/free-stack-research.md
- Closed-loop verify: undo_checkpoint/undo + world_hash (name-sorted, no clock) + inject_key/look + capture_frame
- Undo hot path: InstancedField.restoreCount — 0.5ms vs 2.8s refill; UndoStack/WorldSnap pooled
- Sell wedge: zero-install agent loop; do not claim Lumen/Nanite/full Recast
- 76 tools; benches agent/soa/verify green

## 2026-12-01 (ponytail/graphify)
- PR #1: project rules+skills; offline graphify seed; optional MCP example
- CLI: uv tool install graphifyy (env-level, not in repo)

## 2026-12-01 (agent tool parity)
- Native ToolRuntime in aether-agent: observe/spawn/set/world_hash/undo/sim/bb/run_plan(steps)
- Parity map: docs/tool-parity.md (17 done, run_plan stub, rest missing)
- Bench: cargo bench -p aether-agent --bench tool_dispatch

## 2026-12-01 (catalog/scenes/scorecard)
- Native: list_catalog, list_scenes, load_scene, scorecard, benchmark (entity-fill)
- Embedded scenes.json (5 demos + arena/vault); Scorecard.ts axes; no Lumen/Nanite

## 2026-12-01 (plan/compose/spawn AE-6)
- Native: plan, compose, burst_spawn, set_mood/set_camera/set_quality, optimize; run_plan via plan
- PR #5 cursor/rust-plan-compose-spawn-4211; cargo test --workspace green
- Remaining: nav, query, physics, save/load, playtest, assets, audio, editor, net
## 2026-11-30 AE-11
- Planner observe→compact; verify goal path
- Catalog: closed_loop_verify win; clip_graphs/editor → shipping_not_winning
- bench:agent + bench:verify green; PR #6
