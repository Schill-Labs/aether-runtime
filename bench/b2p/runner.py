"""Brief to Playable (B2P) headless benchmark runner.

Starts `aether-host` headless behind `RecordingHttpProxy`, hands a pluggable
CLI driver the designer brief, allowlisted tool catalog, and budget over HTTP
or MCP stdio (keeping acceptance specs and upstream host address hidden),
verifies SHA-256 hashes of the host binary, harness files, and specs before
and after the run, snapshots the authoritative live scene, and invokes the
independent checker in a brand-new `aether-host` process.
"""

from __future__ import annotations

import argparse
import json
import os
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
import uuid
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

from .checker import check_evidence_dir, sha256_file
from .host_client import AetherHostProcess, repo_root, resolve_host_binary, sanitize_text_for_repo
from .proxy import RecordingHttpProxy


def resolve_brief(brief_arg: str, root: Path) -> tuple[Path, Path, dict[str, Any]]:
    briefs_dir = root / "bench" / "b2p" / "briefs"
    cand = Path(brief_arg)
    if cand.is_file() and cand.suffix == ".json":
        spec_path = cand
    else:
        spec_path = briefs_dir / f"{brief_arg}.spec.json"
    if not spec_path.is_file():
        available = sorted(p.stem.replace(".spec", "") for p in briefs_dir.glob("*.spec.json"))
        raise FileNotFoundError(f"Brief spec not found: {brief_arg} (available: {', '.join(available)})")
    spec = json.loads(spec_path.read_text(encoding="utf-8"))
    md_path = root / spec["brief_markdown"]
    if not md_path.is_file():
        raise FileNotFoundError(f"Brief markdown not found: {md_path}")
    return spec_path, md_path, spec


def _parse_driver_metrics(run_dir: Path, stdout_text: str) -> tuple[dict[str, Any] | None, dict[str, Any] | None]:
    tokens: dict[str, Any] | None = None
    stats: dict[str, Any] | None = None
    metrics_file = run_dir / "driver_metrics.json"
    if metrics_file.is_file():
        try:
            obj = json.loads(metrics_file.read_text(encoding="utf-8"))
            if isinstance(obj, dict):
                if isinstance(obj.get("tokens"), dict):
                    tokens = {
                        k: v
                        for k, v in obj["tokens"].items()
                        if k in ("input", "output", "total", "cached", "coder_input", "coder_output", "vision_input", "vision_output")
                        and isinstance(v, (int, float))
                    }
                if isinstance(obj.get("stats"), dict):
                    stats = obj["stats"]
        except Exception:
            pass
    if tokens is None:
        for line in stdout_text.splitlines():
            s = line.strip()
            if s.startswith("{") and "b2p_tokens" in s:
                try:
                    obj = json.loads(s)
                    if isinstance(obj.get("b2p_tokens"), dict):
                        tokens = {
                            k: v
                            for k, v in obj["b2p_tokens"].items()
                            if k in ("input", "output", "total", "cached", "coder_input", "coder_output", "vision_input", "vision_output")
                            and isinstance(v, (int, float))
                        }
                        break
                except Exception:
                    pass
    return tokens, stats


def _collect_integrity_targets(root: Path, host_bin: Path, active_spec: Path) -> dict[str, Path]:
    targets: dict[str, Path] = {"host_binary": host_bin}
    b2p_dir = root / "bench" / "b2p"
    for py_file in sorted(b2p_dir.glob("*.py")):
        targets[py_file.relative_to(root).as_posix()] = py_file
    for spec_file in sorted((b2p_dir / "briefs").glob("*.spec.json")):
        targets[spec_file.relative_to(root).as_posix()] = spec_file
    try:
        rel_spec = active_spec.resolve().relative_to(root.resolve()).as_posix()
    except Exception:
        rel_spec = f"active_spec:{active_spec.name}"
    targets[rel_spec] = active_spec
    return targets


def _hash_targets(targets: dict[str, Path]) -> dict[str, str]:
    out: dict[str, str] = {}
    for label, path in targets.items():
        out[label] = sha256_file(path) if path.is_file() else "MISSING"
    return out


def run_benchmark(
    *,
    brief: str,
    driver_name: str,
    driver_cmd: str,
    transport: str = "http",
    host_bin: Path | None = None,
    max_tool_calls: int | None = None,
    timeout_s: float | None = None,
    human_interventions: int = 0,
    evidence_dir: Path | None = None,
    date_tag: str | None = None,
) -> dict[str, Any]:
    root = repo_root()
    spec_path, md_path, spec = resolve_brief(brief, root)
    brief_id = str(spec["brief_id"])
    pre_spec_sha = sha256_file(spec_path)
    allowed_raw = spec.get("allowed_tools")
    allowed_tools = [str(t) for t in allowed_raw] if isinstance(allowed_raw, list) else None
    allowed_set = frozenset(t.strip().lower() for t in allowed_tools) if allowed_tools is not None else None

    budget = spec.get("budget", {})
    eff_max_calls = int(max_tool_calls if max_tool_calls is not None else budget.get("max_tool_calls", 200))
    eff_timeout_s = float(timeout_s if timeout_s is not None else budget.get("wall_clock_s", 180.0))

    date_str = date_tag or datetime.now(timezone.utc).strftime("%Y-%m-%d")
    if evidence_dir is None:
        evidence_dir = root / "evidence" / "agent" / "b2p" / f"{date_str}-{brief_id}-{driver_name}"
    evidence_dir = Path(evidence_dir)
    evidence_dir.mkdir(parents=True, exist_ok=True)

    resolved_bin = resolve_host_binary(host_bin)
    integrity_targets = _collect_integrity_targets(root, resolved_bin, spec_path)
    pre_hashes = _hash_targets(integrity_targets)

    trace_path = evidence_dir / "tool_trace.jsonl"
    authoritative_scene = evidence_dir / "scene.aether"
    pre_existing_result = evidence_dir / "result.json"
    if authoritative_scene.exists():
        authoritative_scene.unlink()
    if pre_existing_result.exists():
        pre_existing_result.unlink()

    disk_tamper_reason: str | None = None
    proxy_banned_calls: list[dict[str, Any]] = []
    driver_stdout = ""
    driver_stderr = ""
    driver_reported_tokens: dict[str, Any] | None = None
    driver_reported_stats: dict[str, Any] | None = None
    wall_clock_s = 0.0

    with tempfile.TemporaryDirectory(prefix="aether_b2p_run_") as tmp:
        run_dir = Path(tmp)
        driver_scene_out = run_dir / "driver_scene.aether"
        brief_copy = run_dir / md_path.name
        brief_copy.write_text(md_path.read_text(encoding="utf-8"), encoding="utf-8")

        host_cwd = run_dir / "driver_host"
        # defer_log_write=True keeps the upstream aether-host listening address off disk while the driver runs.
        with AetherHostProcess(
            resolved_bin,
            cwd=host_cwd,
            width=640,
            height=360,
            stdout_log=evidence_dir / "driver_host_stdout.log",
            stderr_log=evidence_dir / "driver_host_stderr.log",
            defer_log_write=True,
        ) as host:
            tools_payload = host.get_tools()
            if allowed_set is not None and isinstance(tools_payload.get("tools"), list):
                tools_payload = dict(tools_payload)
                tools_payload["tools"] = [
                    t
                    for t in tools_payload["tools"]
                    if isinstance(t, dict) and str(t.get("name", "")).strip().lower() in allowed_set
                ]
            tools_path = run_dir / "tools.json"
            tools_path.write_text(json.dumps(tools_payload, indent=2), encoding="utf-8")

            budget_obj = {
                "brief_id": brief_id,
                "max_tool_calls": eff_max_calls,
                "wall_clock_s": eff_timeout_s,
                "transport": transport,
                "allowed_tools": allowed_tools,
            }
            budget_path = run_dir / "budget.json"
            budget_path.write_text(json.dumps(budget_obj, indent=2), encoding="utf-8")

            proxy = RecordingHttpProxy(
                upstream_url=host.base_url,
                trace_path=trace_path,
                allowed_tools=allowed_tools,
                max_tool_calls=eff_max_calls,
                wall_clock_budget_s=eff_timeout_s,
            )
            proxy_url = proxy.start()
            eyes_tmp_rel = f"evidence/agent/eyes/b2p_tmp/run_{uuid.uuid4().hex[:12]}"
            try:
                mcp_proxy_script = root / "bench" / "b2p" / "mcp_proxy.py"
                mcp_proxy_cmd = f'"{sys.executable}" "{mcp_proxy_script}"'
                formatted_cmd = driver_cmd.format(
                    brief_path=str(brief_copy),
                    tools_path=str(tools_path),
                    host_url=proxy_url,
                    mcp_proxy_cmd=mcp_proxy_cmd,
                    scene_out_path=str(driver_scene_out),
                    budget_path=str(budget_path),
                    run_dir=str(run_dir),
                )
                env = os.environ.copy()
                # Note: AETHER_B2P_SPEC_PATH and AETHER_B2P_EVIDENCE_DIR are intentionally NOT exposed.
                env.pop("AETHER_B2P_SPEC_PATH", None)
                env.pop("AETHER_B2P_EVIDENCE_DIR", None)
                env.update(
                    {
                        "AETHER_B2P_BRIEF_ID": brief_id,
                        "AETHER_B2P_BRIEF_PATH": str(brief_copy),
                        "AETHER_B2P_TOOLS_PATH": str(tools_path),
                        "AETHER_B2P_HOST_URL": proxy_url,
                        "AETHER_B2P_MCP_PROXY_SCRIPT": str(mcp_proxy_script),
                        "AETHER_B2P_TRANSPORT": transport,
                        "AETHER_B2P_SCENE_OUT": str(driver_scene_out),
                        "AETHER_B2P_BUDGET_PATH": str(budget_path),
                        "AETHER_B2P_RUN_DIR": str(run_dir),
                        "AETHER_B2P_EYES_TMP_DIR": eyes_tmp_rel,
                        "PYTHONPATH": str(root) + (os.pathsep + env["PYTHONPATH"] if env.get("PYTHONPATH") else ""),
                    }
                )

                t0 = time.perf_counter()
                argv = [
                    tok[1:-1] if (len(tok) >= 2 and tok[0] == tok[-1] and tok[0] in ('"', "'")) else tok
                    for tok in shlex.split(formatted_cmd, posix=(os.name != "nt"))
                ]
                try:
                    proc = subprocess.run(
                        argv,
                        cwd=str(root),
                        env=env,
                        capture_output=True,
                        text=True,
                        encoding="utf-8",
                        errors="replace",
                        timeout=eff_timeout_s,
                    )
                    driver_stdout = proc.stdout or ""
                    driver_stderr = proc.stderr or ""
                except subprocess.TimeoutExpired as exc:
                    driver_stdout = (exc.stdout.decode("utf-8", errors="replace") if isinstance(exc.stdout, bytes) else (exc.stdout or ""))
                    driver_stderr = (
                        (exc.stderr.decode("utf-8", errors="replace") if isinstance(exc.stderr, bytes) else (exc.stderr or ""))
                        + f"\n[b2p-runner] driver timed out after {eff_timeout_s:.1f}s\n"
                    )
                wall_clock_s = time.perf_counter() - t0
                driver_reported_tokens, driver_reported_stats = _parse_driver_metrics(run_dir, driver_stdout)

                tamper_notes: list[str] = []
                if authoritative_scene.is_file():
                    tamper_notes.append("driver wrote directly to evidence_dir/scene.aether before runner snapshot")
                    authoritative_scene.unlink()
                pre_result = evidence_dir / "result.json"
                if pre_result.is_file():
                    tamper_notes.append("driver wrote directly to evidence_dir/result.json before checker ran")
                    pre_result.unlink()
                if tamper_notes:
                    disk_tamper_reason = "; ".join(tamper_notes)

                proxy.flush_trace()
                proxy_banned_calls = list(proxy.banned_calls)

                live_sg = host.call_tool("native_scene_graph", {"action": "inspect"})
                live_entities = 0
                if live_sg.get("ok") and isinstance(live_sg.get("result"), dict):
                    nodes = live_sg["result"].get("entities") or live_sg["result"].get("nodes") or []
                    if isinstance(nodes, list):
                        live_entities = sum(
                            1
                            for n in nodes
                            if isinstance(n, dict)
                            and "root" not in [str(t).lower() for t in (n.get("tags") or [])]
                            and str(n.get("name", "")) != "World"
                        )
                if live_entities > 0:
                    save_resp = host.call_tool("native_save_aether", {"path": str(authoritative_scene)})
                    if not save_resp.get("ok"):
                        driver_stderr += f"\n[b2p-runner] authoritative native_save_aether failed: {save_resp.get('error')}\n"
            finally:
                proxy.stop()
                run_eyes_tmp = root / eyes_tmp_rel
                if run_eyes_tmp.exists():
                    shutil.rmtree(run_eyes_tmp, ignore_errors=True)
                try:
                    run_eyes_tmp.parent.rmdir()
                except OSError:
                    pass
        # Flush driver host logs AFTER host exit, with upstream port redacted.
        host.flush_logs(redact_listening=True, root=root)

    post_hashes = _hash_targets(integrity_targets)
    tampered_files = [k for k, pre in pre_hashes.items() if post_hashes.get(k) != pre]

    (evidence_dir / "driver_stdout.log").write_text(sanitize_text_for_repo(driver_stdout, root), encoding="utf-8")
    (evidence_dir / "driver_stderr.log").write_text(sanitize_text_for_repo(driver_stderr, root), encoding="utf-8")

    cmd_str = (
        f"python -m bench.b2p.runner --brief {brief_id} --driver-name {driver_name} "
        f"--transport {transport} --driver-cmd \"{driver_cmd}\""
    )

    result = check_evidence_dir(
        spec_path,
        evidence_dir,
        host_bin=resolved_bin,
        expected_spec_sha256=pre_spec_sha,
        human_interventions=human_interventions,
        disk_tamper_reason=disk_tamper_reason,
        extra_banned_calls=proxy_banned_calls,
        tampered_files=tampered_files,
        integrity_hashes={
            "host_binary": pre_hashes.get("host_binary", ""),
            "checker_py": pre_hashes.get("bench/b2p/checker.py", ""),
            "runner_py": pre_hashes.get("bench/b2p/runner.py", ""),
            "proxy_py": pre_hashes.get("bench/b2p/proxy.py", ""),
            "active_spec": pre_spec_sha,
        },
        driver_name=driver_name,
        transport=transport,
        wall_clock_s=wall_clock_s,
        driver_reported_tokens=driver_reported_tokens,
        driver_reported_stats=driver_reported_stats,
        command_str=cmd_str,
    )

    return result


def main() -> int:
    parser = argparse.ArgumentParser(description="Aether Brief-to-Playable (Pillar B) benchmark runner")
    parser.add_argument("--brief", required=True, help="Brief id (e.g. 01_three_keys_room) or path to .spec.json")
    parser.add_argument("--driver-name", required=True, help="Short driver identifier for evidence directory")
    parser.add_argument("--driver-cmd", required=True, help="Command line to run the pluggable driver")
    parser.add_argument("--transport", choices=("http", "mcp-stdio"), default="http")
    parser.add_argument("--host-bin", default=None, help="Optional explicit path to aether-host binary")
    parser.add_argument("--max-tool-calls", type=int, default=None)
    parser.add_argument("--timeout-s", type=float, default=None)
    parser.add_argument("--human-interventions", type=int, default=0)
    parser.add_argument("--evidence-dir", default=None)
    parser.add_argument("--date-tag", default=None)
    parser.add_argument("--fail-on-bench-fail", action="store_true", help="Exit 1 if benchmark verdict is FAIL")
    args = parser.parse_args()

    res = run_benchmark(
        brief=args.brief,
        driver_name=args.driver_name,
        driver_cmd=args.driver_cmd,
        transport=args.transport,
        host_bin=Path(args.host_bin) if args.host_bin else None,
        max_tool_calls=args.max_tool_calls,
        timeout_s=args.timeout_s,
        human_interventions=args.human_interventions,
        evidence_dir=Path(args.evidence_dir) if args.evidence_dir else None,
        date_tag=args.date_tag,
    )
    summary = {
        "brief_id": res["brief_id"],
        "driver": res["driver"],
        "transport": res["transport"],
        "passed": res["passed"],
        "wall_clock_s": res["wall_clock_s"],
        "tool_calls": res["tool_calls"],
        "http_get_calls": res["http_get_calls"],
        "refused_calls": res["refused_calls"],
        "failed_calls": res["failed_calls"],
        "checks": {k: v["passed"] for k, v in res["checks"].items()},
    }
    print(json.dumps(summary, indent=2))
    if args.fail_on_bench_fail and not res["passed"]:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
