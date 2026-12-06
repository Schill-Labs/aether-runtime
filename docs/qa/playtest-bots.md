# Automated Playtest Bots (`aether-bots`)

`crates/aether-bots` provides headless, seed-deterministic automated playtest bots that traverse game worlds, run continuous QA detectors, generate spatial coverage heatmaps, capture panics via `aether-crash`, and emit stably-ordered JSON + Markdown reports with replayable minimal repro traces and CI exit codes.

It complements Aether's existing verification stack without duplicating it:

- `crates/aether-core/src/playtest.rs` (`playtest_run` / `playtest_replay`): scripted input timelines with explicit pass/fail assertions and per-tick SHA-256 lockstep replay.
- `crates/aether-agent/src/stability.rs` (`stability_soak`): twin `ToolRuntime` opcode fuzzing for `aether.call` determinism.
- `crates/aether-agent/src/playtest_critic.rs` (`playtest_critic`): single-pass static spatial/NavMesh geometry audit.
- **`crates/aether-bots`** (this crate): autonomous multi-policy traversal bots, runtime behavioral QA detectors (stuck, oscillation, void-fall, clipping, frame spikes, panics, NaN/inf transforms, soft-locks, coverage heatmaps), delta-debugged minimal repro traces, and `AE-BOT-*` coded `aether-diag` findings.

---

## AAA Studio & Engine Practices Adopted

| Practice | Industry Precedent | How `aether-bots` Adopts It |
| --- | --- | --- |
| **Game-side displacement leash & ladder of escalation** | Unreal Engine **Gauntlet** soak tests (`AStuckDetectionComponent` + UAT orchestration) | `StuckDetector` checks sliding-window displacement & bounding span against movement intent (`AE-BOT-0101`) separately from bounded directional reversals (`AE-BOT-0102`). `StuckRecoveryMode` (`None`, `RespawnSpawn`, `RespawnLastSafe`) logs the finding first, then optionally relocates the bot so one soak pass uncovers *all* stuck spots in a level instead of stalling on the first trap. |
| **Autonomous exploration coverage over brittle scripts** | **EA SEED** (*Deep Testing*, *Curiosity-Conditioned Proximal Trajectories* on Frostbite) & Yamauchi frontier exploration | `FrontierExplorerPolicy` discovers unvisited navigable cells dynamically through `WorldQuery::neighbors` and `WorldQuery::find_path`, prioritizing nearest reachable frontiers and blacklisting dead/trapped targets rather than relying on fragile coordinate scripts. |
| **Headless deterministic client bots at scale** | **Ubisoft Reflections / Massive** (*The Division* Client Bots), **Decima** traversal validation | Zero GPU, zero audio, zero network dependencies (`aether-diag`, `aether-crash`, `serde`, `serde_json`, `sha2` only). Fixed-dt deterministic `Xoshiro256**` RNG (`BotRng`) lets CI run thousands of ticks in milliseconds. |
| **Frame-time percentiles & rolling hitch windows** | **Unreal Insights** automated perf gates, **id Tech** strict frame-time budgets, **Unity Automated QA** | Evaluates frame times (ms), never raw average FPS. Tracks exact Type-7 linear-interpolated `p50`/`p95`/`p99`/`max`, uses a rolling **median** baseline (immune to prior spikes) with a minimum delta floor (`min_spike_delta_ms`) to suppress sub-ms false positives, coalesces consecutive hitches into `SpikeWindow` incidents (`AE-BOT-0201`), and gates `p95`/`p99` CI budgets (`AE-BOT-0202`). Tests inject `SyntheticClock` for zero wall-clock flake. |
| **Biased multi-tick input fuzzing macros** | AAA game input fuzzers (action-chord & wall-grind stress harnesses) | Pure per-frame white noise vibrates in place and fails to reach deep states. `InputFuzzerPolicy` executes weighted multi-tick macros: sustained `BurstMove`, `JumpSpam`, obstacle-seeking `WallGrind`, 180-degree `DirectionSnap`, `InteractMash` with button bitmasks/custom actions, and `IdlePause`. |
| **Minimal reproducible traces (`ddmin`)** | Delta debugging (Zeller) + deterministic replay harnesses | Every run emits a canonical SHA-256-hashed, run-length-encoded `ReproTrace` (`Vec<InputSpan>`) playable via `ReplayPolicy`. `BotRunner::minimize_repro` shrinks failing traces to the shortest span subset that still triggers the target `AE-BOT-*` code. |

---

## Crate Architecture & Public API

```text
crates/aether-bots/src/
  lib.rs          BotRunner, BotRunnerConfig, StuckRecoveryMode, minimize_repro
  rng.rs          BotRng (SplitMix64 + Xoshiro256** deterministic PRNG)
  clock.rs        TickClock trait, SyntheticClock (deterministic), MonotonicClock
  world.rs        WorldQuery & BotWorld traits, BotInput, BotObservation, default_astar_path
  policy.rs       BotPolicy trait + 5 built-in drivers
  detectors.rs    Finding, StuckDetector, FrameSpikeDetector, TransformSanityDetector,
                  SoftLockDetector, CoverageTracker
  crash.rs        aether-crash integration (catch_step_panic, install_process_crash_hook)
  repro.rs        InputSpan (RLE), ReproTrace, compute_trace_sha256, minimize_spans (ddmin)
  report.rs       PlaytestBotReport (JSON + Markdown + ASCII heatmap), CiExitCode, ExitCodePolicy
  mock_world.rs   MockGridWorld ground-truth QA harness (ASCII map loader + presets)
  bin/aether-bots.rs  Headless CLI runner for CI gates
```

### 1. World Abstraction (`WorldQuery` & `BotWorld`)

Engine worlds (such as an adapter over `aether-core::sim::step_sim_duration`, `ParryPhysicsWorld`, and `NavMesh3D`, or a headless `aether-server` harness) implement two traits:

- **`WorldQuery`**:
  - `cell_size() -> f32` (plus default `world_to_cell` / `cell_to_world`)
  - `is_walkable(pos: Vec3) -> bool`
  - `raycast_blocked(from: Vec3, to: Vec3) -> bool`
  - `neighbors(pos: Vec3) -> Vec<Vec3>` (deterministic order; respects one-way doors/ledges)
  - `find_path(from: Vec3, to: Vec3) -> Option<Vec<Vec3>>` (default: deterministic bounded A* over `neighbors`)
  - `known_walkable_cell_count() -> Option<usize>` and `bounds() -> Option<(Vec3, Vec3)>`
- **`BotWorld: WorldQuery`**:
  - `scene_name() -> &str`
  - `observe() -> BotObservation`
  - `step(&mut self, input: &BotInput, dt: f32) -> BotObservation`
  - `reset(&mut self, seed: u64)`
  - `recovery_teleport(&mut self, pos: Vec3) -> bool` (optional AAA unstuck hook)

### 2. Pluggable Bot Policies (`BotPolicy`)

| Policy | Name | Behavior |
| --- | --- | --- |
| `RandomWalkPolicy` | `"random_walk"` | Holds headings for `min_hold_ticks..=max_hold_ticks`, raycasts ahead to avoid walls, and triggers configurable jump/sprint/interact probabilities. |
| `FrontierExplorerPolicy` | `"frontier_explorer"` | Sweeps optional `initial_waypoints`, then runs nearest-reachable frontier search over discovered `WorldQuery::neighbors` cells. Deprioritizes/blacklists stalled or trapped targets via `on_finding`. |
| `ObjectiveFollowerPolicy` | `"objective_follower"` | Sorts incomplete objectives deterministically by `(required desc, priority asc, distance asc, id asc)`, plans paths with `find_path`, and triggers `interact` within objective radius. |
| `InputFuzzerPolicy` | `"input_fuzzer"` | Seeded state machine generating weighted multi-tick macros (`BurstMove`, `JumpSpam`, obstacle-seeking `WallGrind`, `DirectionSnap`, `InteractMash`, `IdlePause`). |
| `ReplayPolicy` | `"replay"` | Replays a `ReproTrace`, `Vec<InputSpan>`, or `Vec<RecordedInput>` tick-for-tick; emits `AE-BOT-0002` (`info`) if tick budget outlasts the trace. |

### 3. Detectors & `AE-BOT-*` Diagnostic Codes

All findings map 1-to-1 to registered codes in `crates/aether-diag/src/codes.rs` (`BOT_CODES`) and `docs/diag/codes.json`:

| Code | Severity | FindingKind | Fix Hint | Trigger |
| --- | --- | --- | --- | --- |
| `AE-BOT-0001` | `error` | `InvalidConfig` | `fix_bot_config` | Invalid `ticks`, `dt`, spike multiplier, or coverage target |
| `AE-BOT-0002` | `info` | `ReplayExhausted` | `null` | `ReplayPolicy` reached end of recorded trace |
| `AE-BOT-0101` | `error` | `StuckNoProgress` | `inspect_nav_blocker` | Active movement intent over `no_progress_ticks` with displacement & span `< min_progress_dist` |
| `AE-BOT-0102` | `warning` | `StuckOscillation` | `inspect_nav_pocket` | Cumulative path `>= min_oscillation_path` with `>= min_oscillation_reversals` inside bounded `max_oscillation_span` |
| `AE-BOT-0103` | `error` | `FallOutOfWorld` | `seal_world_hole` | `obs.fell_out_of_world` or `position.y < fall_kill_y` |
| `AE-BOT-0104` | `error` | `Clipping` | `fix_collider_gap` | `obs.clipped_wall`, `penetration_depth > max_penetration_depth`, or inter-tick wall-tunneling raycast |
| `AE-BOT-0201` | `warning` | `FrameSpike` | `profile_frame_spike` | Tick exceeds `absolute_spike_ms`, or (post-warmup) exceeds `rolling_median * spike_multiplier` by `>= min_spike_delta_ms`; coalesced into `SpikeWindow` |
| `AE-BOT-0202` | `error` | `FrameBudgetExceeded` | `profile_frame_spike` | Run-wide `p95_ms > max_p95_ms` or `p99_ms > max_p99_ms` |
| `AE-BOT-0301` | `error` | `PanicCaptured` | `inspect_crash_report` | Unwinding panic caught during `world.step` and recorded via `aether-crash` |
| `AE-BOT-0302` | `error` | `NonFiniteTransform` | `sanitize_transform` | `NaN`, `+inf`, `-inf` (or optional coordinate overflow) in bot/entity transform or velocity |
| `AE-BOT-0401` | `error` | `SoftLock` | `fix_soft_lock` | Zero remaining required objectives are reachable for `confirm_checks` consecutive checks |
| `AE-BOT-0402` | `warning` | `LowCoverage` | `check_level_reachability` | Final `coverage_fraction < target_coverage_fraction` |
| `AE-BOT-0403` | `warning` | `UnreachableObjective` | `inspect_nav_blocker` | Individual required objective has no valid navigation path |

### 4. `aether-crash` Integration

When `CrashCaptureConfig::catch_panics` is `true` (default), `BotRunner` wraps each `world.step(...)` in `catch_step_panic`:

1. Catches the unwinding panic without crashing the CI harness.
2. Captures stack frames via `aether_crash::capture_frames()` and builds an `aether-crash` schema-v1 document with `extra` containing `{ source: "aether-bots", scene, policy, seed, tick, position, last_inputs }`.
3. When `report_dir` is set, writes `crash_<pid>_<unix_time>.json` and `.txt` via `aether_crash::write_report_in(...)`.
4. Standalone binaries can also call `install_process_crash_hook(&cfg)` (wrapping `aether_crash::install`) to capture unhandled Windows SEH exceptions and non-unwinding crashes.

### 5. Reports (`aether.bots.report.v1`) & CI Exit-Code Policy

`PlaytestBotReport` guarantees deterministic serialization:

- `findings` sorted canonically by `(tick, severity_rank, code, entity_id, position_bits, message)`.
- All maps use `BTreeMap`; heatmap `cells` sorted by `(x, z)` and `hotspots` by `(visits desc, x asc, z asc)`.
- Embeds a full `aether.diag.v1` `diagnostics` report (`aether_diag::Report`).
- Renders both pretty/compact JSON (`to_json_pretty`, `to_json_compact`) and CI-friendly Markdown (`to_markdown`) with summary tables, spike windows, findings table, ASCII coverage heatmap, repro span table, and crash summaries.

#### CI Exit-Code Policy (`CiExitCode`)

| Exit Code | Variant | Meaning |
| ---: | --- | --- |
| `0` | `CiExitCode::Pass` | Passed configured `ExitCodePolicy` gates |
| `1` | `CiExitCode::FindingsFailed` | Exceeded `max_allowed_errors` (default `0`), or breached warning/spike/coverage opt-in flags |
| `2` | `CiExitCode::Crash` | One or more `AE-BOT-0301` panics/crashes occurred (takes precedence over code `1`) |
| `3` | `CiExitCode::InvalidConfig` | Invalid runner configuration (`AE-BOT-0001`) or CLI arguments |

### 6. Ground-Truth Mock World (`MockGridWorld`)

`MockGridWorld::from_ascii(name, ascii, config)` lets QA tests validate detectors against known ground-truth coordinates:

`#` Wall · `.` Open · `S` Spawn · `O` Required Objective · `K` StuckPocket (`AE-BOT-0101`) · `~` OscillationTrap (`AE-BOT-0102`) · `H` Hole (`AE-BOT-0103`) · `C` ClippingSeam (`AE-BOT-0104`) · `> < ^ v` OneWayDoor (`AE-BOT-0401`) · `!` PanicTrigger (`AE-BOT-0301`) · `N` NanTransformTrigger (`AE-BOT-0302`).

Built-in presets: `MockGridWorld::preset_qa_gauntlet()`, `preset_open_arena()`, `preset_one_way_softlock()`.

### 7. Headless CLI Example

```bash
cargo run -p aether-bots --bin aether-bots -- \
  --preset qa_gauntlet \
  --policy frontier \
  --seed 42 \
  --ticks 1500 \
  --recovery last_safe \
  --synthetic-ms 16.0 \
  --report-json target/bot_report.json \
  --report-md target/bot_report.md
```

---

## Proposed MCP Tool Surface (For Lead Integration)

> **Note:** Per workspace boundaries, this PR does **not** edit `crates/aether-host/src/mcp_schemas.rs`, `crates/aether-host/src/app.rs`, or `docs/agent/tool_inventory.json`. The schemas below are proposed for lead wiring alongside `playtest_run` / `playtest_replay`.

All three tools follow Aether's Draft-07 strict JSON Schema convention (`additionalProperties: false`) and sandbox write paths under `evidence/agent/bots/` (mirroring `evidence/agent/eyes/`).

### 1. `bot_playtest_run`

Run an autonomous playtest bot against `"current"`, a bundled scene, or a `.aether`/`.json` scene file, returning findings (`AE-BOT-*`), `aether.diag.v1` diagnostics, coverage heatmap, frame-time percentiles, CI exit code, and a replayable `ReproTrace`.

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "title": "BotPlaytestRunArgs",
  "type": "object",
  "additionalProperties": false,
  "required": ["policy", "ticks"],
  "properties": {
    "scene": { "type": "string", "default": "current" },
    "policy": {
      "type": "string",
      "enum": ["random_walk", "frontier_explorer", "objective_follower", "input_fuzzer"]
    },
    "seed": { "type": "integer", "minimum": 0, "default": 11433188 },
    "ticks": { "type": "integer", "minimum": 1, "maximum": 500000 },
    "dt": { "type": "number", "exclusiveMinimum": 0.0, "maximum": 0.5, "default": 0.016666668 },
    "recovery_mode": {
      "type": "string",
      "enum": ["none", "respawn_spawn", "respawn_last_safe"],
      "default": "respawn_last_safe"
    },
    "target_coverage_fraction": { "type": "number", "exclusiveMinimum": 0.0, "maximum": 1.0 },
    "max_p95_ms": { "type": "number", "exclusiveMinimum": 0.0 },
    "max_p99_ms": { "type": "number", "exclusiveMinimum": 0.0 },
    "fail_on_warnings": { "type": "boolean", "default": false },
    "waypoints": {
      "type": "array",
      "items": {
        "type": "array",
        "items": { "type": "number" },
        "minItems": 3,
        "maxItems": 3
      }
    },
    "report_json_path": { "type": "string" },
    "report_md_path": { "type": "string" }
  }
}
```

### 2. `bot_playtest_replay`

Deterministically replay a `ReproTrace` (inline or from `repro_path`) using `ReplayPolicy` to confirm whether a previously filed `AE-BOT-*` bug still reproduces or has been fixed.

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "title": "BotPlaytestReplayArgs",
  "type": "object",
  "additionalProperties": false,
  "properties": {
    "repro_path": { "type": "string" },
    "repro": { "type": "object" },
    "scene_override": { "type": "string" },
    "expected_code": { "type": "string", "pattern": "^AE-BOT-[0-9]{4}$" }
  }
}
```

### 3. `bot_playtest_minimize`

Run `BotRunner::minimize_repro` (`ddmin`) against a recorded failing trace to produce the shortest input span sequence that reproduces `target_code`.

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "title": "BotPlaytestMinimizeArgs",
  "type": "object",
  "additionalProperties": false,
  "required": ["target_code"],
  "properties": {
    "repro_path": { "type": "string" },
    "repro": { "type": "object" },
    "scene_override": { "type": "string" },
    "target_code": { "type": "string", "pattern": "^AE-BOT-[0-9]{4}$" },
    "out_repro_path": { "type": "string" }
  }
}
```

### Host Wiring Summary (Follow-up for Lead)

1. Add a thin `UnifiedSceneBotWorld` adapter in `crates/aether-host/src/agent_bots.rs` implementing `aether_bots::WorldQuery` + `BotWorld` over `aether_core::sim::step_sim_duration`, `ParryPhysicsWorld`, and `NavMesh3D`.
2. Register `BotPlaytestRunArgs`, `BotPlaytestReplayArgs`, and `BotPlaytestMinimizeArgs` in `crates/aether-host/src/mcp_schemas.rs`.
3. Add 3 dispatch arms in `crates/aether-host/src/app.rs` (`call_validated` + `native_list_tools`) and update `docs/agent/tool_inventory.json`.

---

## Known Limits

- **Engine scene adapter deferred to host wiring**: `crates/aether-bots` intentionally keeps zero dependency on `aether-core` / `wgpu` / audio so builds stay tiny and headless. `WorldQuery` / `BotWorld` are ready for a thin adapter in `aether-host` or `aether-server`.
- **2.5D cell quantization for coverage & default A***: `WorldQuery::world_to_cell` quantizes `(x, z)` into 2D cells. Multi-story overlapping levels with stacked floors at identical `(x, z)` should override `find_path` with a 3D navmesh (e.g. `NavMesh3D`) and may need layered `(x, y_layer, z)` coverage keys in a future schema v2.
- **No visual/rendering bug oracle**: `aether-bots` detects simulation, physics, navigation, performance, and crash defects headlessly. Visual defects (z-fighting, missing shaders, black frames) should pair `aether-bots` traces with `aether-host`'s `capture_frame` / `compare_image` / `query_screen`.
- **Crash symbolication**: `aether-crash` captures module-relative RVAs on all platforms, but offline `.pdb` symbolication is Windows-only; on Linux/macOS symbols resolve only when debug info is embedded in the binary.
- **Panic isolation scope**: `catch_step_panic` catches Rust unwinding panics cleanly; `panic = "abort"` builds or native segfaults/access violations require calling `install_process_crash_hook` so `aether-crash` writes a dump before process termination.
