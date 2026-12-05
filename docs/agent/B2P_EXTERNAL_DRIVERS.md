# Running External AI Agents as B2P Drivers (Claude Code, Codex, Antigravity)

This note documents how the existing Brief-to-Playable runner interface (`bench/b2p/runner.py`) can drive **Claude Code**, **OpenAI Codex CLI**, and **Antigravity** as pluggable drivers with zero changes to the runner, proxy, or independent checker. **This document is a specification only — do not run paid cloud drivers without owner approval.**

## 1. Shared Driver Contract
Every driver is invoked as an external CLI command via `python -m bench.b2p.runner`:

```bash
python -m bench.b2p.runner \
  --brief 01_three_keys_room \
  --driver-name <agent-id> \
  --transport mcp-stdio \
  --timeout-s 180 \
  --max-tool-calls 150 \
  --driver-cmd "<wrapper command>"
```

The runner automatically provides:
- `AETHER_B2P_BRIEF_PATH`: path to a read-only copy of the designer brief markdown (acceptance `.spec.json` is never exposed).
- `AETHER_B2P_TOOLS_PATH`: JSON catalog filtered strictly to the brief's `allowed_tools`.
- `AETHER_B2P_HOST_URL`: URL of `RecordingHttpProxy` (upstream `aether-host` port is hidden; non-allowlisted tools return HTTP 403; every POST/GET/refused call is logged with `time.perf_counter()` and byte sizes).
- `AETHER_B2P_MCP_PROXY_SCRIPT`: path to `bench/b2p/mcp_proxy.py`, a stdlib MCP JSON-RPC 2.0 stdio server forwarding `tools/list` and `tools/call` through `RecordingHttpProxy`.
- `AETHER_B2P_BUDGET_PATH`: wall-clock and tool-call limits.
- `AETHER_B2P_RUN_DIR`: scratch directory where the driver may write `driver_metrics.json` containing `{"tokens": {"input": ..., "output": ..., "total": ...}, "stats": {...}}` (recorded in `result.json` as `driver_reported_tokens` with `driver_reported_tokens_verified: false`).

The driver never runs the checker and never marks itself passing; after the driver exits, the runner snapshots `scene.aether` from the live host, verifies pre/post SHA-256 hashes of the host binary, harness code, and specs, and evaluates the scene in a brand-new `aether-host` process.

## 2. Wiring Each External Agent

### A. Claude Code (`claude`)
- **Transport:** `--transport mcp-stdio`.
- **MCP config:** A tiny wrapper script writes a temporary `mcp_config.json` registering `aether` as `{"command": "python", "args": ["$AETHER_B2P_MCP_PROXY_SCRIPT"], "env": {"AETHER_B2P_HOST_URL": "$AETHER_B2P_HOST_URL"}}`.
- **Invocation:**
  ```bash
  claude -p "$(cat "$AETHER_B2P_BRIEF_PATH")" \
    --mcp-config "$AETHER_B2P_RUN_DIR/mcp_config.json" \
    --allowedTools "mcp__aether__*" \
    --output-format json
  ```
- **Token & cost capture:** Parse `usage.input_tokens`, `usage.output_tokens`, `usage.cache_read_input_tokens`, and `total_cost_usd` from Claude Code's `--output-format json` stdout and write to `$AETHER_B2P_RUN_DIR/driver_metrics.json`.
- **Confinement note:** Disable filesystem/shell tools (`--disallowedTools Bash,Edit,Write`) so Claude Code builds strictly through Aether's MCP tools.

### B. OpenAI Codex CLI (`codex`)
- **Transport:** `--transport mcp-stdio`.
- **MCP config:** Register the `aether` MCP server pointing to `python $AETHER_B2P_MCP_PROXY_SCRIPT` in a temporary Codex `config.toml` (`CODEX_HOME="$AETHER_B2P_RUN_DIR/codex_home"`) with `approval_policy = "never"` and `sandbox_mode = "read-only"`.
- **Invocation:**
  ```bash
  codex exec --json "$(cat "$AETHER_B2P_BRIEF_PATH")"
  ```
- **Token capture:** Sum `usage.input_tokens` and `usage.output_tokens` from Codex's JSONL event stream and write to `$AETHER_B2P_RUN_DIR/driver_metrics.json`.

### C. Antigravity (`agy`)
- **Transport:** `--transport mcp-stdio`.
- **MCP config:** Point an isolated workspace/profile MCP configuration at `python $AETHER_B2P_MCP_PROXY_SCRIPT` with `AETHER_B2P_HOST_URL` forwarded, and disable workspace write tools so authoring goes solely through Aether's MCP surface.
- **Invocation:** Headless CLI / SDK single-turn run passing the brief text from `AETHER_B2P_BRIEF_PATH` with the same wall-clock and tool-call budget.
- **Token capture:** Extract session token totals from the run's transcript/telemetry JSON and write to `$AETHER_B2P_RUN_DIR/driver_metrics.json`.

## 3. Fair Cross-Agent Comparison Rules
- Every agent runs the exact same `.md` brief, identical `allowed_tools` allowlist, identical `max_tool_calls` and `wall_clock_s` budget, and `human_interventions == 0`.
- Each agent runs at least 3 repeats per brief to measure pass@1 and variance.
- Record all results—including failures, timeouts, and refused tool calls—under `evidence/agent/b2p/<date>-<brief>-<agent>_r<n>/result.json`.

## 4. Loopback Bypass Caveat & Future Sandboxing
Because external agent CLIs run unsandboxed as normal child processes on the same machine, a driver could scan localhost and connect directly to `aether-host`'s loopback TCP port, bypassing `RecordingHttpProxy`, its allowlist, and `tool_trace.jsonl`. A future OS-level sandbox would close this by isolating the driver in a network namespace (Linux) or AppContainer/firewall profile (Windows) that can only reach the proxy, or by moving `aether-host` <-> proxy IPC onto a private Unix domain socket / inherited socketpair with no loopback TCP listener.
