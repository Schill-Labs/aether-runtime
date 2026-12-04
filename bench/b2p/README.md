# Aether Brief-to-Playable Benchmark (`bench/b2p`)

Measures whether an AI agent can turn a designer-written game brief into a playable Aether game with zero human edits, verified by an independent headless checker.

## Layout
- `bench/b2p/briefs/`: Five written briefs (`01_three_keys_room` through `05_coliseum_slice_lite`) and their machine-checkable `.spec.json` acceptance files.
- `bench/b2p/runner.py`: Starts `aether-host` headless behind `RecordingHttpProxy`, invokes any pluggable CLI driver over HTTP or MCP stdio, enforces tool-call and wall-clock budgets, snapshots the authoritative live scene, and runs the independent checker.
- `bench/b2p/proxy.py` & `bench/b2p/mcp_proxy.py`: Recording HTTP proxy and MCP JSON-RPC 2.0 stdio bridge.
- `bench/b2p/playtest_backend.py`: Small `PlaytestBackend` interface isolating checker logic from engine tool changes (ready to swap in `playtest_run`, `capture_frame`, and `query_screen`).
- `bench/b2p/checker.py`: Independent evaluator that reloads `scene.aether` in a brand-new `aether-host` process, audits `tool_trace.jsonl` for banned shortcuts/cheats, checks spec SHA-256 integrity, verifies entities, runs negative-guard and win/lose scripted playtests, measures real frame times, and writes `evidence/agent/b2p/<date>-<brief>-<driver>/result.json`.
- `bench/b2p/drivers/`: Proof drivers (`null_driver.py`, `scripted_brief1_driver.py`) and anti-cheat challenger drivers (`cheat_*.py`).
- `bench/b2p/tests/test_b2p.py`: Automated `unittest` suite (Python 3.12 stdlib only).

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
