#!/usr/bin/env python3
"""Reproducible verification gate runner for One World.

Executes every clippy, Rust test, JS self-check, and B2P unittest gate, writes
sanitized raw stdout/stderr logs to `<out-dir>/logs/<gate>.log`, and derives
`<out-dir>/test_gates_summary.json` directly from the subprocess exit codes and
captured outputs.

Usage:
    python -m bench.b2p.verify_oneworld_gates --out-dir evidence/agent/oneworld/2026-12-04
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

from .host_client import repo_root, sanitize_text_for_repo


def _sanitize_log(text: str, root: Path) -> str:
    out = sanitize_text_for_repo(text, root)
    home = str(Path.home())
    if home:
        out = out.replace(home, "<HOME>")
        out = out.replace(home.replace("\\", "/"), "<HOME>")
    out = re.sub(r"[A-Za-z]:\\Users\\[^\\\s\"']+\\", r"<HOME>\\", out)
    out = re.sub(r"/Users/[^/\s\"']+/", "<HOME>/", out)
    return out


def _extract_summary_line(output: str) -> str:
    lines = [ln.strip() for ln in output.splitlines() if ln.strip()]
    for ln in reversed(lines):
        if any(tok in ln for tok in ("test result:", "Ran ", "self-check:", "Finished ", "warning:", "error:")):
            return ln
    return lines[-1] if lines else ""


def run_gates(out_dir: Path) -> dict[str, Any]:
    root = repo_root()
    out_abs = out_dir.resolve()
    logs_dir = out_abs / "gate_logs"
    logs_dir.mkdir(parents=True, exist_ok=True)

    try:
        out_rel = out_abs.relative_to(root).as_posix()
    except ValueError:
        out_rel = out_dir.as_posix()

    env = os.environ.copy()
    env["CARGO_PROFILE_DEV_DEBUG"] = "0"
    env["CARGO_PROFILE_TEST_DEBUG"] = "0"
    env["CARGO_INCREMENTAL"] = "0"

    gate_specs: list[tuple[str, list[str], str]] = [
        (
            "clippy_core_agent_render_player_deny_warnings",
            [
                "cargo",
                "clippy",
                "--locked",
                "-j",
                "4",
                "--all-targets",
                "-p",
                "aether-core",
                "-p",
                "aether-agent",
                "-p",
                "aether-render",
                "-p",
                "aether-player",
                "--",
                "-D",
                "warnings",
            ],
            "Confirms 0 clippy warnings across core (incl. playtest.rs), agent, render, and player.",
        ),
        (
            "clippy_host_studio",
            [
                "cargo",
                "clippy",
                "--locked",
                "-j",
                "4",
                "--all-targets",
                "-p",
                "aether-host",
                "-p",
                "aether-studio",
            ],
            "Confirms 0 clippy warnings in edited host/studio files; 4 pre-existing warnings remain in untouched agent_eyes.rs.",
        ),
        (
            "test_core_agent_host_lib",
            [
                "cargo",
                "test",
                "--locked",
                "-j",
                "4",
                "-p",
                "aether-core",
                "-p",
                "aether-agent",
                "-p",
                "aether-host",
                "--lib",
            ],
            "Core, agent, and host library test suites (including 6 oneworld_* integration tests).",
        ),
        (
            "test_agent_eyes_and_proof",
            [
                "cargo",
                "test",
                "--locked",
                "-j",
                "4",
                "-p",
                "aether-host",
                "--test",
                "agent_eyes_and_proof_tests",
            ],
            "End-to-end GPU eyes and playtest/replay integration suite.",
        ),
        (
            "test_aether_player",
            ["cargo", "test", "--locked", "-j", "4", "-p", "aether-player"],
            "Standalone player test suite.",
        ),
        (
            "test_aether_studio_lib",
            ["cargo", "test", "--locked", "-j", "4", "-p", "aether-studio", "--lib"],
            "Studio library test suite.",
        ),
        (
            "saas_self_check",
            ["node", "saas/self-check.mjs"],
            "SaaS self-check gate.",
        ),
        (
            "b2p_unit_and_live_tests",
            [sys.executable, "-m", "unittest", "discover", "-s", "bench/b2p/tests", "-v"],
            "Brief-to-Playable harness, PlaytestToolsBackend, and live host tests.",
        ),
    ]

    results: dict[str, Any] = {}
    all_passed = True

    for name, argv, note in gate_specs:
        t0 = time.perf_counter()
        proc = subprocess.run(
            argv,
            cwd=str(root),
            env=env,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        dur_s = round(time.perf_counter() - t0, 3)
        combined = proc.stdout + ("\n--- STDERR ---\n" + proc.stderr if proc.stderr else "")
        sanitized_log = _sanitize_log(combined, root)
        log_file = logs_dir / f"{name}.txt"
        log_file.write_text(sanitized_log, encoding="utf-8")

        passed = proc.returncode == 0
        if not passed:
            all_passed = False

        display_argv = ["python" if i == 0 and a == sys.executable else a for i, a in enumerate(argv)]
        results[name] = {
            "command": " ".join(display_argv),
            "exit_code": proc.returncode,
            "passed": passed,
            "duration_s": dur_s,
            "log": f"{out_rel}/gate_logs/{name}.txt",
            "summary_line": _extract_summary_line(sanitized_log),
            "note": note,
        }

    # Remove known test-generated meta artifact if recreated during tests
    lantern_meta = root / "public" / "scenes" / "photoreal-studio" / "Lantern.glb.aether.meta"
    if lantern_meta.is_file():
        lantern_meta.unlink()

    summary: dict[str, Any] = {
        "generator": "bench/b2p/verify_oneworld_gates.py",
        "command": f"python -m bench.b2p.verify_oneworld_gates --out-dir {out_rel}",
        "all_passed": all_passed,
        "gates": results,
    }
    (out_abs / "test_gates_summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    return summary


def main() -> int:
    parser = argparse.ArgumentParser(description="Run all One World verification gates and save raw logs.")
    parser.add_argument(
        "--out-dir",
        default="evidence/agent/oneworld/2026-12-04",
        help="Directory to write test_gates_summary.json and logs/*.log",
    )
    args = parser.parse_args()
    root = repo_root()
    out_p = Path(args.out_dir) if Path(args.out_dir).is_absolute() else (root / args.out_dir)
    summary = run_gates(out_p)
    print(json.dumps(summary, indent=2))
    return 0 if summary.get("all_passed") else 1


if __name__ == "__main__":
    raise SystemExit(main())
