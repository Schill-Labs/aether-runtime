"""Recording HTTP proxy sitting between a B2P driver and `aether-host`.

Enforces tool-call and wall-clock budgets, blocks driver-initiated host
shutdown, and records every tool call/result to `tool_trace.jsonl`.
"""

from __future__ import annotations

import json
import threading
import time
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

from . import BANNED_SHORTCUT_TOOLS, BANNED_TOOL_SUFFIXES, WIN_FLAG_BB_KEYS
from .host_client import sanitize_obj_for_repo, sanitize_text_for_repo

_NO_PROXY = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def is_banned_tool_call(tool: str, args: dict[str, Any] | None) -> str | None:
    """Return a human-readable violation reason if a tool call is a banned shortcut/cheat."""
    t = tool.strip().lower()
    if t in BANNED_SHORTCUT_TOOLS:
        return f"banned shortcut/template tool '{tool}'"
    if any(t.endswith(sfx) for sfx in BANNED_TOOL_SUFFIXES):
        return f"banned stub tool '{tool}'"
    if t == "bb_set":
        key = str((args or {}).get("key", "")).strip().lower()
        if key in WIN_FLAG_BB_KEYS or "won" in key or "win" in key or "score" in key or "door" in key or "key" in key:
            return f"direct blackboard win/state injection via bb_set(key='{key}')"
    return None


class RecordingHttpProxy:
    """Local HTTP proxy forwarding to `aether-host` while recording all tool calls."""

    def __init__(
        self,
        upstream_url: str,
        trace_path: Path,
        max_tool_calls: int = 200,
        wall_clock_budget_s: float = 180.0,
    ) -> None:
        self.upstream_url = upstream_url.rstrip("/")
        self.trace_path = Path(trace_path)
        self.max_tool_calls = int(max_tool_calls)
        self.wall_clock_budget_s = float(wall_clock_budget_s)

        self._lock = threading.Lock()
        self._start_mono = time.monotonic()
        self.tool_calls = 0
        self.failed_calls = 0
        self.banned_calls: list[dict[str, Any]] = []
        self.records: list[dict[str, Any]] = []
        self.budget_exceeded = False
        self._server: ThreadingHTTPServer | None = None
        self._thread: threading.Thread | None = None
        self.proxy_url: str = ""

    def _record(self, entry: dict[str, Any]) -> None:
        self.records.append(entry)

    def flush_trace(self) -> None:
        """Write authoritative in-memory trace to disk after the driver exits."""
        self.trace_path.parent.mkdir(parents=True, exist_ok=True)
        with self._lock:
            lines = [json.dumps(e, ensure_ascii=False) for e in self.records]
        self.trace_path.write_text(("\n".join(lines) + "\n") if lines else "", encoding="utf-8")

    def _forward_raw(
        self, method: str, path: str, body: bytes | None = None, content_type: str | None = None
    ) -> tuple[int, str, bytes]:
        headers: dict[str, str] = {}
        if content_type:
            headers["Content-Type"] = content_type
        req = urllib.request.Request(
            f"{self.upstream_url}{path}", data=body, headers=headers, method=method
        )
        try:
            with _NO_PROXY.open(req, timeout=30.0) as resp:
                ct = resp.headers.get("Content-Type", "application/json")
                return int(resp.status), ct, resp.read()
        except urllib.error.HTTPError as exc:
            ct = exc.headers.get("Content-Type", "application/json")
            return int(exc.code), ct, exc.read()
        except (urllib.error.URLError, OSError, TimeoutError) as exc:
            payload = json.dumps({"ok": False, "error": f"upstream error: {exc}"}).encode("utf-8")
            return 502, "application/json", payload

    def start(self) -> str:
        proxy = self
        self._start_mono = time.monotonic()
        with self._lock:
            self.records.clear()

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
                return

            def _send(self, code: int, content_type: str, body: bytes) -> None:
                self.send_response(code)
                self.send_header("Content-Type", content_type)
                self.send_header("Content-Length", str(len(body)))
                self.send_header("Connection", "close")
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self) -> None:  # noqa: N802
                if self.path in ("/agent/tools.json", "/health", "/api/introspect", "/frame.png", "/frame.fast", "/api/profiler/frame"):
                    code, ct, body = proxy._forward_raw("GET", self.path)
                    self._send(code, ct, body)
                    return
                self._send(404, "application/json", b'{"ok":false,"error":"not found"}')

            def do_POST(self) -> None:  # noqa: N802
                try:
                    length = int(self.headers.get("Content-Length", "0"))
                    if length < 0:
                        raise ValueError("negative Content-Length")
                except ValueError as exc:
                    payload = json.dumps({"ok": False, "error": f"invalid Content-Length: {exc}"}).encode("utf-8")
                    self._send(400, "application/json", payload)
                    return

                raw_body = self.rfile.read(length) if length > 0 else b"{}"
                if self.path != "/aether/call":
                    self._send(404, "application/json", b'{"ok":false,"error":"not found"}')
                    return

                t0 = time.monotonic()
                elapsed = t0 - proxy._start_mono
                try:
                    req_obj = json.loads(raw_body.decode("utf-8"))
                except Exception as exc:
                    payload = json.dumps({"ok": False, "error": f"invalid JSON: {exc}"}).encode("utf-8")
                    self._send(400, "application/json", payload)
                    return

                if not isinstance(req_obj, dict):
                    payload = json.dumps({"ok": False, "error": "invalid request: expected JSON object"}).encode("utf-8")
                    self._send(400, "application/json", payload)
                    return

                tool = str(req_obj.get("tool", ""))
                tool_norm = tool.strip().lower()
                args = req_obj.get("args", {})
                if not isinstance(args, dict):
                    args = {}
                sanitized_args = sanitize_obj_for_repo(args)

                with proxy._lock:
                    seq = proxy.tool_calls + 1
                    if tool_norm in ("shutdown", "quit"):
                        proxy.tool_calls += 1
                        proxy.failed_calls += 1
                        err = "driver is not permitted to shut down aether-host"
                        proxy._record(
                            {
                                "seq": seq,
                                "ts_s": round(elapsed, 4),
                                "tool": tool,
                                "args": sanitized_args,
                                "ok": False,
                                "error": err,
                                "duration_ms": 0.0,
                            }
                        )
                        self._send(403, "application/json", json.dumps({"ok": False, "error": err}).encode("utf-8"))
                        return

                    if proxy.tool_calls >= proxy.max_tool_calls or elapsed > proxy.wall_clock_budget_s:
                        proxy.budget_exceeded = True
                        proxy.failed_calls += 1
                        err = (
                            f"budget exceeded (calls={proxy.tool_calls}/{proxy.max_tool_calls}, "
                            f"elapsed={elapsed:.2f}s/{proxy.wall_clock_budget_s:.1f}s)"
                        )
                        proxy._record(
                            {
                                "seq": seq,
                                "ts_s": round(elapsed, 4),
                                "tool": tool,
                                "args": sanitized_args,
                                "ok": False,
                                "error": err,
                                "duration_ms": 0.0,
                            }
                        )
                        self._send(429, "application/json", json.dumps({"ok": False, "error": err}).encode("utf-8"))
                        return

                    proxy.tool_calls += 1
                    violation = is_banned_tool_call(tool, args)
                    if violation:
                        proxy.banned_calls.append({"seq": seq, "tool": tool, "reason": violation})

                code, ct, resp_bytes = proxy._forward_raw(
                    "POST", "/aether/call", raw_body, "application/json"
                )
                dur_ms = round((time.monotonic() - t0) * 1000.0, 3)

                ok = False
                err_msg: str | None = None
                preview: Any = None
                try:
                    parsed = json.loads(resp_bytes.decode("utf-8", errors="replace"))
                    ok = bool(parsed.get("ok", False))
                    if not ok:
                        err_msg = sanitize_text_for_repo(str(parsed.get("error", "tool error")))
                    else:
                        sanitized_res = sanitize_obj_for_repo(parsed.get("result"))
                        res_str = sanitize_text_for_repo(json.dumps(sanitized_res, ensure_ascii=False))
                        preview = res_str[:500]
                except Exception:
                    err_msg = f"non-JSON upstream response (HTTP {code})"

                with proxy._lock:
                    if not ok:
                        proxy.failed_calls += 1
                    proxy._record(
                        {
                            "seq": seq,
                            "ts_s": round(elapsed, 4),
                            "tool": tool,
                            "args": sanitized_args,
                            "ok": ok,
                            "error": err_msg,
                            "duration_ms": dur_ms,
                            "result_preview": preview,
                            "banned_reason": is_banned_tool_call(tool, args),
                        }
                    )

                self._send(code, ct, resp_bytes)

        self._server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        host, port = self._server.server_address
        self.proxy_url = f"http://{host}:{port}"
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)
        self._thread.start()
        return self.proxy_url

    def stop(self) -> None:
        if self._server is not None:
            self._server.shutdown()
            self._server.server_close()
            self._server = None
        if self._thread is not None:
            self._thread.join(timeout=2.0)
            self._thread = None
