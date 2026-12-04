"""Process lifecycle wrappers and HTTP/MCP/Stdio/SaaS clients for AetherEngine E2E tests."""

from __future__ import annotations

import base64
import collections
import hashlib
import hmac
import json
import os
import queue
import socket
import ssl
import struct
import subprocess
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass
from pathlib import Path
from typing import Any, IO, Sequence

from .env import IsolatedEnv
from .registry import SkipPendingImpl

_NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


class HostApiError(RuntimeError):
    """HTTP-level error returned by an AetherEngine HTTP server."""

    def __init__(self, status: int, message: str, payload: Any = None) -> None:
        super().__init__(f"HTTP {status}: {message}")
        self.status = status
        self.message = message
        self.payload = payload


class HostRpcError(RuntimeError):
    """Tool execution error returned by ``POST /aether/call`` or Agent Stdio."""

    def __init__(self, message: str, payload: Any = None) -> None:
        super().__init__(message)
        self.message = message
        self.payload = payload


class McpRpcError(RuntimeError):
    """JSON-RPC 2.0 error returned by ``aether-host.exe --mcp``."""

    def __init__(self, code: int, message: str, data: Any = None) -> None:
        super().__init__(f"MCP error {code}: {message}")
        self.code = code
        self.message = message
        self.data = data


def pick_free_port(host: str = "127.0.0.1") -> int:
    """Allocate a non-zero ephemeral TCP port on ``host``."""
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        sock.bind((host, 0))
        return int(sock.getsockname()[1])


def sign_stripe_webhook(
    payload_bytes: bytes | str,
    secret: str,
    timestamp: int | None = None,
) -> str:
    """Compute Stripe ``stripe-signature`` header value ``t=<ts>,v1=<hmac_sha256_hex>``."""
    ts = int(time.time()) if timestamp is None else int(timestamp)
    raw = payload_bytes.encode("utf-8") if isinstance(payload_bytes, str) else payload_bytes
    signed = f"{ts}.".encode("utf-8") + raw
    sig = hmac.new(secret.encode("utf-8"), signed, hashlib.sha256).hexdigest()
    return f"t={ts},v1={sig}"


def _http_request(
    method: str,
    url: str,
    *,
    json_body: Any = None,
    raw_body: bytes | None = None,
    headers: dict[str, str] | None = None,
    timeout: float = 30.0,
) -> tuple[int, dict[str, str], bytes]:
    req_headers: dict[str, str] = {"Accept": "*/*"}
    data: bytes | None = None
    if json_body is not None:
        data = json.dumps(json_body).encode("utf-8")
        req_headers["Content-Type"] = "application/json"
    elif raw_body is not None:
        data = raw_body
    if headers:
        req_headers.update(headers)

    req = urllib.request.Request(url, data=data, headers=req_headers, method=method.upper())
    try:
        with _NO_PROXY_OPENER.open(req, timeout=timeout) as resp:
            resp_headers = {k.lower(): v for k, v in resp.headers.items()}
            return int(resp.status), resp_headers, resp.read()
    except urllib.error.HTTPError as exc:
        resp_headers = {k.lower(): v for k, v in exc.headers.items()} if exc.headers else {}
        body = exc.read() if exc.fp is not None else b""
        return int(exc.code), resp_headers, body


def _parse_json_or_text(raw: bytes) -> Any:
    text = raw.decode("utf-8", errors="replace")
    if not text.strip():
        return {}
    try:
        return json.loads(text)
    except json.JSONDecodeError:
        return text


def _pump_lines(stream: IO[bytes], out_queue: queue.Queue[str | None], ring: collections.deque[str] | None = None) -> None:
    try:
        while True:
            raw_line = stream.readline()
            if not raw_line:
                break
            line = raw_line.decode("utf-8", errors="replace").rstrip("\r\n")
            if ring is not None:
                ring.append(line)
            out_queue.put(line)
    except Exception:
        pass
    finally:
        out_queue.put(None)


class HostHttpClient:
    """HTTP client for ``aether-host.exe --agent-http``."""

    def __init__(self, base_url: str, timeout: float = 30.0) -> None:
        self.base_url = base_url.rstrip("/")
        self.timeout = timeout

    def _get_json(self, path: str, timeout: float | None = None) -> Any:
        status, _, body = _http_request("GET", f"{self.base_url}{path}", timeout=timeout or self.timeout)
        parsed = _parse_json_or_text(body)
        if status >= 400:
            raise HostApiError(status, f"GET {path} failed", parsed)
        return parsed

    def health(self, timeout: float | None = None) -> dict[str, Any]:
        res = self._get_json("/health", timeout=timeout)
        assert isinstance(res, dict)
        return res

    def introspect(self, timeout: float | None = None) -> dict[str, Any]:
        res = self._get_json("/api/introspect", timeout=timeout)
        assert isinstance(res, dict)
        return res

    def tools_json(self, timeout: float | None = None) -> dict[str, Any]:
        res = self._get_json("/agent/tools.json", timeout=timeout)
        assert isinstance(res, dict)
        return res

    def frame_fast(self, timeout: float | None = None) -> tuple[bytes, dict[str, str]]:
        status, headers, body = _http_request("GET", f"{self.base_url}/frame.fast", timeout=timeout or self.timeout)
        if status >= 400:
            raise HostApiError(status, "GET /frame.fast failed", _parse_json_or_text(body))
        return body, headers

    def frame_png(self, timeout: float | None = None) -> bytes:
        status, _, body = _http_request("GET", f"{self.base_url}/frame.png", timeout=timeout or self.timeout)
        if status >= 400:
            raise HostApiError(status, "GET /frame.png failed", _parse_json_or_text(body))
        return body

    def viewport_step(self, timeout: float | None = None, **kwargs: Any) -> tuple[bytes, dict[str, str]]:
        status, headers, body = _http_request(
            "POST",
            f"{self.base_url}/api/viewport/step",
            json_body=kwargs,
            timeout=timeout or self.timeout,
        )
        if status >= 400:
            raise HostApiError(status, "POST /api/viewport/step failed", _parse_json_or_text(body))
        return body, headers

    def port_upload(
        self,
        files: dict[str, str],
        *,
        engine: str = "auto",
        apply_to_scene: bool = True,
        timeout: float | None = None,
    ) -> Any:
        payload = {"files": files, "engine": engine, "apply_to_scene": apply_to_scene}
        status, _, body = _http_request(
            "POST",
            f"{self.base_url}/api/port/upload",
            json_body=payload,
            timeout=timeout or self.timeout,
        )
        parsed = _parse_json_or_text(body)
        if status >= 400 or (isinstance(parsed, dict) and parsed.get("ok") is False):
            err_msg = parsed.get("error", f"HTTP {status}") if isinstance(parsed, dict) else str(parsed)
            raise HostRpcError(str(err_msg), parsed)
        if isinstance(parsed, dict) and "result" in parsed:
            return parsed["result"]
        return parsed

    def call(self, tool: str, args: dict[str, Any] | None = None, timeout: float | None = None) -> Any:
        status, _, body = _http_request(
            "POST",
            f"{self.base_url}/aether/call",
            json_body={"tool": tool, "args": args or {}},
            timeout=timeout or self.timeout,
        )
        parsed = _parse_json_or_text(body)
        if status >= 400 or (isinstance(parsed, dict) and parsed.get("ok") is False):
            err_msg = parsed.get("error", f"HTTP {status}") if isinstance(parsed, dict) else str(parsed)
            raise HostRpcError(str(err_msg), parsed)
        if isinstance(parsed, dict) and "result" in parsed:
            return parsed["result"]
        return parsed

    def get_profiler_frame(self, timeout: float | None = None) -> dict[str, Any]:
        """Fetch ``GET /api/profiler/frame`` JSON frame tree."""
        res = self._get_json("/api/profiler/frame", timeout=timeout)
        assert isinstance(res, dict)
        return res

    def ws_viewport_url(self, path: str = "/ws/viewport") -> str:
        """Build the ``ws://`` or ``wss://`` URL for viewport frame streaming."""
        norm = path if path.startswith("/") else f"/{path}"
        if self.base_url.startswith("https://"):
            return "wss://" + self.base_url[len("https://") :] + norm
        if self.base_url.startswith("http://"):
            return "ws://" + self.base_url[len("http://") :] + norm
        return f"ws://{self.base_url}{norm}"

    def connect_ws_viewport(
        self,
        *,
        path: str = "/ws/viewport",
        timeout: float | None = None,
        headers: dict[str, str] | None = None,
    ) -> WebSocketClient:
        """Open an RFC 6455 WebSocket connection to ``/ws/viewport``."""
        client = WebSocketClient(
            self.ws_viewport_url(path),
            timeout=timeout if timeout is not None else self.timeout,
            headers=headers,
        )
        return client.connect()

    def raw_get(self, path: str, timeout: float | None = None) -> tuple[int, dict[str, str], bytes]:
        norm = path if path.startswith("/") else f"/{path}"
        return _http_request("GET", f"{self.base_url}{norm}", timeout=timeout or self.timeout)

    def raw_post(
        self,
        path: str,
        *,
        json_body: Any = None,
        raw_body: bytes | None = None,
        headers: dict[str, str] | None = None,
        timeout: float | None = None,
    ) -> tuple[int, dict[str, str], bytes]:
        norm = path if path.startswith("/") else f"/{path}"
        return _http_request(
            "POST",
            f"{self.base_url}{norm}",
            json_body=json_body,
            raw_body=raw_body,
            headers=headers,
            timeout=timeout or self.timeout,
        )


class HostProcess:
    """Context manager launching ``aether-host.exe --agent-http`` in an isolated environment."""

    def __init__(
        self,
        exe_path: Path | None,
        isolated_env: IsolatedEnv,
        *,
        width: int = 320,
        height: int = 180,
        backend: str | None = None,
        taa: bool | None = None,
        ray_shadows: bool = False,
        extra_args: Sequence[str] = (),
        env_overrides: dict[str, str | None] | None = None,
        inherit_byok_keys: bool = False,
        startup_timeout: float = 30.0,
        request_timeout: float = 30.0,
        log_prefix: str = "host",
    ) -> None:
        if exe_path is None or not Path(exe_path).is_file():
            raise SkipPendingImpl("aether-host.exe binary not found")
        self.exe_path = Path(exe_path)
        self.isolated_env = isolated_env
        self.width = width
        self.height = height
        self.backend = backend
        self.taa = taa
        self.ray_shadows = ray_shadows
        self.extra_args = tuple(extra_args)
        self.env_overrides = env_overrides
        self.inherit_byok_keys = inherit_byok_keys
        self.startup_timeout = startup_timeout
        self.request_timeout = request_timeout
        self.log_prefix = log_prefix

        self.port: int = 0
        self.base_url: str = ""
        self.client: HostHttpClient | None = None
        self.proc: subprocess.Popen[bytes] | None = None
        self.stdout_path: Path = isolated_env.logs / f"{log_prefix}_stdout.log"
        self.stderr_path: Path = isolated_env.logs / f"{log_prefix}_stderr.log"
        self._stdout_file: IO[bytes] | None = None
        self._stderr_file: IO[bytes] | None = None
        self._closed = False

    def start(self) -> HostProcess:
        self.port = pick_free_port("127.0.0.1")
        self.base_url = f"http://127.0.0.1:{self.port}"
        cmd = [
            str(self.exe_path),
            "--agent-http",
            f"127.0.0.1:{self.port}",
            "--width",
            str(self.width),
            "--height",
            str(self.height),
        ]
        if self.backend:
            cmd.append(f"--{self.backend.lstrip('-')}")
        if self.taa is True:
            cmd.append("--taa")
        elif self.taa is False:
            cmd.append("--no-taa")
        if self.ray_shadows:
            cmd.append("--ray-shadows")
        cmd.extend(self.extra_args)

        proc_env = self.isolated_env.build_env(
            self.env_overrides,
            inherit_byok_keys=self.inherit_byok_keys,
        )
        self._stdout_file = open(self.stdout_path, "wb")
        self._stderr_file = open(self.stderr_path, "wb")
        self.proc = subprocess.Popen(
            cmd,
            cwd=str(self.isolated_env.work),
            env=proc_env,
            stdin=subprocess.DEVNULL,
            stdout=self._stdout_file,
            stderr=self._stderr_file,
        )
        self.client = HostHttpClient(self.base_url, timeout=self.request_timeout)

        deadline = time.monotonic() + self.startup_timeout
        last_err: Exception | None = None
        while time.monotonic() < deadline:
            rc = self.proc.poll()
            if rc is not None:
                err_tail = self.stderr_text()[-1000:]
                out_tail = self.stdout_text()[-500:]
                self.close()
                raise RuntimeError(
                    f"aether-host.exe exited early with code {rc}\nSTDOUT:\n{out_tail}\nSTDERR:\n{err_tail}"
                )
            try:
                self.client.health(timeout=1.5)
                return self
            except Exception as exc:
                last_err = exc
                time.sleep(0.05)

        err_tail = self.stderr_text()[-1000:]
        self.close()
        raise TimeoutError(
            f"Timed out waiting for aether-host.exe at {self.base_url}/health ({last_err})\nSTDERR:\n{err_tail}"
        )

    def stdout_text(self) -> str:
        if not self.stdout_path.is_file():
            return ""
        return self.stdout_path.read_text(encoding="utf-8", errors="replace")

    def stderr_text(self) -> str:
        if not self.stderr_path.is_file():
            return ""
        return self.stderr_path.read_text(encoding="utf-8", errors="replace")

    def close(self) -> None:
        if self._closed:
            return
        self._closed = True
        if self.proc is not None and self.proc.poll() is None:
            if self.client is not None:
                try:
                    self.client.call("shutdown", {}, timeout=2.0)
                except Exception:
                    pass
            try:
                self.proc.wait(timeout=5.0)
            except subprocess.TimeoutExpired:
                self.proc.terminate()
                try:
                    self.proc.wait(timeout=3.0)
                except subprocess.TimeoutExpired:
                    self.proc.kill()
                    self.proc.wait(timeout=2.0)
        for fh in (self._stdout_file, self._stderr_file):
            if fh is not None:
                try:
                    fh.close()
                except OSError:
                    pass
        self._stdout_file = None
        self._stderr_file = None

    def __enter__(self) -> HostProcess:
        return self.start()

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.close()


class _LinePipeProcess:
    """Windows-safe newline-delimited UTF-8 pipe process using daemon reader threads."""

    def __init__(
        self,
        cmd: Sequence[str],
        *,
        cwd: Path,
        env: dict[str, str],
        default_timeout: float = 30.0,
    ) -> None:
        self.cmd = list(cmd)
        self.cwd = cwd
        self.env = env
        self.default_timeout = default_timeout
        self.proc: subprocess.Popen[bytes] | None = None
        self._stdout_q: queue.Queue[str | None] = queue.Queue()
        self._stderr_q: queue.Queue[str | None] = queue.Queue()
        self._stderr_ring: collections.deque[str] = collections.deque(maxlen=200)
        self._out_thread: threading.Thread | None = None
        self._err_thread: threading.Thread | None = None
        self._closed = False

    def start(self) -> _LinePipeProcess:
        self.proc = subprocess.Popen(
            self.cmd,
            cwd=str(self.cwd),
            env=self.env,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            bufsize=0,
        )
        assert self.proc.stdout is not None and self.proc.stderr is not None
        self._out_thread = threading.Thread(
            target=_pump_lines,
            args=(self.proc.stdout, self._stdout_q, None),
            daemon=True,
        )
        self._err_thread = threading.Thread(
            target=_pump_lines,
            args=(self.proc.stderr, self._stderr_q, self._stderr_ring),
            daemon=True,
        )
        self._out_thread.start()
        self._err_thread.start()
        return self

    def stderr_tail(self) -> str:
        return "\n".join(self._stderr_ring)

    def _send_json(self, obj: dict[str, Any]) -> None:
        if self.proc is None or self.proc.stdin is None:
            raise RuntimeError("Process not started")
        line = (json.dumps(obj) + "\n").encode("utf-8")
        self.proc.stdin.write(line)
        self.proc.stdin.flush()

    def _recv_json(self, timeout: float | None = None) -> dict[str, Any]:
        deadline = time.monotonic() + (timeout if timeout is not None else self.default_timeout)
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError(
                    f"Timed out waiting for stdout line from {self.cmd[0]}\nSTDERR:\n{self.stderr_tail()}"
                )
            try:
                line = self._stdout_q.get(timeout=remaining)
            except queue.Empty as exc:
                raise TimeoutError(
                    f"Timed out waiting for stdout line from {self.cmd[0]}\nSTDERR:\n{self.stderr_tail()}"
                ) from exc
            if line is None:
                rc = self.proc.poll() if self.proc else None
                raise EOFError(
                    f"Process {self.cmd[0]} closed stdout (rc={rc})\nSTDERR:\n{self.stderr_tail()}"
                )
            stripped = line.strip()
            if not stripped:
                continue
            parsed = json.loads(stripped)
            if isinstance(parsed, dict):
                return parsed

    def _shutdown_wait(self) -> None:
        if self._closed:
            return
        self._closed = True
        if self.proc is not None:
            if self.proc.stdin is not None:
                try:
                    self.proc.stdin.close()
                except OSError:
                    pass
            if self.proc.poll() is None:
                try:
                    self.proc.wait(timeout=3.0)
                except subprocess.TimeoutExpired:
                    self.proc.terminate()
                    try:
                        self.proc.wait(timeout=2.0)
                    except subprocess.TimeoutExpired:
                        self.proc.kill()
                        self.proc.wait(timeout=2.0)
        for t in (self._out_thread, self._err_thread):
            if t is not None and t.is_alive():
                t.join(timeout=1.0)


class McpStdioClient(_LinePipeProcess):
    """JSON-RPC 2.0 MCP client over ``aether-host.exe --mcp`` stdin/stdout."""

    def __init__(
        self,
        exe_path: Path | None,
        isolated_env: IsolatedEnv,
        *,
        extra_args: Sequence[str] = (),
        env_overrides: dict[str, str | None] | None = None,
        inherit_byok_keys: bool = False,
        timeout: float = 30.0,
    ) -> None:
        if exe_path is None or not Path(exe_path).is_file():
            raise SkipPendingImpl("aether-host.exe binary not found")
        cmd = [str(exe_path), "--mcp", *extra_args]
        env = isolated_env.build_env(env_overrides, inherit_byok_keys=inherit_byok_keys)
        super().__init__(cmd, cwd=isolated_env.work, env=env, default_timeout=timeout)
        self._next_id = 1

    def request(self, method: str, params: dict[str, Any] | None = None, timeout: float | None = None) -> Any:
        req_id = self._next_id
        self._next_id += 1
        self._send_json({"jsonrpc": "2.0", "id": req_id, "method": method, "params": params or {}})
        while True:
            msg = self._recv_json(timeout=timeout)
            if msg.get("id") != req_id:
                continue
            if "error" in msg and msg["error"] is not None:
                err = msg["error"]
                raise McpRpcError(
                    int(err.get("code", -32000)),
                    str(err.get("message", "MCP error")),
                    err.get("data"),
                )
            return msg.get("result")

    def notify(self, method: str, params: dict[str, Any] | None = None) -> None:
        self._send_json({"jsonrpc": "2.0", "method": method, "params": params or {}})

    def initialize(self, protocol_version: str = "2024-11-05") -> dict[str, Any]:
        res = self.request("initialize", {"protocolVersion": protocol_version})
        assert isinstance(res, dict)
        return res

    def ping(self) -> dict[str, Any]:
        res = self.request("ping", {})
        assert isinstance(res, dict)
        return res

    def list_resources(self) -> list[dict[str, Any]]:
        res = self.request("resources/list", {})
        return list(res.get("resources", [])) if isinstance(res, dict) else []

    def read_resource(self, uri: str) -> Any:
        res = self.request("resources/read", {"uri": uri})
        contents = res.get("contents", []) if isinstance(res, dict) else []
        if contents and isinstance(contents[0], dict) and "text" in contents[0]:
            text = contents[0]["text"]
            try:
                return json.loads(text)
            except json.JSONDecodeError:
                return text
        return res

    def list_prompts(self) -> list[dict[str, Any]]:
        res = self.request("prompts/list", {})
        return list(res.get("prompts", [])) if isinstance(res, dict) else []

    def get_prompt(self, name: str, arguments: dict[str, Any] | None = None) -> dict[str, Any]:
        res = self.request("prompts/get", {"name": name, "arguments": arguments or {}})
        assert isinstance(res, dict)
        return res

    def list_tools(self) -> list[dict[str, Any]]:
        res = self.request("tools/list", {})
        return list(res.get("tools", [])) if isinstance(res, dict) else []

    def call_tool(
        self,
        name: str,
        arguments: dict[str, Any] | None = None,
        timeout: float | None = None,
    ) -> tuple[Any, bool]:
        res = self.request("tools/call", {"name": name, "arguments": arguments or {}}, timeout=timeout)
        is_error = bool(res.get("isError", False)) if isinstance(res, dict) else False
        contents = res.get("content", []) if isinstance(res, dict) else []
        if contents and isinstance(contents[0], dict) and "text" in contents[0]:
            text = contents[0]["text"]
            if not is_error:
                try:
                    return json.loads(text), False
                except json.JSONDecodeError:
                    return text, False
            return text, True
        return res, is_error

    def close(self) -> None:
        if not self._closed and self.proc is not None and self.proc.poll() is None:
            try:
                self.call_tool("quit", {}, timeout=2.0)
            except Exception:
                pass
        self._shutdown_wait()

    def __enter__(self) -> McpStdioClient:
        self.start()
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.close()


class AgentStdioClient(_LinePipeProcess):
    """Newline-delimited JSON client over ``aether-host.exe --agent-stdio``."""

    def __init__(
        self,
        exe_path: Path | None,
        isolated_env: IsolatedEnv,
        *,
        extra_args: Sequence[str] = (),
        env_overrides: dict[str, str | None] | None = None,
        inherit_byok_keys: bool = False,
        timeout: float = 30.0,
    ) -> None:
        if exe_path is None or not Path(exe_path).is_file():
            raise SkipPendingImpl("aether-host.exe binary not found")
        cmd = [str(exe_path), "--agent-stdio", *extra_args]
        env = isolated_env.build_env(env_overrides, inherit_byok_keys=inherit_byok_keys)
        super().__init__(cmd, cwd=isolated_env.work, env=env, default_timeout=timeout)
        self._next_id = 1

    def call(self, tool: str, args: dict[str, Any] | None = None, timeout: float | None = None) -> Any:
        req_id = self._next_id
        self._next_id += 1
        self._send_json({"id": req_id, "tool": tool, "args": args or {}})
        while True:
            msg = self._recv_json(timeout=timeout)
            if msg.get("id") != req_id:
                continue
            if msg.get("ok") is False:
                raise HostRpcError(str(msg.get("error", "agent stdio error")), msg)
            return msg.get("result")

    def close(self) -> None:
        if not self._closed and self.proc is not None and self.proc.poll() is None:
            try:
                self.call("shutdown", {}, timeout=2.0)
            except Exception:
                pass
        self._shutdown_wait()

    def __enter__(self) -> AgentStdioClient:
        self.start()
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.close()


class SaasClient:
    """HTTP client for ``saas/server.mjs`` endpoints returning ``(status, body)``."""

    def __init__(self, base_url: str, api_key: str | None = None, timeout: float = 10.0) -> None:
        self.base_url = base_url.rstrip("/")
        self.api_key = api_key
        self.timeout = timeout

    def _req(
        self,
        method: str,
        path: str,
        *,
        json_body: Any = None,
        raw_body: bytes | None = None,
        headers: dict[str, str] | None = None,
        bearer_key: str | None = None,
    ) -> tuple[int, Any]:
        req_headers = dict(headers or {})
        key = bearer_key if bearer_key is not None else self.api_key
        if key:
            req_headers.setdefault("Authorization", f"Bearer {key}")
        status, _, body = _http_request(
            method,
            f"{self.base_url}{path}",
            json_body=json_body,
            raw_body=raw_body,
            headers=req_headers,
            timeout=self.timeout,
        )
        return status, _parse_json_or_text(body)

    def health(self) -> tuple[int, Any]:
        return self._req("GET", "/health", bearer_key="")

    def checkout(self, tier: str = "indie_pro", email: str | None = None) -> tuple[int, Any]:
        payload: dict[str, Any] = {"tier": tier}
        if email is not None:
            payload["email"] = email
        return self._req("POST", "/api/checkout", json_body=payload, bearer_key="")

    def webhook(
        self,
        event_dict: dict[str, Any],
        *,
        webhook_secret: str | None = None,
        signature: str | None = None,
        timestamp: int | None = None,
    ) -> tuple[int, Any]:
        raw = json.dumps(event_dict).encode("utf-8")
        headers: dict[str, str] = {"Content-Type": "application/json"}
        if signature is not None:
            headers["stripe-signature"] = signature
        elif webhook_secret:
            headers["stripe-signature"] = sign_stripe_webhook(raw, webhook_secret, timestamp=timestamp)
        return self._req("POST", "/api/webhook", raw_body=raw, headers=headers, bearer_key="")

    def session_claim(self, session_id: str) -> tuple[int, Any]:
        return self._req("POST", "/api/session/claim", json_body={"session_id": session_id}, bearer_key="")

    def entitlement(self, api_key: str | None = None) -> tuple[int, Any]:
        return self._req("GET", "/api/entitlement", bearer_key=api_key if api_key is not None else self.api_key)

    def portal(self, api_key: str | None = None) -> tuple[int, Any]:
        return self._req("POST", "/api/portal", json_body={}, bearer_key=api_key if api_key is not None else self.api_key)

    def license_tiers(self) -> tuple[int, Any]:
        return self._req("GET", "/api/license/tiers", bearer_key="")

    def license_lease(
        self,
        *,
        api_key: str | None = None,
        tier: str | None = None,
        machine_id: str | None = None,
        seats: int | None = None,
        ttl_days: int | None = None,
        offline_grace_days: int | None = None,
    ) -> tuple[int, Any]:
        body: dict[str, Any] = {}
        if tier is not None:
            body["tier"] = tier
        if machine_id is not None:
            body["machine_id"] = machine_id
        if seats is not None:
            body["seats"] = seats
        if ttl_days is not None:
            body["ttl_days"] = ttl_days
        if offline_grace_days is not None:
            body["offline_grace_days"] = offline_grace_days
        return self._req("POST", "/api/license/lease", json_body=body, bearer_key=api_key)

    def license_verify(
        self,
        token: str,
        *,
        machine_id: str | None = None,
        now_unix: int | None = None,
    ) -> tuple[int, Any]:
        body: dict[str, Any] = {"token": token}
        if machine_id is not None:
            body["machine_id"] = machine_id
        if now_unix is not None:
            body["now_unix"] = now_unix
        return self._req("POST", "/api/license/verify", json_body=body, bearer_key="")

    def onboarding(
        self,
        *,
        api_key: str | None = None,
        name: str | None = None,
        goal: str | None = None,
    ) -> tuple[int, Any]:
        body: dict[str, Any] = {}
        if name is not None:
            body["name"] = name
        if goal is not None:
            body["goal"] = goal
        return self._req("POST", "/api/onboarding", json_body=body, bearer_key=api_key)

    def get_agent_tools(self, api_key: str | None = None) -> tuple[int, Any]:
        return self._req("GET", "/agent/tools.json", bearer_key=api_key)

    def get_app(self, path: str = "/app/", api_key: str | None = None) -> tuple[int, Any]:
        norm = path if path.startswith("/") else f"/{path}"
        return self._req("GET", norm, bearer_key=api_key)


class SaasProcess:
    """Context manager launching ``node saas/server.mjs`` on an ephemeral non-zero port."""

    def __init__(
        self,
        node_exe: Path | None,
        server_mjs: Path | None,
        isolated_env: IsolatedEnv,
        *,
        runtime_origin: str = "http://127.0.0.1:3847",
        env_overrides: dict[str, str | None] | None = None,
        startup_timeout: float = 10.0,
    ) -> None:
        if node_exe is None or not Path(node_exe).is_file():
            raise SkipPendingImpl("node binary not found")
        if server_mjs is None or not Path(server_mjs).is_file():
            raise SkipPendingImpl("saas/server.mjs not found")
        self.node_exe = Path(node_exe)
        self.server_mjs = Path(server_mjs)
        self.isolated_env = isolated_env
        self.runtime_origin = runtime_origin
        self.env_overrides = env_overrides
        self.startup_timeout = startup_timeout
        self.port: int = 0
        self.base_url: str = ""
        self.client: SaasClient | None = None
        self.proc: subprocess.Popen[bytes] | None = None
        self._out_q: queue.Queue[str | None] = queue.Queue()
        self._err_q: queue.Queue[str | None] = queue.Queue()
        self._out_lines: list[str] = []
        self._err_lines: list[str] = []
        self._threads: list[threading.Thread] = []
        self._closed = False

    def start(self) -> SaasProcess:
        self.port = pick_free_port("127.0.0.1")
        self.base_url = f"http://127.0.0.1:{self.port}"
        overrides: dict[str, str | None] = {
            "PORT": str(self.port),
            "AETHER_RUNTIME_ORIGIN": self.runtime_origin,
        }
        if self.env_overrides:
            overrides.update(self.env_overrides)
        env = self.isolated_env.build_env(overrides)

        self.proc = subprocess.Popen(
            [str(self.node_exe), str(self.server_mjs)],
            cwd=str(self.server_mjs.parent),
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            bufsize=0,
        )
        assert self.proc.stdout is not None and self.proc.stderr is not None
        t_out = threading.Thread(
            target=self._drain,
            args=(self.proc.stdout, self._out_lines),
            daemon=True,
        )
        t_err = threading.Thread(
            target=self._drain,
            args=(self.proc.stderr, self._err_lines),
            daemon=True,
        )
        t_out.start()
        t_err.start()
        self._threads = [t_out, t_err]

        self.client = SaasClient(self.base_url)
        deadline = time.monotonic() + self.startup_timeout
        last_err: Exception | None = None
        while time.monotonic() < deadline:
            rc = self.proc.poll()
            if rc is not None:
                self.close()
                raise RuntimeError(
                    f"saas/server.mjs exited early with code {rc}\nSTDOUT:\n{self.stdout_text()}\nSTDERR:\n{self.stderr_text()}"
                )
            try:
                status, body = self.client.health()
                if status == 200 and isinstance(body, dict) and body.get("ok"):
                    return self
            except Exception as exc:
                last_err = exc
            time.sleep(0.05)

        self.close()
        raise TimeoutError(
            f"Timed out waiting for saas/server.mjs at {self.base_url}/health ({last_err})\nSTDERR:\n{self.stderr_text()}"
        )

    @staticmethod
    def _drain(stream: IO[bytes], dest: list[str]) -> None:
        try:
            while True:
                line = stream.readline()
                if not line:
                    break
                dest.append(line.decode("utf-8", errors="replace").rstrip("\r\n"))
        except Exception:
            pass

    def stdout_text(self) -> str:
        return "\n".join(self._out_lines)

    def stderr_text(self) -> str:
        return "\n".join(self._err_lines)

    def close(self) -> None:
        if self._closed:
            return
        self._closed = True
        if self.proc is not None and self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=3.0)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait(timeout=2.0)
        for t in self._threads:
            if t.is_alive():
                t.join(timeout=1.0)

    def __enter__(self) -> SaasProcess:
        return self.start()

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.close()


class _GuardedBinaryProcess:
    """Lifecycle wrapper for M4 binaries (``aether-studio.exe``, ``aether-player.exe``)."""

    binary_label: str = "binary"

    def __init__(
        self,
        exe_path: Path | None,
        isolated_env: IsolatedEnv,
        *,
        args: Sequence[str] = (),
        env_overrides: dict[str, str | None] | None = None,
        timeout: float = 30.0,
    ) -> None:
        if exe_path is None or not Path(exe_path).is_file():
            raise SkipPendingImpl(f"{self.binary_label} not built yet")
        self.exe_path = Path(exe_path)
        self.isolated_env = isolated_env
        self.args = list(args)
        self.env_overrides = env_overrides
        self.timeout = timeout
        self.proc: subprocess.Popen[bytes] | None = None
        self._out_lines: list[str] = []
        self._err_lines: list[str] = []
        self._threads: list[threading.Thread] = []
        self._closed = False

    def start(self) -> _GuardedBinaryProcess:
        env = self.isolated_env.build_env(self.env_overrides)
        self.proc = subprocess.Popen(
            [str(self.exe_path), *self.args],
            cwd=str(self.isolated_env.work),
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            bufsize=0,
        )
        assert self.proc.stdout is not None and self.proc.stderr is not None
        t_out = threading.Thread(target=SaasProcess._drain, args=(self.proc.stdout, self._out_lines), daemon=True)
        t_err = threading.Thread(target=SaasProcess._drain, args=(self.proc.stderr, self._err_lines), daemon=True)
        t_out.start()
        t_err.start()
        self._threads = [t_out, t_err]
        return self

    def wait(self, timeout: float | None = None) -> tuple[int, str, str]:
        auto_started = self.proc is None
        if auto_started:
            self.start()
        try:
            assert self.proc is not None
            rc = self.proc.wait(timeout=timeout if timeout is not None else self.timeout)
            for t in self._threads:
                t.join(timeout=1.0)
            return rc, self.stdout_text(), self.stderr_text()
        finally:
            if auto_started:
                self.close()

    def stdout_text(self) -> str:
        return "\n".join(self._out_lines)

    def stderr_text(self) -> str:
        return "\n".join(self._err_lines)

    def close(self) -> None:
        if self._closed:
            return
        self._closed = True
        if self.proc is not None and self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=3.0)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait(timeout=2.0)
        for t in self._threads:
            if t.is_alive():
                t.join(timeout=1.0)

    def __enter__(self) -> _GuardedBinaryProcess:
        return self.start()

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.close()


class StudioProcess(_GuardedBinaryProcess):
    """Process wrapper for ``aether-studio.exe``."""

    binary_label = "aether-studio.exe"


class PlayerProcess(_GuardedBinaryProcess):
    """Process wrapper for ``aether-player.exe``."""

    binary_label = "aether-player.exe"


class WebSocketError(RuntimeError):
    """Protocol or handshake error in ``WebSocketClient``."""

    def __init__(self, message: str, *, status: int | None = None, headers: dict[str, str] | None = None) -> None:
        super().__init__(message)
        self.status = status
        self.headers = headers or {}


class WebSocketClosedError(EOFError):
    """Raised when the peer closes the WebSocket connection."""

    def __init__(self, code: int = 1000, reason: str = "") -> None:
        super().__init__(f"WebSocket closed (code={code}, reason={reason!r})")
        self.code = code
        self.reason = reason


_WS_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"


class WebSocketClient:
    """Pure Python 3.12 stdlib RFC 6455 WebSocket client (text/binary/ping/pong/close)."""

    def __init__(
        self,
        url: str,
        *,
        timeout: float = 30.0,
        headers: dict[str, str] | None = None,
        auto_pong: bool = True,
    ) -> None:
        self.url = url
        self.timeout = timeout
        self.extra_headers = dict(headers or {})
        self.auto_pong = auto_pong
        self._sock: socket.socket | None = None
        self._rx_buf = bytearray()
        self._closed = False
        self._close_sent = False
        self.response_headers: dict[str, str] = {}

    def connect(self) -> WebSocketClient:
        if self._sock is not None:
            return self
        parsed = urllib.parse.urlsplit(self.url)
        scheme = parsed.scheme.lower()
        if scheme in ("http", "ws"):
            use_tls = False
            default_port = 80
        elif scheme in ("https", "wss"):
            use_tls = True
            default_port = 443
        else:
            raise ValueError(f"Unsupported WebSocket scheme in URL '{self.url}'")

        host = parsed.hostname
        if not host:
            raise ValueError(f"Missing host in WebSocket URL '{self.url}'")
        port = parsed.port or default_port
        path = parsed.path or "/"
        if parsed.query:
            path = f"{path}?{parsed.query}"

        raw_sock = socket.create_connection((host, port), timeout=self.timeout)
        raw_sock.settimeout(self.timeout)
        if use_tls:
            ctx = ssl.create_default_context()
            sock: socket.socket = ctx.wrap_socket(raw_sock, server_hostname=host)
        else:
            sock = raw_sock

        ws_key = base64.b64encode(os.urandom(16)).decode("ascii")
        expected_accept = base64.b64encode(
            hashlib.sha1((ws_key + _WS_GUID).encode("ascii")).digest()
        ).decode("ascii")

        host_hdr = f"{host}:{port}" if parsed.port else host
        req_lines = [
            f"GET {path} HTTP/1.1",
            f"Host: {host_hdr}",
            "Upgrade: websocket",
            "Connection: Upgrade",
            f"Sec-WebSocket-Key: {ws_key}",
            "Sec-WebSocket-Version: 13",
        ]
        for k, v in self.extra_headers.items():
            req_lines.append(f"{k}: {v}")
        req_lines.extend(["", ""])

        try:
            sock.sendall("\r\n".join(req_lines).encode("ascii"))
            buf = bytearray()
            while b"\r\n\r\n" not in buf:
                chunk = sock.recv(4096)
                if not chunk:
                    raise WebSocketError("EOF during WebSocket HTTP upgrade handshake")
                buf.extend(chunk)
                if len(buf) > 65536:
                    raise WebSocketError("WebSocket HTTP upgrade response headers too large")

            header_bytes, remainder = bytes(buf).split(b"\r\n\r\n", 1)
            lines = header_bytes.decode("latin-1", errors="replace").split("\r\n")
            status_line = lines[0] if lines else ""
            parts = status_line.split(" ", 2)
            if len(parts) < 2 or not parts[1].isdigit():
                raise WebSocketError(f"Malformed WebSocket status line: {status_line!r}")
            status_code = int(parts[1])
            resp_headers: dict[str, str] = {}
            for line in lines[1:]:
                if ":" in line:
                    hk, hv = line.split(":", 1)
                    resp_headers[hk.strip().lower()] = hv.strip()

            if status_code != 101:
                raise WebSocketError(
                    f"WebSocket upgrade rejected with HTTP {status_code}: {status_line}",
                    status=status_code,
                    headers=resp_headers,
                )

            if resp_headers.get("upgrade", "").lower() != "websocket":
                raise WebSocketError(f"Invalid Upgrade header: {resp_headers.get('upgrade')!r}", status=101, headers=resp_headers)
            conn_tokens = {tok.strip().lower() for tok in resp_headers.get("connection", "").split(",")}
            if "upgrade" not in conn_tokens:
                raise WebSocketError(f"Invalid Connection header: {resp_headers.get('connection')!r}", status=101, headers=resp_headers)
            if resp_headers.get("sec-websocket-accept") != expected_accept:
                raise WebSocketError(
                    f"Sec-WebSocket-Accept mismatch: expected {expected_accept!r}, got {resp_headers.get('sec-websocket-accept')!r}",
                    status=101,
                    headers=resp_headers,
                )

            self._sock = sock
            self._rx_buf = bytearray(remainder)
            self._closed = False
            self._close_sent = False
            self.response_headers = resp_headers
            return self
        except Exception:
            try:
                sock.close()
            except OSError:
                pass
            raise

    def _require_sock(self) -> socket.socket:
        if self._sock is None or self._closed:
            raise WebSocketClosedError(1006, "WebSocket is not connected")
        return self._sock

    def _recv_exact(self, n: int, timeout: float | None = None) -> bytes:
        sock = self._require_sock()
        sock.settimeout(timeout if timeout is not None else self.timeout)
        while len(self._rx_buf) < n:
            chunk = sock.recv(max(4096, n - len(self._rx_buf)))
            if not chunk:
                raise WebSocketClosedError(1006, "Unexpected EOF on WebSocket")
            self._rx_buf.extend(chunk)
        out = bytes(self._rx_buf[:n])
        del self._rx_buf[:n]
        return out

    def _send_frame(self, opcode: int, payload: bytes, *, fin: bool = True) -> None:
        sock = self._require_sock()
        b1 = (0x80 if fin else 0x00) | (opcode & 0x0F)
        length = len(payload)
        if length < 126:
            hdr = struct.pack("!BB", b1, 0x80 | length)
        elif length <= 0xFFFF:
            hdr = struct.pack("!BBH", b1, 0x80 | 126, length)
        else:
            hdr = struct.pack("!BBQ", b1, 0x80 | 127, length)

        mask = os.urandom(4)
        masked = bytes(b ^ mask[i & 3] for i, b in enumerate(payload))
        sock.sendall(hdr + mask + masked)

    def send_text(self, text: str) -> None:
        self._send_frame(0x1, text.encode("utf-8"))

    def send_binary(self, data: bytes) -> None:
        self._send_frame(0x2, bytes(data))

    def send_json(self, obj: Any) -> None:
        self.send_text(json.dumps(obj))

    def ping(self, payload: bytes = b"") -> None:
        self._send_frame(0x9, bytes(payload[:125]))

    def pong(self, payload: bytes = b"") -> None:
        self._send_frame(0xA, bytes(payload[:125]))

    _VALID_OPCODES = frozenset({0x0, 0x1, 0x2, 0x8, 0x9, 0xA})

    def _read_single_frame(self, timeout: float | None = None) -> tuple[bool, int, bytes]:
        b1, b2 = self._recv_exact(2, timeout=timeout)
        fin = bool(b1 & 0x80)
        opcode = b1 & 0x0F
        if opcode not in self._VALID_OPCODES:
            raise WebSocketError(f"Received WebSocket frame with reserved opcode {opcode:#x}")
        if opcode >= 0x8 and not fin:
            raise WebSocketError(f"Received fragmented WebSocket control frame (opcode={opcode:#x})")
        masked = bool(b2 & 0x80)
        length = b2 & 0x7F
        if opcode >= 0x8 and length > 125:
            raise WebSocketError(
                f"Received oversized WebSocket control frame (opcode={opcode:#x}, length_code={length})"
            )
        if length == 126:
            (length,) = struct.unpack("!H", self._recv_exact(2, timeout=timeout))
        elif length == 127:
            (length,) = struct.unpack("!Q", self._recv_exact(8, timeout=timeout))
        if opcode >= 0x8 and length > 125:
            raise WebSocketError(f"Received oversized WebSocket control frame (opcode={opcode:#x}, length={length})")
        mask_key = self._recv_exact(4, timeout=timeout) if masked else b""
        payload = self._recv_exact(length, timeout=timeout) if length > 0 else b""
        if masked and length > 0:
            payload = bytes(b ^ mask_key[i & 3] for i, b in enumerate(payload))
        return fin, opcode, payload

    def recv_frame(self, timeout: float | None = None) -> tuple[int, bytes]:
        """Read next logical WebSocket frame ``(opcode, payload)``, reassembling fragments."""
        frag_opcode: int | None = None
        frag_buf = bytearray()
        while True:
            fin, opcode, payload = self._read_single_frame(timeout=timeout)
            if opcode not in self._VALID_OPCODES:
                raise WebSocketError(f"Received WebSocket frame with reserved opcode {opcode:#x}")
            if opcode >= 0x8:
                if not fin:
                    raise WebSocketError(f"Received fragmented WebSocket control frame (opcode={opcode:#x})")
                if len(payload) > 125:
                    raise WebSocketError(
                        f"Received oversized WebSocket control frame (opcode={opcode:#x}, length={len(payload)})"
                    )
                if opcode == 0x9:
                    if self.auto_pong and not self._closed:
                        try:
                            self.pong(payload)
                        except OSError:
                            pass
                    if frag_opcode is None:
                        return opcode, payload
                    continue
                if opcode == 0x8:
                    code = struct.unpack("!H", payload[:2])[0] if len(payload) >= 2 else 1005
                    reason = payload[2:].decode("utf-8", errors="replace") if len(payload) > 2 else ""
                    if not self._close_sent and self._sock is not None:
                        try:
                            self._close_sent = True
                            self._send_frame(0x8, struct.pack("!H", 1000))
                        except OSError:
                            pass
                    self._shutdown_socket()
                    return 0x8, struct.pack("!H", code) + reason.encode("utf-8")
                if frag_opcode is None:
                    return opcode, payload
                continue

            if opcode == 0x0:
                if frag_opcode is None:
                    raise WebSocketError("Received continuation frame without initial fragment")
                frag_buf.extend(payload)
                if fin:
                    return frag_opcode, bytes(frag_buf)
            else:
                if frag_opcode is not None:
                    raise WebSocketError("Received new data frame while fragmented message incomplete")
                if fin:
                    return opcode, payload
                frag_opcode = opcode
                frag_buf.extend(payload)

    def recv(self, timeout: float | None = None) -> str | bytes:
        """Receive next data message (``str`` for text, ``bytes`` for binary); skips ping/pong."""
        while True:
            opcode, payload = self.recv_frame(timeout=timeout)
            if opcode == 0x1:
                try:
                    return payload.decode("utf-8")
                except UnicodeDecodeError as exc:
                    raise WebSocketError(f"Invalid UTF-8 in text WebSocket frame: {exc}") from exc
            if opcode == 0x2:
                return payload
            if opcode == 0x8:
                code = struct.unpack("!H", payload[:2])[0] if len(payload) >= 2 else 1000
                reason = payload[2:].decode("utf-8", errors="replace") if len(payload) > 2 else ""
                raise WebSocketClosedError(code, reason)
            # opcode 0x9 / 0xA (ping/pong): continue waiting for next data frame

    def recv_text(self, timeout: float | None = None) -> str:
        msg = self.recv(timeout=timeout)
        if not isinstance(msg, str):
            raise WebSocketError(f"Expected text WebSocket frame, got binary ({len(msg)} bytes)")
        return msg

    def recv_bytes(self, timeout: float | None = None) -> bytes:
        msg = self.recv(timeout=timeout)
        if not isinstance(msg, bytes):
            raise WebSocketError(f"Expected binary WebSocket frame, got text ({len(msg)} chars)")
        return msg

    def recv_json(self, timeout: float | None = None) -> Any:
        return json.loads(self.recv_text(timeout=timeout))

    def _shutdown_socket(self) -> None:
        self._closed = True
        if self._sock is not None:
            try:
                self._sock.close()
            except OSError:
                pass
            self._sock = None

    def close(self, code: int = 1000, reason: str = "") -> None:
        if self._closed:
            return
        if self._sock is not None and not self._close_sent:
            self._close_sent = True
            try:
                payload = struct.pack("!H", code) + reason.encode("utf-8")[:123]
                self._send_frame(0x8, payload)
            except OSError:
                pass
        self._shutdown_socket()

    def __enter__(self) -> WebSocketClient:
        return self.connect()

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.close()


@dataclass(frozen=True)
class CookResult:
    """Structured result from an ``aether-cook`` CLI invocation."""

    returncode: int
    stdout: str
    stderr: str
    duration_ms: float
    cmd: list[str]

    def stdout_json(self) -> Any:
        return json.loads(self.stdout)


class CookProcess(_GuardedBinaryProcess):
    """CLI process wrapper for ``aether-cook.exe`` with timeout and structured stdout/stderr capture."""

    binary_label = "aether-cook.exe"

    def __init__(
        self,
        exe_path: Path | None,
        isolated_env: IsolatedEnv,
        *,
        args: Sequence[str] = (),
        env_overrides: dict[str, str | None] | None = None,
        timeout: float = 60.0,
    ) -> None:
        super().__init__(
            exe_path,
            isolated_env,
            args=args,
            env_overrides=env_overrides,
            timeout=timeout,
        )

    def run(
        self,
        args: Sequence[str] | None = None,
        *,
        timeout: float | None = None,
        env_overrides: dict[str, str | None] | None = None,
        check: bool = False,
    ) -> CookResult:
        """Execute ``aether-cook.exe`` synchronously and return a ``CookResult``."""
        run_args = list(args) if args is not None else list(self.args)
        merged_overrides = dict(self.env_overrides or {})
        if env_overrides:
            merged_overrides.update(env_overrides)
        env = self.isolated_env.build_env(merged_overrides or None)
        cmd = [str(self.exe_path), *run_args]
        eff_timeout = timeout if timeout is not None else self.timeout
        t0 = time.perf_counter()
        proc = subprocess.run(
            cmd,
            cwd=str(self.isolated_env.work),
            env=env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=eff_timeout,
            check=False,
        )
        dur_ms = (time.perf_counter() - t0) * 1000.0
        res = CookResult(
            returncode=proc.returncode,
            stdout=proc.stdout,
            stderr=proc.stderr,
            duration_ms=dur_ms,
            cmd=cmd,
        )
        if check and proc.returncode != 0:
            raise RuntimeError(
                f"aether-cook exited with code {proc.returncode}\nCMD: {cmd}\nSTDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"
            )
        return res
