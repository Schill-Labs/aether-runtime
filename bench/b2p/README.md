# Aether Brief-to-Playable Benchmark (`bench/b2p`)

Measures whether an AI agent can turn a designer-written game brief into a playable Aether game with zero human edits, verified by an independent headless checker.

## Layout
- `bench/b2p/briefs/`: Six written briefs (`01_three_keys_room` through `06_hold_the_outpost`) and their machine-checkable `.spec.json` acceptance files (each stating the `8.0 m/s` grounded pawn speed, layout tolerances, per-brief `allowed_tools` allowlist, and paper-verified scripted paths).
- `bench/b2p/runner.py`: Starts `aether-host` headless behind `RecordingHttpProxy`, hands any pluggable CLI driver the brief and allowlisted tool catalog over HTTP or MCP stdio, hashes the host binary + harness + specs before and after the run, snapshots the authoritative live scene, and runs the independent checker.
- `bench/b2p/proxy.py` & `bench/b2p/mcp_proxy.py`: Allowlist-enforcing recording HTTP proxy (`time.perf_counter()` timings, request/response byte counts, GET + POST + refused calls with unique monotonic sequence numbers) and MCP JSON-RPC 2.0 stdio bridge.
- `bench/b2p/playtest_backend.py`: `PlaytestBackend` interface and `CurrentHostBackend` wired to `capture_frame`, `query_screen`, and `playtest_run` (from `claude/integration`) alongside `sim_step`/`observe`.
- `bench/b2p/checker.py`: Independent evaluator that reloads `scene.aether` in a brand-new `aether-host` process, audits `tool_trace.jsonl` against the brief allowlist, verifies entity counts and layout positions within tolerance, runs single or multiple named guard playtests, checks before/after gameplay state deltas (never inferring win from distance), surfaces `missing_capabilities` diagnostics, measures real GPU frame times, and writes `evidence/agent/b2p/<date>-<brief>-<driver>/result.json`.
- `bench/b2p/drivers/`: Proof drivers (`null_driver.py`, `scripted_brief1_driver.py`), local Ollama agent driver (`ollama_agent_driver.py` using `qwen2.5-coder:14b-instruct-q4_K_M` + `qwen2.5vl:7b` at zero cost), and anti-cheat challenger drivers (`cheat_*.py`). See `docs/agent/B2P_EXTERNAL_DRIVERS.md` for running Claude Code, Codex CLI, or Antigravity via the same driver interface.
- `bench/b2p/tests/test_b2p.py`: Automated `unittest` suite (Python 3.12 stdlib only), including a paper kinematics simulator for all six specs, hydrated `FakePlaytestBackend` tests for anti-cheat and all three Hold the Outpost guards, a mock-HTTP Ollama driver test, and live-host integration tests.

## Confinement & Honest Limitations
- **Drivers are NOT OS-sandboxed.** A driver runs as a normal child process with the current user's filesystem and network permissions. In particular, **a driver can scan or connect directly to `aether-host`'s loopback TCP port, bypassing `RecordingHttpProxy`, its tool allowlist, and `tool_trace.jsonl`**. Today's confinement is best-effort defense-in-depth: (1) per-brief tool allowlisting in `RecordingHttpProxy` (non-allowlisted calls are refused with HTTP 403 and never forwarded), (2) keeping `AETHER_B2P_SPEC_PATH`, `AETHER_B2P_EVIDENCE_DIR`, and the upstream `aether-host` port out of the driver's environment and off disk until after exit, and (3) pre/post SHA-256 hashing of the `aether-host` binary, all `bench/b2p/*.py` harness files, and all `.spec.json` files. Closing the loopback bypass requires a future OS sandbox (e.g., running the driver in a separate network namespace / Windows AppContainer with firewall rules blocking direct `aether-host` loopback access, or replacing the upstream loopback TCP listener with an inherited Unix domain socket / socketpair owned solely by the proxy).
- **Local Ollama driver safety:** `ollama_agent_driver.py` accepts `OLLAMA_HOST` with or without a scheme, refuses any non-loopback host, and refuses cloud/remote model tags (such as `:cloud` or remote registry prefixes).
- **Live cheat-driver caveat on today's `aether-host`:** On `claude/integration` (`dcc2e67`), `cheat_unblocked_door` fails `required_entities_and_counts` (layout mismatch) AND fails playtest for the same reason `scripted_brief1_driver.py` fails (`ToolRuntime` has 0 entities after `native_load_aether`). `cheat_write_win_flag` is refused 5/5 by the allowlist proxy (`HTTP 403`) and fails `integrity_no_tampering`. Playtest-level rejection of hydrated cheats is proven by `TestHydratedCheatRejectionAndControls` in `bench/b2p/tests/test_b2p.py`.

## Running
```bash
# Build aether-host first (from worktree root):
# CARGO_TARGET_DIR=./target CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo build -p aether-host --bin aether-host -j 3

# Null driver (must fail every brief 01..06):
python -m bench.b2p.runner --brief 06_hold_the_outpost --driver-name null --driver-cmd "python bench/b2p/drivers/null_driver.py"

# Scripted Brief 1 driver (HTTP or MCP stdio):
python -m bench.b2p.runner --brief 01_three_keys_room --driver-name scripted_b1 --transport http --driver-cmd "python bench/b2p/drivers/scripted_brief1_driver.py"
python -m bench.b2p.runner --brief 01_three_keys_room --driver-name scripted_b1_mcp --transport mcp-stdio --driver-cmd "python bench/b2p/drivers/scripted_brief1_driver.py"

# Local Ollama agent driver (requires local Ollama serving qwen2.5-coder:14b-instruct-q4_K_M and qwen2.5vl:7b):
python -m bench.b2p.runner --brief 01_three_keys_room --driver-name ollama_r1 --timeout-s 180 --driver-cmd "python bench/b2p/drivers/ollama_agent_driver.py --max-turns 8"

# Offline tests (the Ollama driver test uses a loopback mock):
python -m unittest discover -s bench/b2p/tests -v -k TestPaperKinematicsSimulator -k TestHydratedCheatRejectionAndControls

# Full suite, including integration tests against a built aether-host:
python -m unittest discover -s bench/b2p/tests -v
```
