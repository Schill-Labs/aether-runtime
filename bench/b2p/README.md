# Aether Brief-to-Playable Benchmark (`bench/b2p`)

Measures whether an AI agent can turn a designer-written game brief into a playable Aether game with zero human edits, verified by an independent headless checker.

## Layout
- `bench/b2p/briefs/`: Five written briefs (`01_three_keys_room` through `05_coliseum_slice_lite`) and their machine-checkable `.spec.json` acceptance files (each stating the `8.0 m/s` grounded pawn speed, layout tolerances, per-brief `allowed_tools` allowlist, and paper-verified scripted paths).
- `bench/b2p/runner.py`: Starts `aether-host` headless behind `RecordingHttpProxy`, hands any pluggable CLI driver the brief and allowlisted tool catalog over HTTP or MCP stdio, hashes the host binary + harness + specs before and after the run, snapshots the authoritative live scene, and runs the independent checker.
- `bench/b2p/proxy.py` & `bench/b2p/mcp_proxy.py`: Allowlist-enforcing recording HTTP proxy (`time.perf_counter()` timings, request/response byte counts, GET + POST + refused calls with unique monotonic sequence numbers) and MCP JSON-RPC 2.0 stdio bridge.
- `bench/b2p/playtest_backend.py`: Small `PlaytestBackend` interface isolating checker logic from engine tool changes (ready to swap in `playtest_run`, `capture_frame`, and `query_screen`).
- `bench/b2p/checker.py`: Independent evaluator that reloads `scene.aether` in a brand-new `aether-host` process, audits `tool_trace.jsonl` against the brief allowlist, verifies entity counts and layout positions within tolerance, checks before/after gameplay state deltas (never inferring win from distance), measures real frame times, and writes `evidence/agent/b2p/<date>-<brief>-<driver>/result.json`.
- `bench/b2p/drivers/`: Proof drivers (`null_driver.py`, `scripted_brief1_driver.py`) and anti-cheat challenger drivers (`cheat_*.py`).
- `bench/b2p/tests/test_b2p.py`: Automated `unittest` suite (Python 3.12 stdlib only), including a paper kinematics simulator for all 5 specs and hydrated `FakePlaytestBackend` anti-cheat tests.

## Confinement & Honest Limitations
- **Drivers are NOT OS-sandboxed.** A driver runs as a normal child process with the current user's filesystem and network permissions. Confinement relies on (1) per-brief tool allowlisting in `RecordingHttpProxy` (non-allowlisted calls are refused with HTTP 403 and never forwarded), (2) keeping `AETHER_B2P_SPEC_PATH`, `AETHER_B2P_EVIDENCE_DIR`, and the upstream `aether-host` port out of the driver's environment and off disk until after exit, and (3) pre/post SHA-256 hashing of the `aether-host` binary, all `bench/b2p/*.py` harness files, and all `.spec.json` files.
- **Live cheat-driver caveat on today's unpatched `aether-host`:** On today's engine, `cheat_unblocked_door` fails the live run for the **same** reason the honest `scripted_brief1_driver.py` fails (`ToolRuntime` has 0 entities after `native_load_aether`), and `cheat_write_win_flag` also hits `ToolRuntime == 0` on playtest (in addition to being refused and caught by the allowlist proxy). Live runs on today's engine therefore do NOT by themselves prove playtest rejection on a hydrated engine; that proof currently comes from the hydrated `FakePlaytestBackend` tests in `bench/b2p/tests/test_b2p.py` (`TestHydratedCheatRejectionAndControls`).

## Running
```bash
# Build aether-host first (from worktree root):
# CARGO_TARGET_DIR=./target CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo build -p aether-host --bin aether-host -j 4

# Null driver (must fail every brief):
python -m bench.b2p.runner --brief 01_three_keys_room --driver-name null --driver-cmd "python bench/b2p/drivers/null_driver.py"

# Scripted Brief 1 driver (HTTP or MCP stdio):
python -m bench.b2p.runner --brief 01_three_keys_room --driver-name scripted_b1 --transport http --driver-cmd "python bench/b2p/drivers/scripted_brief1_driver.py"
python -m bench.b2p.runner --brief 01_three_keys_room --driver-name scripted_b1_mcp --transport mcp-stdio --driver-cmd "python bench/b2p/drivers/scripted_brief1_driver.py"

# Unit and integration tests:
python -m unittest discover -s bench/b2p/tests -v
```
