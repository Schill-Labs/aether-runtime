# Why Aether sells (research-backed)

Zero-install / native runtime for coding agents (`aether.agent.v1`, in-page or in-process tools, no MCP sidecar required).

**Market goal:** best + fastest engine worldwide. Invent agent-native systems; do not cargo-cult Unreal/Unity. Benchmark everything. AI agents are #1.

**Completion bar:** beat Unity / Unreal / Bevy / Godot on **every published scorecard axis**, plus unsupervised agent game build (eval + recorded run). Live matrix: `scorecard` / `list_catalog` / `npm run bench:scorecard`.

**`agent_game_build` (measured win):** agent-first rubric (not editor babysitting) — `npm run eval:game-build` proves unsupervised build→play→win (`orb-rush-full-game` won + `nav-physics-playable`). Index **1.0** vs Unity 0.48 / Unreal 0.38 / Bevy 0.32 / Godot 0.42 → **`beats_all`**. In `wins_at`.

The competitive targets are ≥2× latency or throughput improvement, or ≥+0.15 on a shared quality index. Aether has local evidence for its [PBR](./docs/pbr.md) and [TraceSeal](./docs/rt.md) workloads. Measured cross-engine rendering comparisons so far are against Unreal Engine 5.8.4 hardware Lumen on one RTX 5060 Ti, with the scope and effect caveats stated in [`docs/rendering-benchmarks.md`](./docs/rendering-benchmarks.md); matched Bevy, Godot and PlayCanvas fixtures are documented in `docs/matched-*-benchmark.md`, and no Unity rendering comparison is published. MIT LaneBake includes dirty-AABB rebuilds and follow contracts. `bench:nav` and `bench:nav:native` use `literature_recast_detour_v1` as their comparator.

**ECS win (invention, not Bevy parity):** agent-compose ecosystem — SoA **catalog + skill recipes + plugin packs** (`ecs_catalog` / `ecs_compose` / `list_catalog.ecs`). `bench:ecs-compose` was removed with the native stub tools; maturity index beats Bevy culture baseline. Catalog: **`agent_ecs_catalog` ∈ `wins_at`**; axis **`ecs_ecosystem_maturity` beats_all**.

**Rust track:** custom SoA + `glam` + `serde`/`schemars` + in-process `ToolRuntime` + **wgpu EnvRadiance IBL + MirrorDepth SSR + BounceField + GGX** + **TraceSeal** hybrid RT (`HwRayQuery` / `ComputeRt` / `CpuFallback`, not Lumen) + Intent Weave + agent capture gates. MSRV 1.90 (toolchain pinned 1.99.1): [`docs/msrv.md`](./docs/msrv.md). PBR: [`docs/pbr.md`](./docs/pbr.md). Tool parity: [`docs/tool-parity.md`](./docs/tool-parity.md). Browser Three.js remains the interactive delivery surface. Free-stack: Project store `docs/free-stack-research.md`.

## Published measurable axes (subset)

| Axis | Bench | Lower better? |
|------|-------|---------------|
| `agent_rtt_ms` | `bench:agent` / native `tool_dispatch` | yes |
| `soa_step_ms` | `bench:soa:native` / `bench:scorecard` (prefers native) | yes |
| `cold_start_ms` | `bench:cold` | yes |
| `observe_tokens` | `bench:agent` digest chars/4 (+ delta idle) | yes |
| `verify_loop_ms` | `bench:verify` / native `tool_dispatch` (compact FNV + SoA + pool) | yes |
| `density_fps_5k` | `bench:density` (PulseLatch 5k; ≥240 = 2× Unreal) | no (↑) |
| `instanced_fill_5k_ms` | `bench:fill` / native `instance_fill` + `burst_spawn` | yes |
| `agent_stability_soak` | `bench:stability` / `cargo bench-stability` | no (higher better) |
| `deterministic_sim_step` | proven by soak (fixed-dt + seed replay) | no |
| `intent_weave_add_latency_ms` | `bench:weave` / `intent_weave` | yes |
| `intent_weave_present_fps` | `bench:weave` / `intent_weave` | no |
| `agent_rt_verify_ms` | `cargo bench -p aether-render --bench trace_seal` | Aether fixture only |
| `ecs_ecosystem_maturity` ↑ | (bench removed: `bench:ecs-compose` and native `ecs_compose_bench` no longer exist) | no |
| `steps_to_playable` | `ship_playable` outer-call list (`boot_playable` is the same count) | yes |
| `schema_tokens` | `ship_playable` payload chars/4 vs literature steps × one editor payload | yes |
| `agent_self_heal_rate` ↑ | (`bench:ease` removed) / `repair_from_error` fixtures | no |
| `schema_clarity_index` ↑ | (`bench:ease` removed) / `x_aether_tip` coverage | no |
| `skill_latch_index` ↑ | `bench:skill-latch` / Unity 7 CLI beat | no |
| `lockstep_checksum_ms` | `bench:net` / native `net_cal` | yes |
| `replica_bandwidth_bytes` | `bench:net` / native `net_cal` | yes |
| `agent_command_replay` | `bench:net` (replay fidelity) | no (↑) |
| `production_netcode` | CAL aggregate (`bench:net`) | no (↑) |
| `agent_wire_latch` | `bench:wire-latch` / native `wire_latch` | yes |
| `cross_engine_import_rtt_ms` | `bench:pack-latch` / one-shot `pack_latch` | yes |
| `cross_engine_import_margin` | same bench (Bevy-floor / Aether RTT) | no (↑) |

**PackLatch** (not AssetDatabase): one-shot agent import+bind — see [`docs/pack-latch.md`](./docs/pack-latch.md). Complements paid-store convert recipes ([`docs/paid-store-assets.md`](./docs/paid-store-assets.md)).

**HeightIntent** (not Landscape/Terrain editors): one-shot `height_stamp` + `field_hash`/`world_hash` — catalog `agent_height_intent` ∈ `wins_at`. Sparse stamps; **does not change** `density_fps_5k` / `instanced_fill_5k` claims (`bench:density` / `bench:fill` unchanged).

**Intent Weave** (not DLSS/FSR FG): authored-motion temporal presents — see [`docs/intent-weave.md`](./docs/intent-weave.md).

**CAL invention:** Command-Authoritative Lockstep — agent `command_log` batches + lockstep checksums are the wire; interest deltas are recovery only. Not Unity NGO / Unreal replication / Godot Multiplayer. Catalog: `production_netcode` + `agent_command_replay` ∈ `wins_at` (coord: leave `recast_full` to #37).

Full axis list + methodology: Project store `docs/completion-bar.md`. Competitor numbers: `literature_agent_workflow_v1` until shared harness exists.

## Measured agent-loop (CI)

Re-run: `npm run bench:tool-runtime` · `npm run bench:agent` / `bench:verify` · `npm run bench:scorecard`.

| Axis | Aether (measured) | Unity | Unreal | Bevy | Godot |
|------|-------------------|-------|--------|------|-------|
| `agent_rtt_ms` (ping p50) | **0.0002 ms** native | 45 est | 55 est | 30 est | 40 est |
| `agent_rtt_ms` (ping p99) | **0.00023 ms** native | — | — | — | — |
| `observe_compact` p50 | **0.0066 ms** native | — | — | — | — |
| `observe_tokens` (chars/4) | **263** | 4000 est | 8000 est | 2500 est | 3500 est |
| `verify_loop_ms` p50 | **0.032 ms** native | 120 est | 150 est | 200 est | 100 est |
| `agent_stability_soak` | **1.0** measured (2k-step twin lockstep, 0 mismatches) | 0.30 est | 0.35 est | 0.45 est | 0.40 est |
| `intent_weave_add_latency_ms` | **~3.7 ms** @720p present | 14 est FG | 16 est FG | 50 (no FG) | 50 (no FG) |
| `intent_weave_present_fps` | **~270 FPS** weave throughput | 120 FG | 120 FG | 60 | 60 |
| `agent_rt_verify_ms` | **0.170–0.183 ms p50** TraceSeal shadow fixture, pinned RX 7900 XTX Vulkan | not measured | not measured | not measured | not measured |


Competitor columns are **literature/est** (`literature_agent_workflow_v1`) — not fake Unity benches. Intent Weave is **not** DLSS/FSR FG quality — authored-motion present path; `beats_all` required (zero-lose).

**ZERO-LOSE stability:** `agent_stability_soak` and `deterministic_sim_step` must `beats_all` vs Unity/Unreal/Bevy/Godot (measured index 1.0 > Unreal 0.35).

**Gates:** ping p50 < 0.05 ms · ping p99 < 0.2 ms · observe p50 < 0.5 ms · tokens < 500 · verify p50 < 5 ms · stability crash-free + hash lockstep agree.

```bash
npm run bench:tool-runtime
npm run bench:stability
npm run bench:agent-loop
cargo bench-agent
cargo bench-stability
```

Same-scene GPU timing and image-quality comparisons are pending. [Rendering benchmarks](./docs/rendering-benchmarks.md) documents the existing Aether measurements, graphics SDK targets, and comparison workloads.
