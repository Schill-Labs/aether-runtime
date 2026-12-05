"""Headless `aether-host` process lifecycle and HTTP/MCP client helpers (stdlib only)."""

from __future__ import annotations

import json
import os
import queue
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

_NO_PROXY = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def repo_root() -> Path:
    """Return the worktree root containing `bench/b2p`."""
    return Path(__file__).resolve().parents[2]


def resolve_host_binary(explicit: str | Path | None = None) -> Path:
    """Locate compiled `aether-host` executable without hardcoding user paths."""
    candidates: list[Path] = []
    if explicit:
        candidates.append(Path(explicit))
    env_bin = os.environ.get("AETHER_HOST_BIN")
    if env_bin:
        candidates.append(Path(env_bin))
    root = repo_root()
    exe = "aether-host.exe" if os.name == "nt" else "aether-host"
    env_target = os.environ.get("CARGO_TARGET_DIR")
    if env_target:
        candidates.append(Path(env_target) / "debug" / exe)
        candidates.append(Path(env_target) / "release" / exe)
    candidates.extend(
        [
            root / "target" / "debug" / exe,
            root / "target" / "release" / exe,
        ]
    )
    for cand in candidates:
        if cand.is_file():
            return cand
    searched = ", ".join(str(c.name) for c in candidates[:4])
    raise FileNotFoundError(
        f"aether-host binary not found (searched: {searched}). "
        "Build it with: cargo build -p aether-host --bin aether-host -j 4"
    )


def http_json(
    method: str,
    url: str,
    body: dict[str, Any] | None = None,
    timeout: float = 15.0,
) -> tuple[int, Any]:
    """Perform an HTTP JSON request bypassing OS proxy settings."""
    data = json.dumps(body).encode("utf-8") if body is not None else None
    headers = {"Accept": "application/json"}
    if data is not None:
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with _NO_PROXY.open(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8", errors="replace")
            try:
                return int(resp.status), json.loads(raw) if raw.strip() else {}
            except json.JSONDecodeError:
                return int(resp.status), raw
    except urllib.error.HTTPError as exc:
        raw = exc.read().decode("utf-8", errors="replace")
        try:
            return int(exc.code), json.loads(raw) if raw.strip() else {}
        except json.JSONDecodeError:
            return int(exc.code), raw
    except (urllib.error.URLError, OSError, TimeoutError) as exc:
        return 0, str(exc)


class AetherHostProcess:
    """Manages a single headless `aether-host --agent-http 127.0.0.1:0` process."""

    def __init__(
        self,
        host_bin: Path,
        cwd: Path,
        width: int = 640,
        height: int = 360,
        stdout_log: Path | None = None,
        stderr_log: Path | None = None,
        defer_log_write: bool = False,
        startup_timeout_s: float = 30.0,
    ) -> None:
        self.host_bin = Path(host_bin)
        self.cwd = Path(cwd)
        self.width = int(width)
        self.height = int(height)
        self.stdout_log = stdout_log
        self.stderr_log = stderr_log
        self.defer_log_write = bool(defer_log_write)
        self.startup_timeout_s = startup_timeout_s

        self.proc: subprocess.Popen[str] | None = None
        self.base_url: str = ""
        self.startup_info: dict[str, Any] = {}
        self.stdout_lines: list[str] = []
        self.stderr_lines: list[str] = []
        self._startup_q: queue.Queue[dict[str, Any] | Exception] = queue.Queue()
        self._lock = threading.Lock()
        self._threads: list[threading.Thread] = []

    def start(self) -> str:
        self.cwd.mkdir(parents=True, exist_ok=True)
        env = os.environ.copy()
        env["AETHER_AUDIO_HEADLESS"] = "1"
        env["AETHER_PROJECT_ROOT"] = str(repo_root())
        cmd = [
            str(self.host_bin),
            "--agent-http",
            "127.0.0.1:0",
            "--width",
            str(self.width),
            "--height",
            str(self.height),
            "--no-taa",
        ]
        self.proc = subprocess.Popen(
            cmd,
            cwd=str(self.cwd),
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            errors="replace",
            bufsize=1,
        )

        def _drain_stdout() -> None:
            assert self.proc is not None and self.proc.stdout is not None
            fh = (
                self.stdout_log.open("w", encoding="utf-8")
                if (self.stdout_log and not self.defer_log_write)
                else None
            )
            announced = False
            try:
                for line in self.proc.stdout:
                    stripped = line.rstrip("\r\n")
                    with self._lock:
                        self.stdout_lines.append(stripped)
                    if fh is not None:
                        fh.write(stripped + "\n")
                        fh.flush()
                    if not announced and stripped.startswith("{"):
                        try:
                            obj = json.loads(stripped)
                            if isinstance(obj, dict) and "listening" in obj:
                                announced = True
                                self._startup_q.put(obj)
                        except json.JSONDecodeError:
                            pass
            finally:
                if fh is not None:
                    fh.close()
                if not announced:
                    self._startup_q.put(
                        RuntimeError("aether-host exited before announcing HTTP listening address")
                    )

        def _drain_stderr() -> None:
            assert self.proc is not None and self.proc.stderr is not None
            fh = (
                self.stderr_log.open("w", encoding="utf-8")
                if (self.stderr_log and not self.defer_log_write)
                else None
            )
            try:
                for line in self.proc.stderr:
                    stripped = line.rstrip("\r\n")
                    with self._lock:
                        self.stderr_lines.append(stripped)
                    if fh is not None:
                        fh.write(stripped + "\n")
                        fh.flush()
            finally:
                if fh is not None:
                    fh.close()

        t_out = threading.Thread(target=_drain_stdout, daemon=True)
        t_err = threading.Thread(target=_drain_stderr, daemon=True)
        t_out.start()
        t_err.start()
        self._threads = [t_out, t_err]

        try:
            item = self._startup_q.get(timeout=self.startup_timeout_s)
        except queue.Empty as exc:
            self.stop()
            raise TimeoutError(
                f"aether-host did not start within {self.startup_timeout_s:.1f}s"
            ) from exc

        if isinstance(item, Exception):
            stderr_tail = "\n".join(self.stderr_lines[-20:])
            self.stop()
            raise RuntimeError(f"{item}; stderr:\n{stderr_tail}") from item

        self.startup_info = item
        self.base_url = f"http://{item['listening']}"
        return self.base_url

    def call_tool(
        self, tool: str, args: dict[str, Any] | None = None, timeout: float = 30.0
    ) -> dict[str, Any]:
        """Call a tool on `POST /aether/call` and return `{ok, result|error, http_status}`."""
        status, payload = http_json(
            "POST",
            f"{self.base_url}/aether/call",
            {"tool": tool, "args": args or {}},
            timeout=timeout,
        )
        if isinstance(payload, dict):
            out = dict(payload)
            out["http_status"] = status
            return out
        return {"ok": False, "error": str(payload), "http_status": status}

    def get_tools(self, timeout: float = 15.0) -> dict[str, Any]:
        status, payload = http_json("GET", f"{self.base_url}/agent/tools.json", timeout=timeout)
        if status == 200 and isinstance(payload, dict):
            return payload
        raise RuntimeError(f"GET /agent/tools.json failed ({status}): {payload}")

    def health(self, timeout: float = 10.0) -> dict[str, Any]:
        status, payload = http_json("GET", f"{self.base_url}/health", timeout=timeout)
        if status == 200 and isinstance(payload, dict):
            return payload
        raise RuntimeError(f"GET /health failed ({status}): {payload}")

    def stop(self) -> None:
        if self.proc is None:
            return
        if self.proc.poll() is None and self.base_url:
            try:
                http_json("POST", f"{self.base_url}/aether/call", {"tool": "shutdown", "args": {}}, timeout=3.0)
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
        for t in self._threads:
            t.join(timeout=1.0)
        for stream in (self.proc.stdout, self.proc.stderr):
            if stream is not None:
                try:
                    stream.close()
                except Exception:
                    pass
        self.proc = None

    def flush_logs(self, *, redact_listening: bool = True, root: Path | None = None) -> None:
        """Write buffered stdout/stderr logs to disk after host exit, redacting host port."""
        import re

        with self._lock:
            out_text = "\n".join(self.stdout_lines) + ("\n" if self.stdout_lines else "")
            err_text = "\n".join(self.stderr_lines) + ("\n" if self.stderr_lines else "")
        if redact_listening:
            out_text = re.sub(
                r'("listening"\s*:\s*")127\.0\.0\.1:\d+(")',
                r"\g<1>127.0.0.1:<REDACTED>\g<2>",
                out_text,
            )
        if self.stdout_log is not None:
            self.stdout_log.parent.mkdir(parents=True, exist_ok=True)
            self.stdout_log.write_text(sanitize_text_for_repo(out_text, root), encoding="utf-8")
        if self.stderr_log is not None:
            self.stderr_log.parent.mkdir(parents=True, exist_ok=True)
            self.stderr_log.write_text(sanitize_text_for_repo(err_text, root), encoding="utf-8")

    def __enter__(self) -> "AetherHostProcess":
        self.start()
        return self

    def __exit__(self, *_: Any) -> None:
        self.stop()


def sanitize_text_for_repo(text: str, root: Path | None = None) -> str:
    """Replace absolute repo/home paths (including JSON-escaped and case variants) so no user paths leak."""
    import re

    r = root or repo_root()
    out = text
    pairs = [
        (str(r), "<REPO>"),
        (str(Path.home()), "<HOME>"),
    ]
    for base, token in pairs:
        if not base:
            continue
        variants = {
            base,
            base.replace("\\", "/"),
            base.replace("\\", "\\\\"),
        }
        for v in sorted(variants, key=len, reverse=True):
            out = re.sub(re.escape(v), lambda _m, tok=token: tok, out, flags=re.IGNORECASE)
    return out


def sanitize_obj_for_repo(obj: Any, root: Path | None = None) -> Any:
    """Recursively sanitize string values inside JSON-like structures."""
    if isinstance(obj, str):
        return sanitize_text_for_repo(obj, root)
    if isinstance(obj, list):
        return [sanitize_obj_for_repo(x, root) for x in obj]
    if isinstance(obj, dict):
        return {str(k): sanitize_obj_for_repo(v, root) for k, v in obj.items()}
    return obj
