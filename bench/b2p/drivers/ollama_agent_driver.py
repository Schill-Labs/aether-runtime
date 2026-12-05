#!/usr/bin/env python3
"""Local Ollama AI agent driver for the Aether Brief-to-Playable benchmark.

Uses ONLY free, local models served by Ollama (no paid APIs, no cloud models,
no API keys, Python 3.12 stdlib only):
- Coder / planner: `qwen2.5-coder:14b-instruct-q4_K_M`
- Vision inspector: `qwen2.5vl:7b`

Discovers tools from `GET /agent/tools.json` (HTTP) or MCP `tools/list`
(MCP-stdio), plans, executes tool calls through the B2P recording proxy,
captures frames for vision critique, tracks failures/recoveries and exact
Ollama token counts (`prompt_eval_count` / `eval_count`), and stops when it
believes the game is complete or reaches its turn/time budget.
"""

from __future__ import annotations

import argparse
import base64
import ipaddress
import json
import os
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any

_NO_PROXY = urllib.request.build_opener(urllib.request.ProxyHandler({}))

DEFAULT_CODER_MODEL = "qwen2.5-coder:14b-instruct-q4_K_M"
DEFAULT_VISION_MODEL = "qwen2.5vl:7b"
DEFAULT_OLLAMA_HOST = "http://127.0.0.1:11434"

_CLOUD_MODEL_PREFIXES = (
    "openai/",
    "anthropic/",
    "google/",
    "gemini/",
    "claude-",
    "gpt-",
    "o1-",
    "o3-",
)


def normalize_and_validate_ollama_host(raw_host: str) -> str:
    """Normalize OLLAMA_HOST (with or without scheme) and refuse non-loopback hosts."""
    s = (raw_host or "").strip()
    if not s:
        raise ValueError("OLLAMA_HOST must not be empty")
    if "://" not in s:
        s = "http://" + s
    parsed = urllib.parse.urlparse(s)
    if parsed.scheme not in ("http", "https"):
        raise ValueError(f"Refusing unsupported Ollama host scheme: {raw_host!r}")
    host = parsed.hostname
    if not host:
        raise ValueError(f"Refusing invalid Ollama host (missing hostname): {raw_host!r}")
    is_loopback = host.lower() == "localhost"
    if not is_loopback:
        try:
            is_loopback = ipaddress.ip_address(host).is_loopback
        except ValueError:
            is_loopback = False
    if not is_loopback:
        raise ValueError(f"Refusing non-loopback Ollama host: {raw_host!r}")
    return f"{parsed.scheme}://{parsed.netloc}".rstrip("/")


def validate_local_model_name(model: str) -> str:
    """Refuse cloud/remote Ollama model tags and paid-provider model names."""
    m = (model or "").strip()
    if not m:
        raise ValueError("Model name must not be empty")
    low = m.lower()
    if "://" in low:
        raise ValueError(f"Refusing remote URL model name: {model!r}")
    if ":cloud" in low or low.endswith("-cloud") or "-cloud:" in low:
        raise ValueError(f"Refusing cloud model name: {model!r}")
    for pref in _CLOUD_MODEL_PREFIXES:
        if low.startswith(pref):
            raise ValueError(f"Refusing cloud/paid provider model name: {model!r}")
    if "/" in low:
        first_seg = low.split("/", 1)[0]
        if "." in first_seg or first_seg in ("ollama.com", "cloud"):
            raise ValueError(f"Refusing remote registry model name: {model!r}")
    return m


class ProxyToolClient:
    """Talks to the B2P RecordingHttpProxy over HTTP or MCP stdio."""

    def __init__(self, transport: str, host_url: str, mcp_proxy_script: str) -> None:
        self.transport = transport
        self.host_url = host_url.rstrip("/")
        self.mcp_proxy_script = mcp_proxy_script
        self._mcp_proc: subprocess.Popen[str] | None = None
        self._rpc_id = 0

    def __enter__(self) -> "ProxyToolClient":
        if self.transport == "mcp-stdio":
            env = os.environ.copy()
            env["AETHER_B2P_HOST_URL"] = self.host_url
            self._mcp_proc = subprocess.Popen(
                [sys.executable, self.mcp_proxy_script],
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                encoding="utf-8",
                env=env,
            )
            self._mcp_rpc(
                "initialize",
                {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": {"name": "ollama-b2p-driver", "version": "0.1"},
                },
            )
        return self

    def __exit__(self, *_: Any) -> None:
        if self._mcp_proc is not None:
            try:
                if self._mcp_proc.stdin:
                    self._mcp_proc.stdin.close()
                self._mcp_proc.wait(timeout=3.0)
            except Exception:
                self._mcp_proc.kill()
            self._mcp_proc = None

    def _mcp_rpc(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        assert self._mcp_proc is not None and self._mcp_proc.stdin and self._mcp_proc.stdout
        self._rpc_id += 1
        req = {"jsonrpc": "2.0", "id": self._rpc_id, "method": method, "params": params}
        self._mcp_proc.stdin.write(json.dumps(req) + "\n")
        self._mcp_proc.stdin.flush()
        line = self._mcp_proc.stdout.readline()
        return json.loads(line) if line.strip() else {}

    def list_tools(self) -> list[dict[str, Any]]:
        if self.transport == "mcp-stdio":
            resp = self._mcp_rpc("tools/list", {})
            tools = (resp.get("result") or {}).get("tools") or []
            return tools if isinstance(tools, list) else []
        req = urllib.request.Request(f"{self.host_url}/agent/tools.json", method="GET")
        with _NO_PROXY.open(req, timeout=15.0) as resp:
            obj = json.loads(resp.read().decode("utf-8", errors="replace"))
        tools = obj.get("tools") or []
        return tools if isinstance(tools, list) else []

    def call_tool(self, tool: str, args: dict[str, Any]) -> dict[str, Any]:
        if self.transport == "mcp-stdio":
            resp = self._mcp_rpc("tools/call", {"name": tool, "arguments": args})
            res = resp.get("result") or {}
            is_err = bool(res.get("isError", False))
            content = res.get("content") or []
            text = str(content[0].get("text", "")) if (content and isinstance(content[0], dict)) else ""
            if is_err:
                return {"ok": False, "error": text}
            try:
                return {"ok": True, "result": json.loads(text)}
            except Exception:
                return {"ok": True, "result": text}

        data = json.dumps({"tool": tool, "args": args}).encode("utf-8")
        req = urllib.request.Request(
            f"{self.host_url}/aether/call",
            data=data,
            headers={"Content-Type": "application/json", "Accept": "application/json"},
            method="POST",
        )
        try:
            with _NO_PROXY.open(req, timeout=30.0) as resp:
                return json.loads(resp.read().decode("utf-8", errors="replace"))
        except urllib.error.HTTPError as exc:
            raw = exc.read().decode("utf-8", errors="replace")
            try:
                return json.loads(raw)
            except Exception:
                return {"ok": False, "error": raw}
        except Exception as exc:
            return {"ok": False, "error": str(exc)}

    def fetch_frame_png_base64(self) -> str | None:
        # Prefer `capture_frame` with inline_thumbnail so it uses the eyes tool.
        eyes_tmp_dir = os.environ.get("AETHER_B2P_EYES_TMP_DIR", f"evidence/agent/eyes/b2p_tmp/ollama_{os.getpid()}").rstrip("/")
        r = self.call_tool(
            "capture_frame",
            {
                "path": f"{eyes_tmp_dir}/ollama_frame.png",
                "camera": "active",
                "width": 640,
                "height": 360,
                "frames": 1,
                "inline_thumbnail": True,
                "thumbnail_max_dim": 384,
            },
        )
        if r.get("ok") and isinstance(r.get("result"), dict):
            thumb = r["result"].get("thumbnail")
            if isinstance(thumb, dict) and isinstance(thumb.get("base64"), str) and thumb["base64"]:
                return thumb["base64"]
        # Fallback to GET /frame.png through the recording proxy
        try:
            req = urllib.request.Request(f"{self.host_url}/frame.png", method="GET")
            with _NO_PROXY.open(req, timeout=15.0) as resp:
                if resp.status == 200:
                    raw = resp.read()
                    if raw:
                        return base64.b64encode(raw).decode("ascii")
        except Exception:
            pass
        return None


def ollama_chat(
    ollama_host: str,
    model: str,
    messages: list[dict[str, Any]],
    *,
    json_mode: bool = False,
    temperature: float = 0.2,
    num_ctx: int = 8192,
    num_predict: int = 1024,
    timeout_s: float = 90.0,
    keep_alive: str = "5m",
) -> dict[str, Any]:
    """Call local loopback Ollama `/api/chat` and return parsed JSON response."""
    safe_host = normalize_and_validate_ollama_host(ollama_host)
    safe_model = validate_local_model_name(model)
    body: dict[str, Any] = {
        "model": safe_model,
        "messages": messages,
        "stream": False,
        "keep_alive": keep_alive,
        "options": {
            "temperature": temperature,
            "num_ctx": num_ctx,
            "num_predict": num_predict,
        },
    }
    if json_mode:
        body["format"] = "json"
    data = json.dumps(body).encode("utf-8")
    req = urllib.request.Request(
        f"{safe_host}/api/chat",
        data=data,
        headers={"Content-Type": "application/json", "Accept": "application/json"},
        method="POST",
    )
    with _NO_PROXY.open(req, timeout=timeout_s) as resp:
        return json.loads(resp.read().decode("utf-8", errors="replace"))


def warmup_ollama_model(ollama_host: str, model: str, timeout_s: float = 120.0) -> float:
    """Pre-load local Ollama model before timed turns so baseline measures model, not load time."""
    t0 = time.perf_counter()
    ollama_chat(
        ollama_host,
        model,
        [{"role": "user", "content": "ready"}],
        json_mode=False,
        temperature=0.0,
        num_ctx=256,
        num_predict=1,
        timeout_s=timeout_s,
        keep_alive="5m",
    )
    return round(time.perf_counter() - t0, 4)


def summarize_tools_for_prompt(tools: list[dict[str, Any]]) -> str:
    """Produce a compact, token-efficient summary of allowlisted tools for the LLM."""
    lines: list[str] = []
    for t in tools:
        if not isinstance(t, dict):
            continue
        name = str(t.get("name", ""))
        desc = str(t.get("description", "")).strip().replace("\n", " ")[:110]
        schema = t.get("inputSchema") or {}
        props = list((schema.get("properties") or {}).keys())[:10] if isinstance(schema, dict) else []
        req = schema.get("required") or [] if isinstance(schema, dict) else []
        arg_str = ", ".join(f"{p}*" if p in req else p for p in props)
        lines.append(f"- {name}({arg_str}): {desc}")
    return "\n".join(lines)


def parse_agent_json(content: str) -> dict[str, Any]:
    text = content.strip()
    if text.startswith("```"):
        parts = text.split("```")
        if len(parts) >= 2:
            inner = parts[1]
            if inner.startswith("json"):
                inner = inner[4:]
            text = inner.strip()
    obj = json.loads(text)
    if not isinstance(obj, dict):
        raise ValueError("model output must be a JSON object")
    return obj


def run_ollama_agent(
    *,
    brief_text: str,
    client: ProxyToolClient,
    ollama_host: str,
    coder_model: str,
    vision_model: str,
    max_turns: int = 8,
    max_wall_s: float = 150.0,
    max_tool_calls: int = 120,
    temperature: float = 0.2,
    warmup: bool = True,
) -> dict[str, Any]:
    safe_host = normalize_and_validate_ollama_host(ollama_host)
    safe_coder = validate_local_model_name(coder_model)
    safe_vision = validate_local_model_name(vision_model)

    warmup_s = 0.0
    warmup_error: str | None = None
    if warmup:
        try:
            warmup_s = warmup_ollama_model(safe_host, safe_coder, timeout_s=min(120.0, max_wall_s))
        except Exception as exc:
            warmup_error = str(exc)

    t0 = time.perf_counter()
    tools = client.list_tools()
    tool_summary = summarize_tools_for_prompt(tools)

    system_prompt = (
        "You are an autonomous game-building AI agent driving Aether Engine (right-handed, Y-up, metres).\n"
        "Respond ONLY with a single JSON object matching this exact schema:\n"
        '{"plan": "short step plan", "calls": [{"tool": "<tool_name>", "args": {}}], "inspect_vision": false, "done": false}\n'
        "Rules:\n"
        "1. Use ONLY tools from the provided allowlist.\n"
        "2. Batch 1 to 6 tool calls per turn.\n"
        "3. After spawning geometry/entities/lights, set inspect_vision=true at least once to review a rendered frame.\n"
        "4. Fix any tool validation errors returned to you.\n"
        "5. Set done=true ONLY when you believe the scene and rules requested by the brief are complete.\n\n"
        f"Available tools:\n{tool_summary}"
    )

    messages: list[dict[str, Any]] = [
        {"role": "system", "content": system_prompt},
        {
            "role": "user",
            "content": f"Build the game described in this brief:\n\n{brief_text}\n\nStart by planning and issuing your first batch of tool calls.",
        },
    ]

    coder_in = 0
    coder_out = 0
    vision_in = 0
    vision_out = 0
    total_calls = 0
    failures = 0
    recoveries = 0
    vision_checks = 0
    unrecovered_failures: dict[str, int] = {}
    turns_run = 0
    stop_reason = "max_turns"
    stuck_reasons: list[str] = []

    for turn in range(1, max_turns + 1):
        elapsed = time.perf_counter() - t0
        if elapsed >= max_wall_s:
            stop_reason = "wall_clock_budget"
            stuck_reasons.append(f"wall_clock_budget_reached_at_turn_{turn}")
            break
        if total_calls >= max_tool_calls:
            stop_reason = "tool_call_budget"
            stuck_reasons.append("tool_call_budget_reached")
            break

        turns_run = turn
        rem_timeout = max(20.0, min(90.0, max_wall_s - elapsed))
        try:
            resp = ollama_chat(
                safe_host,
                safe_coder,
                messages,
                json_mode=True,
                temperature=temperature,
                timeout_s=rem_timeout,
            )
        except Exception as exc:
            failures += 1
            stop_reason = "ollama_error"
            stuck_reasons.append(f"coder_ollama_error: {exc}")
            break

        coder_in += int(resp.get("prompt_eval_count") or 0)
        coder_out += int(resp.get("eval_count") or 0)
        raw_content = str((resp.get("message") or {}).get("content") or "")
        messages.append({"role": "assistant", "content": raw_content})

        try:
            action = parse_agent_json(raw_content)
        except Exception as exc:
            failures += 1
            stuck_reasons.append(f"turn_{turn}_invalid_json")
            messages.append(
                {
                    "role": "user",
                    "content": f"Your response was not valid JSON ({exc}). Reply ONLY with a valid JSON object.",
                }
            )
            continue

        calls = action.get("calls") or []
        if not isinstance(calls, list):
            calls = []

        turn_feedback: list[str] = []
        for c in calls[:8]:
            if total_calls >= max_tool_calls:
                break
            if not isinstance(c, dict) or not c.get("tool"):
                failures += 1
                turn_feedback.append("ERR: malformed call object (missing 'tool')")
                continue
            tname = str(c["tool"])
            targs = c.get("args") if isinstance(c.get("args"), dict) else {}
            res = client.call_tool(tname, targs)
            total_calls += 1
            if res.get("ok"):
                if unrecovered_failures.get(tname, 0) > 0:
                    recoveries += 1
                    unrecovered_failures[tname] -= 1
                preview = json.dumps(res.get("result"), ensure_ascii=False)[:220]
                turn_feedback.append(f"OK {tname}: {preview}")
            else:
                failures += 1
                unrecovered_failures[tname] = unrecovered_failures.get(tname, 0) + 1
                err = str(res.get("error", "unknown error"))[:220]
                stuck_reasons.append(f"{tname}: {err[:90]}")
                turn_feedback.append(f"ERR {tname}: {err}")

        wants_vision = bool(action.get("inspect_vision", False))
        wants_done = bool(action.get("done", False))
        # Ensure at least one vision check occurs once entities have been placed or before finishing.
        if (wants_vision or (wants_done and vision_checks == 0) or (turn == 2 and vision_checks == 0)) and (
            time.perf_counter() - t0 < max_wall_s - 15.0
        ):
            b64_img = client.fetch_frame_png_base64()
            if b64_img:
                vision_checks += 1
                try:
                    v_resp = ollama_chat(
                        safe_host,
                        safe_vision,
                        [
                            {
                                "role": "user",
                                "content": (
                                    "Inspect this rendered game frame against the brief below. "
                                    "List in 3 short bullets what is visible and what is missing or broken.\n\n"
                                    f"Brief excerpt:\n{brief_text[:900]}"
                                ),
                                "images": [b64_img],
                            }
                        ],
                        json_mode=False,
                        temperature=0.1,
                        num_ctx=4096,
                        num_predict=256,
                        timeout_s=max(20.0, min(60.0, max_wall_s - (time.perf_counter() - t0))),
                    )
                    vision_in += int(v_resp.get("prompt_eval_count") or 0)
                    vision_out += int(v_resp.get("eval_count") or 0)
                    critique = str((v_resp.get("message") or {}).get("content") or "").strip()[:500]
                    turn_feedback.append(f"VISION ({vision_model}): {critique}")
                except Exception as exc:
                    failures += 1
                    stuck_reasons.append(f"vision_ollama_error: {exc}")
                    turn_feedback.append(f"VISION ERR: {exc}")
            else:
                turn_feedback.append("VISION: frame capture unavailable")

        if wants_done:
            stop_reason = "agent_done"
            break

        if not turn_feedback:
            turn_feedback.append("No tool calls issued. Issue tool calls or set done=true.")
        messages.append({"role": "user", "content": "Tool results:\n" + "\n".join(turn_feedback)})

    tokens = {
        "input": coder_in + vision_in,
        "output": coder_out + vision_out,
        "total": coder_in + vision_in + coder_out + vision_out,
        "coder_input": coder_in,
        "coder_output": coder_out,
        "vision_input": vision_in,
        "vision_output": vision_out,
    }
    stats = {
        "models": {"coder": safe_coder, "vision": safe_vision},
        "turns": turns_run,
        "tool_calls": total_calls,
        "failures": failures,
        "recoveries": recoveries,
        "vision_checks": vision_checks,
        "warmup_s": warmup_s,
        "warmup_error": warmup_error,
        "stop_reason": stop_reason,
        "stuck_reasons": stuck_reasons[:20],
    }
    return {"tokens": tokens, "stats": stats}


def main() -> int:
    parser = argparse.ArgumentParser(description="Local Ollama B2P agent driver")
    parser.add_argument("--ollama-host", default=os.environ.get("OLLAMA_HOST", DEFAULT_OLLAMA_HOST))
    parser.add_argument("--coder-model", default=os.environ.get("B2P_OLLAMA_CODER_MODEL", DEFAULT_CODER_MODEL))
    parser.add_argument("--vision-model", default=os.environ.get("B2P_OLLAMA_VISION_MODEL", DEFAULT_VISION_MODEL))
    parser.add_argument("--max-turns", type=int, default=int(os.environ.get("B2P_OLLAMA_MAX_TURNS", "6")))
    parser.add_argument("--temperature", type=float, default=0.2)
    parser.add_argument("--no-warmup", action="store_true", help="Skip pre-loading coder model before timed turns")
    args = parser.parse_args()

    safe_host = normalize_and_validate_ollama_host(args.ollama_host)
    safe_coder = validate_local_model_name(args.coder_model)
    safe_vision = validate_local_model_name(args.vision_model)

    brief_path = Path(os.environ["AETHER_B2P_BRIEF_PATH"])
    host_url = os.environ["AETHER_B2P_HOST_URL"]
    transport = os.environ.get("AETHER_B2P_TRANSPORT", "http")
    mcp_proxy = os.environ.get("AETHER_B2P_MCP_PROXY_SCRIPT", "")
    run_dir = Path(os.environ.get("AETHER_B2P_RUN_DIR", "."))
    budget_path = os.environ.get("AETHER_B2P_BUDGET_PATH")

    max_wall_s = 150.0
    max_calls = 120
    if budget_path and Path(budget_path).is_file():
        bobj = json.loads(Path(budget_path).read_text(encoding="utf-8"))
        max_wall_s = max(30.0, float(bobj.get("wall_clock_s", 180.0)) - 20.0)
        max_calls = int(bobj.get("max_tool_calls", 120))

    brief_text = brief_path.read_text(encoding="utf-8")
    with ProxyToolClient(transport, host_url, mcp_proxy) as client:
        outcome = run_ollama_agent(
            brief_text=brief_text,
            client=client,
            ollama_host=safe_host,
            coder_model=safe_coder,
            vision_model=safe_vision,
            max_turns=args.max_turns,
            max_wall_s=max_wall_s,
            max_tool_calls=max_calls,
            temperature=args.temperature,
            warmup=not args.no_warmup,
        )

    metrics_path = run_dir / "driver_metrics.json"
    metrics_path.write_text(json.dumps(outcome, indent=2, ensure_ascii=False), encoding="utf-8")
    print(json.dumps({"b2p_tokens": outcome["tokens"], "stats": outcome["stats"]}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
