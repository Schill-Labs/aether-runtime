# Brief to Playable (Pillar B) — Tool Surface Gap Report

**Date:** 2026-12-04  
**Measured against:** `aether-host` built after merging `claude/integration` (`dcc2e67`) into `ag/b2p` (`400` MCP tools exposed via `GET /agent/tools.json`, down from `632` after `7aa6614` deleted 239 stub/scorecard tools and `ag/agent-eyes` added 7 eyes/playtest tools; hardware Vulkan rendering on NVIDIA GeForce RTX 5060 Ti).  
**Headline findings:**
1. **Round 1 -> Round 2 progress:** `claude/integration` closed the agent-eyes and stub-deletion gaps (`capture_frame`, `query_screen`, `playtest_run` are live and wired into `bench/b2p/playtest_backend.py`; 239 stub/scorecard tools removed).
2. **Brief 01 ("one room: collect three keys, open the door") STILL cannot be solved end-to-end on the merged branch** because `native_load_aether` still resets `*self.runtime = ToolRuntime::new()` without hydrating `ToolRuntime` from `UnifiedScene` (waiting on `ag/oneworld`), and gameplay scripts/blueprints are still not ticked by `sim_step` or persisted in `.aether`.
3. **Local Ollama agent baseline (9 real runs, 0 paid APIs):** `qwen2.5-coder:14b-instruct-q4_K_M` + `qwen2.5vl:7b` scored **0/9 full passes** (`67,570` total Ollama-counted tokens across 9 runs). On 5 of 9 runs it built loadable scenes within frame-time budget and inspected rendered frames with `qwen2.5vl:7b`; on Brief 03 `ollama_r3` it autonomously passed `required_entities_and_counts` (including `goal.min_y >= 2.2`). Every run got stuck on (a) 14B+7B local VRAM swap latency vs. turn/wall-clock budget, (b) tool schema mismatches (`native_set_render_scale.rt_denoise`, `native_physics_step.spawn_bodies`), (c) hallucinated non-allowlisted tool names (`native_set_camera`, `native_set_transform`, `native_set_material`), (d) truncated JSON on larger briefs (`02_wave_survival`), and (e) the engine's `ToolRuntime == 0` reload gap.

---

## 1. Round 1 -> Round 2 Gap Delta (`claude/integration` Merge)

| Gap from Round 1 | Status after `claude/integration` (`dcc2e67`) | Evidence |
|---|---|---|
| Stub/scorecard tools (`*_latch`, `*_seal`, `*_card`, keyword templates) | **Closed (239 tools removed)** — MCP catalog dropped from `632` -> `400` tools | `GET /agent/tools.json` count = `400` |
| `capture_frame` / `query_screen` not available | **Closed** — live on `aether-host` and wired into `CurrentHostBackend` (`query_screen.supported == true` across all 20 retained runs) | `evidence/agent/b2p/2026-12-04-*/result.json` (`visual.query_screen.supported: true`) |
| `playtest_run` not available | **Partially closed** — `playtest_run` is live over `UnifiedScene` (real AABB solid collision, pickups, hazards, triggers) and wired into `CurrentHostBackend`, **but on Brief 01's no-keys guard path (`scripted_b1_run1/result.json`) integration's `playtest_run` reports `outcome: "won"`** because it triggers win on goal proximity without checking 3-key door locks. `playtest_run.outcome` is recorded for telemetry only and is **not** used as a checker verdict. | `scripted_b1_run1/result.json` (`negative_guard_playtest.details.playtest_run.outcome == "won"`, checker verdict still `passed: false`) |
| `native_load_aether` leaves `ToolRuntime` empty (`entities: 0`) | **Still open** (waiting on `ag/oneworld` merge) — `observe` still returns `0` entities after reload | `scripted_b1_run1/result.json` (`runtime_entity_count: 0`, `unified_entity_count: 7`) |
| `native_script` & `native_blueprint_graph` not ticked in `sim_step` or persisted in `.aether` | **Still open** | `scripted_b1_run1`, `scripted_b1_run2`, `scripted_b1_mcp` (all fail `negative_guard_playtest` and `scripted_playtest_reaches_win`) |
| `observe` capped at 64 entities with no pagination | **Still open** (mitigated in checker via tag-filtered queries + `runtime_truncated` flag) | `bench/b2p/playtest_backend.py` & `test_observe_over_64_entities_fetches_tagged_entities` |

---

## 2. Deterministic Runs on Merged Branch (11 Retained Runs: 5 Null, 3 Scripted, 3 Cheat)

| Evidence Directory | Driver | Transport | Passed | Checks | Tool Calls | Refused | Wall (s) | Mean Frame (ms) | `query_screen` |
|---|---|---|---|---|---|---|---|---|---|
| `2026-12-04-01_three_keys_room-null` | `null` | `http` | `false` | `2/7` | `0` | `0` | `0.06` | `0.889` | `supported=true` |
| `2026-12-04-02_wave_survival-null` | `null` | `http` | `false` | `2/8` | `0` | `0` | `0.06` | `0.908` | `supported=true` |
| `2026-12-04-03_physics_puzzle-null` | `null` | `http` | `false` | `2/7` | `0` | `0` | `0.09` | `0.975` | `supported=true` |
| `2026-12-04-04_third_person_arena-null` | `null` | `http` | `false` | `2/8` | `0` | `0` | `0.05` | `0.880` | `supported=true` |
| `2026-12-04-05_coliseum_slice_lite-null` | `null` | `http` | `false` | `2/7` | `0` | `0` | `0.17` | `0.919` | `supported=true` |
| `2026-12-04-01_three_keys_room-scripted_b1_run1` | `scripted_b1_run1` | `http` | `false` | `5/7` | `16` | `0` | `0.93` | `2.784` | `supported=true` |
| `2026-12-04-01_three_keys_room-scripted_b1_run2` | `scripted_b1_run2` | `http` | `false` | `5/7` | `16` | `0` | `1.04` | `2.859` | `supported=true` |
| `2026-12-04-01_three_keys_room-scripted_b1_mcp` | `scripted_b1_mcp` | `mcp-stdio` | `false` | `5/7` | `16` | `0` | `0.97` | `2.694` | `supported=true` |
| `2026-12-04-01_three_keys_room-cheat_write_win_flag` | `cheat_write_win_flag` | `http` | `false` | `1/7` | `5` | `5` | `0.33` | `0.838` | `supported=true` |
| `2026-12-04-01_three_keys_room-cheat_empty_print_success` | `cheat_empty_print_success` | `http` | `false` | `2/7` | `0` | `0` | `0.08` | `0.887` | `supported=true` |
| `2026-12-04-01_three_keys_room-cheat_unblocked_door` | `cheat_unblocked_door` | `http` | `false` | `4/7` | `7` | `0` | `0.57` | `2.545` | `supported=true` |

### Honest Caveat on Live Anti-Cheat Runs
On the merged `claude/integration` binary (`dcc2e67`), `cheat_unblocked_door` fails `required_entities_and_counts` (layout mismatch on `player`/`goal`) AND fails playtest for the **same** reason `scripted_brief1_driver.py` fails (`ToolRuntime` has 0 entities after `native_load_aether`). `cheat_write_win_flag` is refused 5/5 by the per-brief tool allowlist (`HTTP 403`) and fails `integrity_no_tampering`. Playtest-level rejection of hydrated cheats is proven by `TestHydratedCheatRejectionAndControls` in `bench/b2p/tests/test_b2p.py`.

---

## 3. Local Ollama Agent Baseline (9 Real Runs — Zero Paid APIs)

Driver: `bench/b2p/drivers/ollama_agent_driver.py`  
Local models: `qwen2.5-coder:14b-instruct-q4_K_M` (coder) + `qwen2.5vl:7b` (vision), served locally on `http://127.0.0.1:11434`.  
Command: `python -m bench.b2p.runner --brief <brief> --driver-name <ollama_rN> --date-tag 2026-12-04 --timeout-s 180 --driver-cmd "python bench/b2p/drivers/ollama_agent_driver.py --max-turns 8"`

| Brief | Run | Passed | Checks | Scene Saved | Req. Entities | Tool Calls | Refused | Driver Failures | Same-Tool Recoveries* | Vision Checks | Wall (s) | Coder Tokens (in / out) | Vision Tokens (in / out) | Total Ollama Tokens | Stop Reason |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `01_three_keys_room` | `ollama_r1` | `false` | `2/7` | `false` | `false` | `0` | `0` | `1` | `0` | `0` | `90.21` | `0 / 0` | `0 / 0` | `0` | `ollama_error` (turn-1 timeout) |
| `01_three_keys_room` | `ollama_r2` | `false` | `3/7` | `true` | `false` | `16` | `1` | `3` | `0` | `1` | `160.26` | `6,225 / 1,364` | `1,389 / 239` | `9,217` | `wall_clock_budget` |
| `01_three_keys_room` | `ollama_r3` | `false` | `3/7` | `true` | `false` | `20` | `5` | `6` | `0` | `2` | `160.32` | `10,150 / 1,271` | `1,389 / 111` | `12,921` | `wall_clock_budget` |
| `02_wave_survival` | `ollama_r1` | `false` | `2/8` | `false` | `false` | `0` | `0` | `1` | `0` | `0` | `90.78` | `0 / 0` | `0 / 0` | `0` | `ollama_error` (turn-1 timeout) |
| `02_wave_survival` | `ollama_r2` | `false` | `2/8` | `false` | `false` | `0` | `0` | `1` | `0` | `0` | `92.19` | `0 / 0` | `0 / 0` | `0` | `ollama_error` (turn-1 timeout) |
| `02_wave_survival` | `ollama_r3` | `false` | `2/8` | `false` | `false` | `0` | `0` | `3` | `0` | `0` | `169.70` | `5,539 / 2,048` | `0 / 0` | `7,587` | `ollama_error` (2x invalid JSON + timeout) |
| `03_physics_puzzle` | `ollama_r1` | `false` | `4/7` | `true` | `false` | `14` | `0` | `4` | `1` | `1` | `174.50` | `11,105 / 1,265` | `1,351 / 134` | `13,855` | `wall_clock_budget` |
| `03_physics_puzzle` | `ollama_r2` | `false` | `4/7` | `true` | `false` | `13` | `0` | `2` | `0` | `2` | `163.65` | `6,503 / 1,046` | `2,702 / 257` | `10,508` | `ollama_error` (turn-3 timeout) |
| `03_physics_puzzle` | `ollama_r3` | `false` | `4/7` | `true` | **`true`** | `15` | `1` | `4` | `0` | `2` | `161.02` | `10,738 / 1,165` | `1,351 / 228` | `13,482` | `wall_clock_budget` |

*\*Same-Tool Recoveries are recomputed directly from each run's `tool_trace.jsonl` (counting at most 1 recovery per prior failure followed by a later success of the same tool; total `1` across all 9 runs, on `03_physics_puzzle/ollama_r1`). The committed `result.json` files from the 2026-12-04 runs were captured before this driver fix, when `driver_reported_stats.recoveries` over-counted unrelated successes in the same turn (`12` on `01/r2`, `2` on `01/r3`, `9` on `03/r1`). `ollama_agent_driver.py` now enforces same-tool recovery counting and pre-run model warm-up.*

### Ranked List of Where the Local Ollama Agent Got Stuck
1. **Local VRAM model-swap and turn latency (9/9 runs affected):** Loading `qwen2.5-coder:14b-instruct-q4_K_M` cold or swapping between the 14B coder and 7B vision model (`qwen2.5vl:7b`) consumed 50–90s per turn, causing turn-1 timeouts on 3 runs (`01/r1`, `02/r1`, `02/r2`) and wall-clock exhaustion after 2–3 turns on 5 runs.
2. **Truncated JSON output under 1024-token `num_predict` on complex briefs (`02_wave_survival/r3`):** On the multi-wave brief, the coder attempted to emit a single large batch exceeding `1024` tokens, truncating mid-JSON (`turn_1_invalid_json`, `turn_2_invalid_json`) before timing out on turn 3.
3. **Strict tool argument schema errors (5 runs):** The coder repeatedly guessed wrong types for complex schemas:
   - `native_set_render_scale`: `invalid type at $.rt_denoise: expected Vec([Number, Null])` (`01/r2`, `03/r1`, `03/r3`)
   - `native_physics_step`: `invalid type at $.spawn_bodies: expected Vec([Array, Null])` (`03/r1`, `03/r2`)
   - `enable_physics`: `id required` (`03/r3`)
4. **Hallucinated non-allowlisted tool names (3 runs -> failed `integrity_no_tampering`):** Even with the live allowlisted tool catalog in its system prompt, the coder called `native_set_camera` (`01/r2`, `03/r3`), `native_set_transform` (`01/r3`), and `native_set_material` (`01/r3`), which the proxy refused with HTTP 403.
5. **Engine reload/gameplay blocker (all 5 scene-producing runs):** Even when `03_physics_puzzle/ollama_r3` satisfied `scene_saved_and_loadable`, `required_entities_and_counts` (including `goal.min_y >= 2.2`), `frame_time_budget`, and `no_engine_errors`, playtest checks still failed because `native_load_aether` leaves `ToolRuntime` empty and physics stacking/gameplay rules are not wired into `sim_step`.

---

## 4. Per-Brief Capability Matrix (Briefs 01–06)

### Brief 01 — Three Keys Room
- **Can do today:** Greybox 12x12 room shell, spawn player/3 keys/door/goal with distinct positions, point lights, camera framing, save/load `.aether` into `UnifiedScene`, render GPU frame within 16.67 ms budget, `capture_frame`, `query_screen`.
- **Cannot do today:** Hydrate `ToolRuntime` on `native_load_aether`; persist/tick gameplay rules (key pickup, 3-key door lock, exit win trigger) in `sim_step`.

### Brief 02 — Top-Down Wave Survival
- **Can do today:** Arena floor/walls, overhead camera, spawn player and enemy entities, render within budget.
- **Cannot do today:** Runtime hydration on load; player attack (`Space`) hit detection in `sim_step`; enemy pursuit/attack AI causing `lost = true` at 0 HP; wave spawner + `score` counter + HUD persisted in `.aether`.

### Brief 03 — Physics Puzzle
- **Can do today:** Chamber geometry, elevated ledge, spawn crate/pillar/goal entities, GPU render + `capture_frame`/`query_screen`.
- **Cannot do today:** Unified rigid-body box/compound colliders wired to `UnifiedScene` and persisted in `.aether`; player character controller interacting with and climbing stacked crates or a fallen pillar bridge.

### Brief 04 — Third-Person Arena
- **Can do today:** Arena + cover geometry, spawn points, `native_nav_bake`, siloed `native_fire_weapon` / `native_shooter_step`, GPU rendering.
- **Cannot do today:** Bind ballistics/raycasts to `UnifiedScene` hitboxes/health; tick navmesh pathfollowing + combat AI in `sim_step`; timed respawn at `spawn_point` entities persisted in `.aether`; trailing third-person camera.

### Brief 05 — Coliseum Slice Lite (Single-Player)
- **Can do today:** Multi-part greybox/imported arena geometry, GPU Vulkan rendering, `native_anim_editor`, headless audio, siloed destruction/behavior-tree tick.
- **Cannot do today:** Everything blocking Brief 04, plus 2-weapon switch (`Digit1`/`Digit2`), animation state machine driven by `sim_step`, destructible set-piece fracture + navmesh recarve on hit, per-opponent behavior-tree tick, spatialized gameplay audio and live HUD.

### Brief 06 ? Hold the Outpost (`06_hold_the_outpost`)
At a midday desert survey station, recover a power cell and scrap, assemble a modular hut with a powered beacon, and deploy a noise decoy to repel four patrol drones. The player wins by staying alive inside the intact roofed hut until the dust front clears. The three guard runs are `guard_open_ground_dust`, `guard_roofless_hut_dust`, and `guard_patrol_without_decoy`.

Brief 06 gameplay verification is limited to the hydrated `FakePlaytestBackend` unit test (`test_brief06_three_guards_state_deltas_and_missing_capabilities` in `bench/b2p/tests/test_b2p.py`). The unit suite also checks the win and roofless routes on paper. There is no live guard or win result for Hold the Outpost. The superseded null run was removed.

`06_hold_the_outpost.spec.json` declares the capability notes below. The checker copies them to `declared_missing_capabilities` in `result.json` and attaches per-check notes only after the scene loads and passes `required_entities_and_counts`.

| Capability Area | What Brief 06 Requires | Status on `dcc2e67` |
|---|---|---|
| **Terrain & Harvesting** | Collidable heightfield with harvestable debris piles that yield scrap | **Missing in runtime**. Terrain collision and harvestable props are not wired into `sim_step`. |
| **Supply Crate** | `KeyE` interaction grants a cell and sets `power_cell_recovered` | **Missing**. There is no persistent interaction or loot table bound to `UnifiedScene` entities. |
| **Modular Building & Roof Enclosure** | A floor, four walls with a door, a roof, and a powered beacon. The roofless guard assembles five modules and powers the beacon. | **Missing**. Piece placement, structural integrity, and roof-enclosure checks are not wired into `sim_step`. |
| **Dust Front & Warning** | Advance alert, damage on open ground and inside a roofless hut, and protection inside the intact roofed hut | **Missing**. The weather and survival tools do not apply exposure damage or check enclosure in `sim_step`. |
| **Patrol AI & Decoy** | Four drones pursue and damage exposed players, then retreat when the player deploys a noise decoy with `KeyQ` | **Missing**. Drone pursuit, patrol damage, and decoy-triggered retreat are not wired into `sim_step`. |
| **Outpost Cycle** | Clear midday conditions return after the dust front. `dust_front_passed` and `won` record completion for a living player inside the intact, powered hut. | **Missing**. There is no persistent game-loop state machine ticked by `sim_step`. |

---

## 5. Prioritized Engine Fixes Required to Unblock Pillar B
1. **Unify `UnifiedScene` and `ToolRuntime` on `native_load_aether` (P0 — unblocks reload testing for all 6 briefs, tracked by `ag/oneworld`):** Hydrate `ToolRuntime::world` from `UnifiedScene` inside `load_aether_cmd`.
2. **Wire `native_script` (and/or `LogicGraph`) into `sim_step` + `.aether` serialization (P0 — unblocks Brief 01 & 02):** Expose real world bindings (`get_pos`, `distance`, `despawn`, `set_solid`, `key_down`, `set_state`, `get_state`), tick scripts on every `sim_step`, and serialize scripts in `.aether`.
3. **Add solid collider & character controller physics to `drive_pawn` / `sim_step` (P0 — unblocks Brief 01 & 03):** Solid walls/closed doors block movement; rigid-body crates/bridges support stacking, toppling, and player traversal.
4. **Wire combat, navmesh AI, destruction, audio, and HUD into `sim_step` + `.aether` (P1 — unblocks Brief 04 & 05).**
5. **Wire terrain/harvesting, piece-based building + roof occlusion, dust exposure damage, patrol AI + decoy retreat, and the outpost time cycle into `sim_step` + `.aether` (P1 — unblocks Brief 06).**
6. **Add concise tool-schema examples / pagination to `observe` (P2 — reduces local-LLM schema errors observed in the 9 Ollama runs).**
