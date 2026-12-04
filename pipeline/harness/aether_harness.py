#!/usr/bin/env python3
"""Custom Aether Engine Game Harness (`aether-harness`).

Evidence-driven AI game studio harness tailored specifically for Aether Engine
(`aether-host.exe`, `aether-cook.exe`, `aether-player.exe`, `aether-studio.exe`)
and the Windows Pipeline (`aether-pipeline.cmd`), speaking HARNESS Protocol v1.2.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import random
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import wave
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

HARNESS_DIR = Path(__file__).resolve().parent
PIPELINE_DIR = HARNESS_DIR.parent
PARENT_DIR = PIPELINE_DIR.parent
AETHER_ROOT = Path(
    os.environ.get(
        "AETHER_ROOT",
        str(PARENT_DIR.parent if (PARENT_DIR.parent / ".venv312").is_dir() else PARENT_DIR),
    )
)
ENGINE_DIR = PARENT_DIR if (PARENT_DIR / "Cargo.toml").is_file() else (AETHER_ROOT / "engine")


def _resolve_target_release() -> Path:
    candidates: list[Path] = [PARENT_DIR]
    if env_target := os.environ.get("CARGO_TARGET_DIR"):
        candidates.append(Path(env_target) / "release")
    candidates.extend([ENGINE_DIR / "target" / "release", AETHER_ROOT / "target" / "release"])
    for cand in candidates:
        if (cand / "aether-host.exe").is_file() or (cand / "aether-studio.exe").is_file():
            return cand
    return Path(os.environ.get("CARGO_TARGET_DIR", str(ENGINE_DIR / "target"))) / "release"


TARGET_RELEASE = _resolve_target_release()
VENV312_PYTHON = (
    PARENT_DIR / ".venv312" / "Scripts" / "python.exe"
    if (PARENT_DIR / ".venv312" / "Scripts" / "python.exe").is_file()
    else AETHER_ROOT / ".venv312" / "Scripts" / "python.exe"
)
PROBE_SCRIPT = HARNESS_DIR / "aether_probe.py"
PIPELINE_SCRIPT = PIPELINE_DIR / "aether_pipeline.py"
PLAYBOOKS_DIR = HARNESS_DIR / "playbooks"
GLOBAL_LESSONS_PATH = Path.home() / ".aether-harness" / "lessons.jsonl"

DEFAULT_HOST_EXE = TARGET_RELEASE / "aether-host.exe"
DEFAULT_COOK_EXE = TARGET_RELEASE / "aether-cook.exe"
DEFAULT_PLAYER_EXE = TARGET_RELEASE / "aether-player.exe"
DEFAULT_GLTF_VALIDATOR = (
    PARENT_DIR / "tools" / "gltf_validator.exe"
    if (PARENT_DIR / "tools" / "gltf_validator.exe").is_file()
    else AETHER_ROOT / ".tools" / "bin" / "gltf_validator.exe"
)


def _py() -> str:
    return str(VENV312_PYTHON) if VENV312_PYTHON.is_file() else sys.executable


def _utc_now() -> str:
    return datetime.now(timezone.utc).isoformat()


def _project_root(project_arg: Path | None) -> Path:
    return (project_arg or Path.cwd()).resolve()


def _load_json(path: Path, default: Any = None) -> Any:
    if not path.is_file():
        return default
    return json.loads(path.read_text(encoding="utf-8"))


def _save_json(path: Path, data: Any) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")


# ---------------------------------------------------------------------------
# HARNESS Protocol v1.2 Parser & Invariant Evaluator
# ---------------------------------------------------------------------------

def parse_harness_stdout(stdout_text: str) -> list[dict[str, Any]]:
    records: list[dict[str, Any]] = []
    for line in stdout_text.splitlines():
        if line.startswith("HARNESS "):
            raw = line[len("HARNESS ") :].strip()
            if raw:
                try:
                    records.append(json.loads(raw))
                except json.JSONDecodeError:
                    records.append({"type": "error", "frame": 0, "reason": f"malformed HARNESS JSON: {raw[:120]}"})
    return records


def _get_path(obj: Any, dotted: str) -> tuple[bool, Any]:
    cur = obj
    for part in dotted.split("."):
        if isinstance(cur, dict) and part in cur:
            cur = cur[part]
        elif isinstance(cur, list) and part.isdigit() and int(part) < len(cur):
            cur = cur[int(part)]
        else:
            return False, None
    return True, cur


def _has_nan_or_inf(obj: Any) -> bool:
    if isinstance(obj, float):
        return not math.isfinite(obj)
    if isinstance(obj, dict):
        return any(_has_nan_or_inf(v) for v in obj.values())
    if isinstance(obj, list):
        return any(_has_nan_or_inf(v) for v in obj)
    return False


def _compare_val(actual: Any, op: str, expected: Any) -> bool:
    if op == "==":
        return actual == expected
    if op == "!=":
        return actual != expected
    if op == ">":
        return actual > expected
    if op == ">=":
        return actual >= expected
    if op == "<":
        return actual < expected
    if op == "<=":
        return actual <= expected
    if op == "in":
        return actual in expected
    if op == "not_in":
        return actual not in expected
    if op == "between":
        return isinstance(expected, list) and len(expected) == 2 and expected[0] <= actual <= expected[1]
    raise ValueError(f"unsupported invariant op '{op}'")


def evaluate_rules(records: list[dict[str, Any]], rules: list[dict[str, Any]], mode: str = "run") -> dict[str, Any]:
    states = [r for r in records if r.get("type") in ("state", "summary", "smoke")]
    events = [r for r in records if r.get("type") == "event"]
    errors = [r for r in records if r.get("type") == "error"]

    failures: list[dict[str, Any]] = []
    checked = 0

    for rule in rules:
        if rule.get("disabled"):
            continue
        modes = rule.get("modes")
        if modes and mode not in modes:
            continue
        checked += 1
        name = rule.get("name", "unnamed rule")
        check = rule.get("check", "compare")

        if check == "no_errors":
            if errors:
                failures.append({"rule": name, "reason": f"{len(errors)} error(s): {errors[0].get('reason')}"})
        elif check == "no_nan":
            if any(_has_nan_or_inf(r) for r in records):
                failures.append({"rule": name, "reason": "NaN or Inf detected in HARNESS output"})
        elif check == "exists":
            path = rule["path"]
            if not any(_get_path(s, path)[0] for s in states):
                failures.append({"rule": name, "reason": f"path '{path}' never observed in state/summary"})
        elif check == "changes":
            path = rule["path"]
            vals = [_get_path(s, path)[1] for s in states if _get_path(s, path)[0]]
            if len(vals) < 2 or all(v == vals[0] for v in vals[1:]):
                failures.append({"rule": name, "reason": f"path '{path}' did not change across {len(vals)} samples"})
        elif check == "event_seen":
            ev = rule["event"]
            if not any(e.get("name") == ev for e in events):
                failures.append({"rule": name, "reason": f"event '{ev}' was never emitted"})
        elif check == "event_by":
            ev = rule["event"]
            deadline = int(rule["value"])
            hits = [int(e.get("frame", 10**9)) for e in events if e.get("name") == ev]
            if not hits or min(hits) > deadline:
                failures.append({"rule": name, "reason": f"event '{ev}' not seen by frame {deadline} (hits={hits})"})
        elif check == "event_max":
            ev = rule["event"]
            cap = int(rule["value"])
            cnt = sum(1 for e in events if e.get("name") == ev)
            if cnt > cap:
                failures.append({"rule": name, "reason": f"event '{ev}' fired {cnt} times (> {cap})"})
        elif check == "event_sequence":
            seq = list(rule.get("events", []))
            first_frames: list[int] = []
            missing: list[str] = []
            for ev in seq:
                hits = [int(e.get("frame", 10**9)) for e in events if e.get("name") == ev]
                if not hits:
                    missing.append(ev)
                else:
                    first_frames.append(min(hits))
            if missing:
                failures.append({"rule": name, "reason": f"missing sequence event(s): {missing}"})
            elif first_frames != sorted(first_frames):
                failures.append({"rule": name, "reason": f"events out of order: {list(zip(seq, first_frames))}"})
        else:
            path = rule["path"]
            op = rule["op"]
            expected = rule["value"]
            skip_first = int(rule.get("skip_first", 0))
            for idx, s in enumerate(states[skip_first:]):
                ok_p, actual = _get_path(s, path)
                if not ok_p:
                    continue
                if not _compare_val(actual, op, expected):
                    failures.append(
                        {
                            "rule": name,
                            "reason": f"frame {s.get('frame')} sample {idx}: {path}={actual!r} failed {op} {expected!r}",
                        }
                    )
                    break

    return {"passed": len(failures) == 0, "checked": checked, "failures": failures}


# ---------------------------------------------------------------------------
# Probe Invocation
# ---------------------------------------------------------------------------

def invoke_probe(
    project_dir: Path,
    *,
    frames: int = 180,
    seed: int = 42,
    interval: int = 60,
    input_file: Path | None = None,
    shot_path: Path | None = None,
    shot_frame: int = 30,
    shot_dir: Path | None = None,
    shot_every: int = 60,
    audio_path: Path | None = None,
    save_proof: bool = False,
    story_path: Path | None = None,
    backend: str | None = None,
    width: int = 320,
    height: int = 180,
) -> tuple[int, list[dict[str, Any]], str]:
    cfg = _load_json(project_dir / "harness.json", {})
    scene = cfg.get("scene", "arena")
    argv = [
        _py(),
        str(PROBE_SCRIPT),
        "--project",
        str(project_dir),
        "--scene",
        str(scene),
        "--width",
        str(width),
        "--height",
        str(height),
        "--harness",
        "--harness-frames",
        str(frames),
        "--harness-seed",
        str(seed),
        "--harness-interval",
        str(interval),
    ]
    if backend:
        argv.extend(["--backend", backend])
    if input_file:
        argv.extend(["--harness-input", str(input_file)])
    if shot_path:
        argv.extend(["--harness-shot", str(shot_path), "--harness-shot-frame", str(shot_frame)])
    if shot_dir:
        argv.extend(["--harness-shot-dir", str(shot_dir), "--harness-shot-every", str(shot_every)])
    if audio_path:
        argv.extend(["--harness-capture-audio", str(audio_path)])
    if save_proof:
        argv.append("--harness-save-proof")
    if story_path:
        argv.extend(["--harness-story", str(story_path)])

    proc = subprocess.run(argv, capture_output=True, text=True, timeout=180, check=False)
    records = parse_harness_stdout(proc.stdout)
    return proc.returncode, records, proc.stderr


# ---------------------------------------------------------------------------
# Global & Project Lessons Store
# ---------------------------------------------------------------------------

def append_lesson(project_dir: Path, text: str, *, source: str = "manual") -> dict[str, Any]:
    cfg = _load_json(project_dir / "harness.json", {})
    entry = {
        "ts": _utc_now(),
        "project": project_dir.name,
        "engine": "aether",
        "genre": cfg.get("genre", "sandbox"),
        "source": source,
        "lesson": text.strip(),
    }
    GLOBAL_LESSONS_PATH.parent.mkdir(parents=True, exist_ok=True)
    with GLOBAL_LESSONS_PATH.open("a", encoding="utf-8") as f:
        f.write(json.dumps(entry) + "\n")

    lessons_md = project_dir / "docs" / "LESSONS.md"
    lessons_md.parent.mkdir(parents=True, exist_ok=True)
    if not lessons_md.is_file():
        lessons_md.write_text("# Lessons Learned\n\n", encoding="utf-8")
    with lessons_md.open("a", encoding="utf-8") as f:
        f.write(f"- [{source}] ({entry['ts'][:10]}) {entry['lesson']}\n")
    return entry


def load_global_lessons(limit: int = 5) -> list[dict[str, Any]]:
    if not GLOBAL_LESSONS_PATH.is_file():
        return []
    out: list[dict[str, Any]] = []
    for line in GLOBAL_LESSONS_PATH.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            out.append(json.loads(line))
        except json.JSONDecodeError:
            continue
    return out[-limit:]


# ---------------------------------------------------------------------------
# Subcommands
# ---------------------------------------------------------------------------

def cmd_init(project_dir: Path, name: str | None, genre: str) -> dict[str, Any]:
    project_dir.mkdir(parents=True, exist_ok=True)
    game_name = name or project_dir.name
    for rel in ("docs", "scenarios", ".harness/receipts", ".harness/runs", ".harness/checkpoints"):
        (project_dir / rel).mkdir(parents=True, exist_ok=True)

    harness_cfg = {
        "schema_version": 1,
        "engine": "aether",
        "game_name": game_name,
        "genre": genre,
        "scene": "arena",
        "seed": 42,
        "perf_budget_ms": 16.6,
        "perf_fail": False,
        "vram_budget_gb": 16,
        "story_path": "assets/narrative/intro.ink.json",
        "custom": {
            "run": f'"{_py()}" "{PROBE_SCRIPT}" --project "{project_dir}"',
            "cook": f'"{DEFAULT_COOK_EXE}" --input "{project_dir / "assets"}" --output "{project_dir / "build" / "game.apak"}" --provenance',
        },
    }
    _save_json(project_dir / "harness.json", harness_cfg)

    invariants = {
        "rules": [
            {"name": "no in-game errors", "check": "no_errors"},
            {"name": "no NaN/Inf in state", "check": "no_nan"},
            {"name": "player is watched", "check": "exists", "path": "player"},
            {"name": "hp never negative", "path": "player.hp", "op": ">=", "value": 0},
            {"name": "score never negative", "path": "score", "op": ">=", "value": 0},
            {"name": "player stays in world", "path": "player.pos.1", "op": "between", "value": [-50.0, 500.0]},
            {"name": "frame time under budget", "path": "frame_ms", "op": "<=", "value": 100.0},
        ]
    }
    _save_json(project_dir / "invariants.json", invariants)

    scenarios = {
        "opening_smoke.json": {
            "name": "opening_smoke",
            "frames": 120,
            "seed": 42,
            "inputs": [[5, "move_right", 1], [35, "jump", 1], [40, "jump", 0], [50, "interact", 1], [55, "interact", 0], [90, "move_right", 0]],
            "expect": [
                {"name": "player moved", "check": "changes", "path": "player.pos"},
                {"name": "jump event fired", "check": "event_seen", "event": "jump"},
                {"name": "first reward within opening", "check": "event_by", "event": "first_reward", "value": 120},
            ],
        },
        "movement_feel.json": {
            "name": "movement_feel",
            "frames": 90,
            "seed": 7,
            "interval": 1,
            "inputs": [[10, "move_forward", 1], [40, "sprint", 1], [65, "sprint", 0], [75, "move_forward", 0]],
            "expect": [
                {"name": "player moved smoothly", "check": "changes", "path": "player.pos"},
                {"name": "no errors during sprint", "check": "no_errors"},
            ],
        },
        "save_resume.json": {
            "name": "save_resume",
            "frames": 60,
            "seed": 42,
            "save_proof": True,
            "inputs": [[10, "move_right", 1], [30, "move_right", 0]],
            "expect": [
                {"name": "atomic SHA-256 save resume verified", "check": "event_seen", "event": "save_resume_verified"},
            ],
        },
        "story_arc.json": {
            "name": "story_arc",
            "frames": 60,
            "seed": 42,
            "story": "assets/narrative/intro.ink.json",
            "inputs": [],
            "expect": [
                {
                    "name": "story beats fire in order",
                    "check": "event_sequence",
                    "events": ["promise_shown", "care_earned", "world_answered", "callback"],
                }
            ],
        },
    }
    for fname, body in scenarios.items():
        p = project_dir / "scenarios" / fname
        if not p.is_file():
            _save_json(p, body)

    docs_templates = {
        "GAME.md": f"# {game_name} — Design Card\n\n- **Engine:** Aether Engine (Native Rust DX12/Vulkan)\n- **Genre:** {genre}\n- **Core 15-Second Loop:** Move, explore greybox arena, trigger interactions, earn rewards.\n- **First 60 Seconds Promise:** Immediate landmark visibility, crisp movement, first reward within 60s.\n- **Emotional Core:** Earned mastery through responsive physical interaction.\n",
        "PLAN.md": f"# {game_name} — Milestone Plan\n\n- [ ] L3 Playable: Opening loop, scenarios, determinism green\n- [ ] L4 Content: Greybox/Blender assets, PBR `.ptex`/ORM, `.aether.meta`, Ink story, cooked `.apak`\n- [ ] L5 Polish: GPU screenshot & filmstrip, audio comfort, save/resume, feel, fuzz, VLM playtest critic\n- [ ] L6 Ship: Standalone Windows `.apak` + `aether-player.exe` + provenance manifest + human playtests\n",
        "DECISIONS.md": f"# {game_name} — Architectural Decisions\n\n- **Engine:** Aether Engine (0% royalty, sub-ms MCP/stdio, native Rust cooking, DX12/Vulkan).\n- **Audio:** `-20 LUFS` cooked `.apak` audio + Kokoro-82M 52-FACS VO.\n- **VRAM Guard:** 16 GB RTX 5060 Ti mutual exclusion via `aether-pipeline vram-switch`.\n",
        "LESSONS.md": "# Lessons Learned\n\n",
        "PLAYTEST.md": "# Human Playtest Log\n\nRecord real player runs with `aether-harness playtest record`.\n",
        "ASSETS.md": "# Asset & AI Provenance Register\n\nAll cooked assets carry 128-bit `.aether.meta` UUIDs and export `provenance_manifest.json`.\n",
        "HUMAN_TODO.md": "# Owner / Human-Only Checklist\n\n- [ ] Real human playtest of opening 5 minutes (`aether-harness playtest record`)\n- [ ] Authenticode code-signing certificate for public Windows distribution\n- [ ] Steamworks / store page capsules, pricing, tax & age ratings\n",
    }
    for fname, content in docs_templates.items():
        p = project_dir / "docs" / fname
        if not p.is_file():
            p.write_text(content, encoding="utf-8")

    agents_md = project_dir / "AGENTS.md"
    if not agents_md.is_file():
        agents_md.write_text(
            f"# {game_name} — Agent Operating Guide (Aether Engine + Aether Harness)\n\n"
            "Start every session with:\n"
            "```cmd\n"
            "aether-harness context\n"
            "aether-harness gate\n"
            "```\n\n"
            "Rules:\n"
            "- Never claim a feature works without running `aether-harness verify --fast` (or `--full` before milestone sign-off).\n"
            f"- Read `{PLAYBOOKS_DIR / 'aether-engine-guide.md'}` before authoring assets.\n"
            "- Run `aether-pipeline vram-switch <mode>` before switching between Studio RT, ComfyUI SDXL, Forge3D, and Ollama VLM.\n"
            "- Never mark human-only steps in `docs/HUMAN_TODO.md` complete on the owner's behalf.\n",
            encoding="utf-8",
        )

    # Double-click Windows verify launcher
    harness_cmd = PIPELINE_DIR / "aether-harness.cmd"
    (project_dir / "Run Harness Verify.cmd").write_text(
        f'@echo off\r\ncd /d "%~dp0"\r\ncall "{harness_cmd}" verify --full --project "%~dp0"\r\npause\r\n',
        encoding="utf-8",
    )

    return {"ok": True, "project_dir": str(project_dir), "game_name": game_name, "genre": genre}


def cmd_gate(project_dir: Path) -> dict[str, Any]:
    has_cfg = (project_dir / "harness.json").is_file()
    has_game_doc = (project_dir / "docs" / "GAME.md").is_file() and len((project_dir / "docs" / "GAME.md").read_text(encoding="utf-8").strip()) > 40
    last_verify = _load_json(project_dir / ".harness" / "last_verify.json", {})
    checks = last_verify.get("checks", {}) if isinstance(last_verify, dict) else {}

    l3_ok = bool(checks.get("run", {}).get("passed")) and bool(checks.get("scenarios", {}).get("passed")) and bool(checks.get("determinism", {}).get("passed"))
    l4_ok = l3_ok and bool(checks.get("cook_verify", {}).get("passed")) and bool(checks.get("story_proof", {}).get("passed"))
    l5_ok = l4_ok and bool(checks.get("screenshot", {}).get("passed")) and bool(checks.get("audio_proof", {}).get("passed")) and bool(checks.get("save_proof", {}).get("passed")) and bool(checks.get("playtest_critic", {}).get("passed")) and bool(checks.get("fuzz", {}).get("passed"))
    playtests = _load_json(project_dir / ".harness" / "playtests.json", [])
    l6_ok = l5_ok and len(playtests) > 0

    if not has_cfg:
        stage, next_action = "SETUP", f"aether-harness init \"{project_dir}\""
    elif not has_game_doc:
        stage, next_action = "DESIGN", "Fill out docs/GAME.md design card (core loop, first 60s promise, emotional core)"
    elif not l3_ok:
        stage, next_action = "L3_PLAYABLE", "aether-harness verify --fast"
    elif not l4_ok:
        stage, next_action = "L4_CONTENT", "aether-harness verify --full"
    elif not l5_ok:
        stage, next_action = "L5_POLISH", "aether-harness verify --full"
    elif not l6_ok:
        stage, next_action = "L6_SHIP", "Record a human playtest with: aether-harness playtest record --note \"...\" --outcome pass"
    else:
        stage, next_action = "SHIP_READY", "All automated L3-L6 gates + human playtest passed; ready to package Windows release!"

    return {
        "ok": True,
        "project": project_dir.name,
        "stage": stage,
        "gates": {
            "setup": has_cfg,
            "design": has_game_doc,
            "L3_playable": l3_ok,
            "L4_content": l4_ok,
            "L5_polish": l5_ok,
            "L6_ship": l6_ok,
        },
        "next_action": next_action,
    }


def cmd_context(project_dir: Path) -> dict[str, Any]:
    cfg = _load_json(project_dir / "harness.json", {})
    gate = cmd_gate(project_dir)
    last_verify = _load_json(project_dir / ".harness" / "last_verify.json", None)
    lessons = load_global_lessons(5)
    playbooks = sorted(p.name for p in PLAYBOOKS_DIR.glob("*.md")) if PLAYBOOKS_DIR.is_dir() else []
    return {
        "ok": True,
        "project_dir": str(project_dir),
        "game_name": cfg.get("game_name", project_dir.name),
        "engine": "aether",
        "genre": cfg.get("genre", "sandbox"),
        "gate": gate,
        "last_verify_passed": last_verify.get("passed") if isinstance(last_verify, dict) else None,
        "last_verify_utc": last_verify.get("utc") if isinstance(last_verify, dict) else None,
        "recent_global_lessons": lessons,
        "playbooks_dir": str(PLAYBOOKS_DIR),
        "playbooks": playbooks,
    }


def cmd_run(
    project_dir: Path,
    *,
    frames: int = 180,
    seed: int = 42,
    input_file: Path | None = None,
    shot_path: Path | None = None,
    shot_frame: int = 30,
    audio_path: Path | None = None,
    gpu: bool = False,
    mode: str = "run",
) -> dict[str, Any]:
    inv = _load_json(project_dir / "invariants.json", {"rules": [{"name": "no errors", "check": "no_errors"}]})
    rc, records, stderr = invoke_probe(
        project_dir,
        frames=frames,
        seed=seed,
        input_file=input_file,
        shot_path=shot_path,
        shot_frame=shot_frame,
        audio_path=audio_path,
        backend="dx12" if (gpu or shot_path) else "stub",
    )
    eval_res = evaluate_rules(records, inv.get("rules", []), mode=mode)
    summary = next((r for r in reversed(records) if r.get("type") == "summary"), {})
    passed = rc == 0 and eval_res["passed"]
    receipt = {
        "ok": passed,
        "passed": passed,
        "returncode": rc,
        "frames": frames,
        "seed": seed,
        "records_count": len(records),
        "summary": summary,
        "invariants": eval_res,
        "stderr": stderr.strip()[:500] if stderr.strip() else "",
    }
    _save_json(project_dir / ".harness" / "receipts" / "last_run.json", receipt)
    return receipt


def cmd_scenario(project_dir: Path, target: str = "all") -> dict[str, Any]:
    inv = _load_json(project_dir / "invariants.json", {"rules": []})
    sc_dir = project_dir / "scenarios"
    if not sc_dir.is_dir():
        return {"ok": False, "passed": False, "error": f"no scenarios dir in {project_dir}"}
    files = sorted(sc_dir.glob("*.json")) if target == "all" else [sc_dir / (target if target.endswith(".json") else f"{target}.json")]
    results: list[dict[str, Any]] = []
    all_ok = True

    for sf in files:
        if not sf.is_file():
            results.append({"scenario": sf.name, "passed": False, "error": "file not found"})
            all_ok = False
            continue
        spec = _load_json(sf, {})
        inp_tmp: Path | None = None
        if spec.get("inputs"):
            inp_tmp = Path(tempfile.mktemp(prefix="aether_sc_", suffix=".inputs"))
            lines = [f"{int(row[0])} {row[1]} {row[2]}" for row in spec["inputs"]]
            inp_tmp.write_text("\n".join(lines) + "\n", encoding="utf-8")
        try:
            story_rel = spec.get("story")
            story_path = (project_dir / story_rel) if story_rel else None
            if story_path and not story_path.is_file():
                # Skip story check only if story file wasn't created yet, otherwise fail
                story_path = None
            rc, records, stderr = invoke_probe(
                project_dir,
                frames=int(spec.get("frames", 120)),
                seed=int(spec.get("seed", 42)),
                interval=int(spec.get("interval", 30)),
                input_file=inp_tmp,
                save_proof=bool(spec.get("save_proof", False)),
                story_path=story_path,
                backend="stub",
            )
            combined_rules = list(inv.get("rules", [])) + list(spec.get("expect", []))
            ev = evaluate_rules(records, combined_rules, mode="scenario")
            ok = rc == 0 and ev["passed"]
            if not ok:
                all_ok = False
            results.append({"scenario": sf.stem, "passed": ok, "checked": ev["checked"], "failures": ev["failures"], "stderr": stderr.strip()[:300]})
        finally:
            if inp_tmp:
                inp_tmp.unlink(missing_ok=True)

    receipt = {"ok": all_ok, "passed": all_ok, "count": len(results), "results": results}
    _save_json(project_dir / ".harness" / "receipts" / "scenarios.json", receipt)
    return receipt


def cmd_determinism(project_dir: Path, seed: int = 42, frames: int = 180) -> dict[str, Any]:
    inp_tmp = Path(tempfile.mktemp(prefix="aether_det_", suffix=".inputs"))
    inp_tmp.write_text("5 move_right 1\n30 jump 1\n35 jump 0\n70 move_right 0\n80 move_forward 1\n140 move_forward 0\n", encoding="utf-8")
    try:
        rc1, rec1, _ = invoke_probe(project_dir, frames=frames, seed=seed, interval=60, input_file=inp_tmp, backend="stub")
        rc2, rec2, _ = invoke_probe(project_dir, frames=frames, seed=seed, interval=60, input_file=inp_tmp, backend="stub")
    finally:
        inp_tmp.unlink(missing_ok=True)
    s1 = next((r for r in reversed(rec1) if r.get("type") == "summary"), {})
    s2 = next((r for r in reversed(rec2) if r.get("type") == "summary"), {})
    hash_match = bool(s1.get("world_hash")) and s1.get("world_hash") == s2.get("world_hash")
    player_match = s1.get("player") == s2.get("player")
    ok = rc1 == 0 and rc2 == 0 and hash_match and player_match
    receipt = {
        "ok": ok,
        "passed": ok,
        "seed": seed,
        "frames": frames,
        "world_hash_run1": s1.get("world_hash"),
        "world_hash_run2": s2.get("world_hash"),
        "player_match": player_match,
    }
    _save_json(project_dir / ".harness" / "receipts" / "determinism.json", receipt)
    return receipt


def cmd_fuzz(project_dir: Path, seeds: int = 4, frames: int = 150) -> dict[str, Any]:
    inv = _load_json(project_dir / "invariants.json", {"rules": [{"name": "no errors", "check": "no_errors"}, {"name": "no nan", "check": "no_nan"}]})
    actions = ["move_right", "move_left", "move_forward", "move_back", "jump", "sprint", "interact"]
    runs: list[dict[str, Any]] = []
    all_ok = True
    for s in range(1, seeds + 1):
        rng = random.Random(1000 + s)
        lines: list[str] = []
        for f in range(1, frames, 6):
            act = rng.choice(actions)
            val = rng.choice([0, 1])
            lines.append(f"{f} {act} {val}")
        inp_tmp = Path(tempfile.mktemp(prefix=f"aether_fuzz_{s}_", suffix=".inputs"))
        inp_tmp.write_text("\n".join(lines) + "\n", encoding="utf-8")
        try:
            rc, records, _ = invoke_probe(project_dir, frames=frames, seed=1000 + s, interval=50, input_file=inp_tmp, backend="stub")
        finally:
            inp_tmp.unlink(missing_ok=True)
        ev = evaluate_rules(records, inv.get("rules", []), mode="fuzz")
        ok = rc == 0 and ev["passed"]
        if not ok:
            all_ok = False
        runs.append({"seed": 1000 + s, "passed": ok, "failures": ev["failures"]})
    receipt = {"ok": all_ok, "passed": all_ok, "seeds": seeds, "frames": frames, "runs": runs}
    _save_json(project_dir / ".harness" / "receipts" / "fuzz.json", receipt)
    return receipt


def cmd_feel(project_dir: Path, frames: int = 90) -> dict[str, Any]:
    inp_tmp = Path(tempfile.mktemp(prefix="aether_feel_", suffix=".inputs"))
    inp_tmp.write_text("10 move_right 1\n50 move_right 0\n", encoding="utf-8")
    try:
        rc, records, _ = invoke_probe(project_dir, frames=frames, seed=42, interval=1, input_file=inp_tmp, backend="stub")
    finally:
        inp_tmp.unlink(missing_ok=True)
    states = [r for r in records if r.get("type") == "state"]
    start_x = None
    first_move_frame = None
    max_speed = 0.0
    frame_times = [float(s.get("frame_ms", 0.0)) for s in states]
    for s in states:
        f = int(s.get("frame", 0))
        pos = s.get("player", {}).get("pos", [0.0, 0.0, 0.0])
        vel = s.get("player", {}).get("vel", [0.0, 0.0, 0.0])
        spd = math.hypot(float(vel[0]), float(vel[2]))
        max_speed = max(max_speed, spd)
        if f == 9:
            start_x = float(pos[0])
        if f >= 10 and start_x is not None and first_move_frame is None:
            if abs(float(pos[0]) - start_x) > 0.01:
                first_move_frame = f
    latency_frames = (first_move_frame - 10) if first_move_frame is not None else 999
    avg_ms = sum(frame_times) / max(1, len(frame_times))
    ok = rc == 0 and latency_frames <= 2 and max_speed > 1.0
    receipt = {
        "ok": ok,
        "passed": ok,
        "input_latency_frames": latency_frames,
        "max_speed_mps": round(max_speed, 3),
        "avg_frame_ms": round(avg_ms, 3),
        "samples": len(states),
    }
    _save_json(project_dir / ".harness" / "receipts" / "feel.json", receipt)
    return receipt


def cmd_screenshot(project_dir: Path, frame: int = 30, out_path: Path | None = None) -> dict[str, Any]:
    target = out_path or (project_dir / ".harness" / "receipts" / "opening_shot.png")
    rc, records, stderr = invoke_probe(
        project_dir,
        frames=max(frame, 10),
        seed=42,
        interval=max(frame, 10),
        shot_path=target,
        shot_frame=frame,
        backend="dx12",
    )
    shot_rec = next((r for r in records if r.get("type") == "screenshot"), None)
    quality = shot_rec.get("quality", {}) if isinstance(shot_rec, dict) else {}
    gates_pass = bool(quality.get("gates_pass", target.is_file() and target.stat().st_size > 1000))
    ok = rc == 0 and target.is_file() and target.stat().st_size > 1000 and gates_pass
    receipt = {
        "ok": ok,
        "passed": ok,
        "path": str(target),
        "bytes": target.stat().st_size if target.is_file() else 0,
        "quality": quality,
        "stderr": stderr.strip()[:300],
    }
    _save_json(project_dir / ".harness" / "receipts" / "screenshot.json", receipt)
    return receipt


def cmd_filmstrip(project_dir: Path, frames: int = 90, every: int = 30, out_dir: Path | None = None) -> dict[str, Any]:
    target_dir = out_dir or (project_dir / ".harness" / "receipts" / "filmstrip")
    target_dir.mkdir(parents=True, exist_ok=True)
    rc, records, stderr = invoke_probe(
        project_dir,
        frames=frames,
        seed=42,
        interval=every,
        shot_dir=target_dir,
        shot_every=every,
        backend="dx12",
    )
    shots = [Path(r["path"]) for r in records if r.get("type") == "screenshot" and Path(r["path"]).is_file()]
    contact_path = target_dir / "contact_sheet.png"
    stitched = False
    if shots:
        try:
            from PIL import Image, ImageDraw

            imgs = [Image.open(p).convert("RGB") for p in shots]
            w, h = imgs[0].size
            strip = Image.new("RGB", (w * len(imgs), h + 24), (16, 18, 24))
            draw = ImageDraw.Draw(strip)
            for idx, (im, p) in enumerate(zip(imgs, shots)):
                strip.paste(im, (idx * w, 24))
                draw.text((idx * w + 6, 4), p.stem, fill=(224, 242, 254))
            strip.save(contact_path, format="PNG")
            stitched = True
        except Exception:
            stitched = False
    ok = rc == 0 and len(shots) >= max(1, frames // every)
    receipt = {
        "ok": ok,
        "passed": ok,
        "frame_count": len(shots),
        "shots": [str(p) for p in shots],
        "contact_sheet": str(contact_path) if stitched else None,
        "stderr": stderr.strip()[:300],
    }
    _save_json(project_dir / ".harness" / "receipts" / "filmstrip.json", receipt)
    return receipt


def cmd_audio_proof(project_dir: Path, out_path: Path | None = None) -> dict[str, Any]:
    target = out_path or (project_dir / ".harness" / "receipts" / "audio_proof.wav")
    rc, records, stderr = invoke_probe(
        project_dir,
        frames=30,
        seed=42,
        interval=30,
        audio_path=target,
        backend="stub",
    )
    aud_rec = next((r for r in records if r.get("type") == "audio_capture"), {})
    rms_dbfs = -120.0
    peak_dbfs = -120.0
    valid_wav = False
    if target.is_file():
        with wave.open(str(target), "rb") as wf:
            ch = wf.getnchannels()
            sw = wf.getsampwidth()
            sr = wf.getframerate()
            nframes = wf.getnframes()
            raw = wf.readframes(nframes)
            valid_wav = ch == 2 and sw == 2 and sr == 48000 and nframes > 0
            if valid_wav:
                samples = struct.unpack(f"<{len(raw)//2}h", raw)
                peak = max(abs(x) for x in samples) / 32768.0
                rms = math.sqrt(sum((x / 32768.0) ** 2 for x in samples) / max(1, len(samples)))
                peak_dbfs = 20.0 * math.log10(max(peak, 1e-6))
                rms_dbfs = 20.0 * math.log10(max(rms, 1e-6))
    ok = rc == 0 and valid_wav and rms_dbfs > -60.0 and peak_dbfs < 0.0
    receipt = {
        "ok": ok,
        "passed": ok,
        "path": str(target),
        "sample_rate": aud_rec.get("sample_rate", 48000),
        "rms_dbfs": round(rms_dbfs, 2),
        "peak_dbfs": round(peak_dbfs, 2),
        "no_clipping": peak_dbfs < 0.0,
        "non_silent": rms_dbfs > -60.0,
        "stderr": stderr.strip()[:300],
    }
    _save_json(project_dir / ".harness" / "receipts" / "audio_proof.json", receipt)
    return receipt


def cmd_save_proof(project_dir: Path) -> dict[str, Any]:
    rc, records, stderr = invoke_probe(project_dir, frames=30, seed=42, interval=30, save_proof=True, backend="stub")
    ev = next((r for r in records if r.get("type") == "event" and r.get("name") == "save_resume_verified"), None)
    ok = rc == 0 and ev is not None and bool(ev.get("ok")) and bool(ev.get("sha256_valid"))
    receipt = {"ok": ok, "passed": ok, "event": ev, "stderr": stderr.strip()[:300]}
    _save_json(project_dir / ".harness" / "receipts" / "save_proof.json", receipt)
    return receipt


def cmd_story_proof(project_dir: Path, story_arg: Path | None = None) -> dict[str, Any]:
    cfg = _load_json(project_dir / "harness.json", {})
    story = story_arg or (project_dir / cfg.get("story_path", "assets/narrative/intro.ink.json"))
    if not story.is_file():
        return {"ok": False, "passed": False, "error": f"story file not found: {story}"}
    rc, records, stderr = invoke_probe(project_dir, frames=15, seed=42, interval=15, story_path=story, backend="stub")
    ev_check = evaluate_rules(
        records,
        [{"name": "story sequence", "check": "event_sequence", "events": ["promise_shown", "care_earned", "world_answered", "callback"]}],
        mode="scenario",
    )
    ok = rc == 0 and ev_check["passed"]
    receipt = {"ok": ok, "passed": ok, "story": str(story), "check": ev_check, "stderr": stderr.strip()[:300]}
    _save_json(project_dir / ".harness" / "receipts" / "story_proof.json", receipt)
    return receipt


def cmd_playtest_critic(project_dir: Path, use_vlm: bool = False) -> dict[str, Any]:
    if use_vlm and PIPELINE_SCRIPT.is_file():
        subprocess.run([_py(), str(PIPELINE_SCRIPT), "vram-switch", "ollama_llm"], capture_output=True, check=False)
    reqs = [
        {"id": 1, "tool": "boot_playable", "args": {"scene": "arena"}},
        {
            "id": 2,
            "tool": "playtest_critic",
            "args": {
                "check_navmesh": True,
                "check_physics": True,
                "vlm": use_vlm,
            },
        },
        {"id": 3, "tool": "quit", "args": {}},
    ]
    payload = "\n".join(json.dumps(r) for r in reqs) + "\n"
    proc = subprocess.run(
        [str(DEFAULT_HOST_EXE), "--agent-stdio", "--width", "320", "--height", "180"],
        input=payload,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    critic_res: dict[str, Any] = {}
    for line in proc.stdout.splitlines():
        try:
            msg = json.loads(line)
            if msg.get("id") == 2:
                critic_res = msg.get("result", {}) if msg.get("ok") else {"ok": False, "error": msg.get("error")}
        except json.JSONDecodeError:
            continue
    ok = proc.returncode == 0 and bool(critic_res.get("ok", critic_res.get("passed", False)))
    receipt = {"ok": ok, "passed": ok, "vlm": use_vlm, "report": critic_res}
    _save_json(project_dir / ".harness" / "receipts" / "playtest_critic.json", receipt)
    return receipt


def cmd_cook_verify(project_dir: Path) -> dict[str, Any]:
    assets_dir = project_dir / "assets"
    out_dir = project_dir / ".harness" / "cook_verify"
    shutil.rmtree(out_dir, ignore_errors=True)
    out_dir.mkdir(parents=True, exist_ok=True)

    gltf_errors = 0
    glbs_checked = 0
    if assets_dir.is_dir() and DEFAULT_GLTF_VALIDATOR.is_file():
        for p in list(assets_dir.rglob("*.glb")) + list(assets_dir.rglob("*.gltf")):
            glbs_checked += 1
            pr = subprocess.run([str(DEFAULT_GLTF_VALIDATOR), "-o", str(p)], capture_output=True, text=True, check=False)
            if pr.returncode != 0:
                gltf_errors += 1

    proc = subprocess.run(
        [str(DEFAULT_COOK_EXE), "--input", str(assets_dir), "--output", str(out_dir), "--provenance"],
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    cook_json: dict[str, Any] = {}
    if proc.stdout.strip():
        try:
            cook_json = json.loads(proc.stdout)
        except json.JSONDecodeError:
            cook_json = {"raw": proc.stdout.strip()[:400]}

    prov_path = Path(cook_json.get("provenance_manifest_path", "")) if cook_json.get("provenance_manifest_path") else (out_dir / "provenance_manifest.json")
    ok = proc.returncode == 0 and gltf_errors == 0 and bool(cook_json.get("ok", False)) and prov_path.is_file()
    receipt = {
        "ok": ok,
        "passed": ok,
        "glbs_checked": glbs_checked,
        "gltf_errors": gltf_errors,
        "cook": cook_json,
        "stderr": proc.stderr.strip()[:300],
    }
    _save_json(project_dir / ".harness" / "receipts" / "cook_verify.json", receipt)
    return receipt


def cmd_session(
    project_dir: Path,
    commands: str | None,
    checkpoint_label: str | None,
    replay_file: Path | None,
) -> dict[str, Any]:
    if replay_file and replay_file.is_file():
        cp = _load_json(replay_file, {})
        cmd_list = list(cp.get("commands", []))
        seed = int(cp.get("seed", 42))
        expected_hash = cp.get("world_hash")
        expected_player = cp.get("player")
    else:
        if not commands:
            return {"ok": False, "error": "provide --commands or --replay"}
        cmd_list = [c.strip() for c in commands.split(";") if c.strip()]
        if not cmd_list or cmd_list[-1].lower() != "quit":
            cmd_list.append("quit")
        seed = 42
        expected_hash = None
        expected_player = None

    stdin_payload = "\n".join(cmd_list) + "\n"
    proc = subprocess.run(
        [
            _py(),
            str(PROBE_SCRIPT),
            "--project",
            str(project_dir),
            "--harness",
            "--harness-control",
            "--harness-seed",
            str(seed),
            "--backend",
            "dx12" if any(c.lower().startswith("shot ") for c in cmd_list) else "stub",
        ],
        input=stdin_payload,
        capture_output=True,
        text=True,
        timeout=90,
        check=False,
    )
    records = parse_harness_stdout(proc.stdout)
    summary = next((r for r in reversed(records) if r.get("type") == "summary"), {})
    errors = [r for r in records if r.get("type") == "error"]
    shots = [r for r in records if r.get("type") == "screenshot"]

    replay_match = True
    if replay_file:
        replay_match = summary.get("world_hash") == expected_hash and summary.get("player") == expected_player

    cp_path = None
    if checkpoint_label:
        cp_path = project_dir / ".harness" / "checkpoints" / f"{checkpoint_label}.json"
        _save_json(
            cp_path,
            {
                "label": checkpoint_label,
                "exact_steps": True,
                "seed": seed,
                "commands": cmd_list,
                "frame": summary.get("frame", 0),
                "world_hash": summary.get("world_hash"),
                "player": summary.get("player"),
                "shots": [s.get("path") for s in shots],
            },
        )

    ok = proc.returncode == 0 and len(errors) == 0 and replay_match
    return {
        "ok": ok,
        "passed": ok,
        "summary": summary,
        "errors": errors,
        "shots": shots,
        "checkpoint_path": str(cp_path) if cp_path else None,
        "replay_match": replay_match if replay_file else None,
    }


def cmd_verify(project_dir: Path, full: bool) -> dict[str, Any]:
    prev = _load_json(project_dir / ".harness" / "last_verify.json", None)
    t0 = time.perf_counter()
    checks: dict[str, Any] = {}
    checks["run"] = cmd_run(project_dir, frames=120, seed=42)
    checks["scenarios"] = cmd_scenario(project_dir, "all")
    checks["determinism"] = cmd_determinism(project_dir, seed=42, frames=120)

    if full:
        checks["fuzz"] = cmd_fuzz(project_dir, seeds=3, frames=120)
        checks["feel"] = cmd_feel(project_dir, frames=90)
        checks["screenshot"] = cmd_screenshot(project_dir, frame=30)
        checks["audio_proof"] = cmd_audio_proof(project_dir)
        checks["save_proof"] = cmd_save_proof(project_dir)
        checks["story_proof"] = cmd_story_proof(project_dir)
        checks["cook_verify"] = cmd_cook_verify(project_dir)
        checks["playtest_critic"] = cmd_playtest_critic(project_dir, use_vlm=False)

    passed = all(bool(v.get("passed")) for v in checks.values())
    elapsed_s = round(time.perf_counter() - t0, 2)
    summary = {
        "ok": passed,
        "passed": passed,
        "mode": "full" if full else "fast",
        "utc": _utc_now(),
        "elapsed_s": elapsed_s,
        "passed_count": sum(1 for v in checks.values() if v.get("passed")),
        "total_count": len(checks),
        "checks": {k: {"passed": bool(v.get("passed"))} for k, v in checks.items()},
        "details": checks,
    }
    _save_json(project_dir / ".harness" / "last_verify.json", summary)

    # Auto-record lesson when a previously red verify recovers to green
    if isinstance(prev, dict) and prev.get("passed") is False and passed:
        failed_prev = [k for k, v in prev.get("checks", {}).items() if not v.get("passed")]
        append_lesson(project_dir, f"Recovered verify from failing checks: {', '.join(failed_prev)}", source="auto")

    return summary


def cmd_playtest(project_dir: Path, action: str, note: str, outcome: str, input_dev: str) -> dict[str, Any]:
    pt_path = project_dir / ".harness" / "playtests.json"
    entries: list[dict[str, Any]] = _load_json(pt_path, [])
    if action == "record":
        entry = {
            "ts": _utc_now(),
            "outcome": outcome,
            "input": input_dev,
            "note": note,
        }
        entries.append(entry)
        _save_json(pt_path, entries)
        pt_md = project_dir / "docs" / "PLAYTEST.md"
        with pt_md.open("a", encoding="utf-8") as f:
            f.write(f"- [{outcome.upper()}] ({entry['ts'][:10]}, {input_dev}) {note}\n")
        return {"ok": True, "recorded": entry, "total_playtests": len(entries)}
    else:
        last_v = _load_json(project_dir / ".harness" / "last_verify.json", {})
        pass_cnt = sum(1 for e in entries if e.get("outcome") == "pass")
        return {
            "ok": True,
            "human_playtests": len(entries),
            "human_pass_count": pass_cnt,
            "agent_last_verify_passed": last_v.get("passed"),
            "entries": entries[-10:],
        }


def cmd_benchmark_oneshot(out_dir: Path | None) -> dict[str, Any]:
    t0 = time.perf_counter()
    tmp_base = out_dir or Path(tempfile.mkdtemp(prefix="aether_oneshot_bench_"))
    tmp_base.mkdir(parents=True, exist_ok=True)
    proj = tmp_base / "AetherOneShotBench"

    # 1. Scaffold via aether_pipeline.py new-project
    subprocess.run(
        [_py(), str(PIPELINE_SCRIPT), "new-project", "AetherOneShotBench", "--dir", str(tmp_base), "--template", "fps", "--no-harness"],
        capture_output=True,
        check=True,
    )
    cmd_init(proj, name="AetherOneShotBench", genre="fps")

    # 2. Generate synthetic PBR albedo + extract Normal/ORM/.aether.meta
    src_tex = proj / "assets" / "textures" / "arena_floor_albedo_src.png"
    subprocess.run(
        [_py(), "-c", f"from PIL import Image; Image.new('RGB',(128,128),(110,125,140)).save(r'{src_tex}')"],
        check=True,
    )
    subprocess.run([_py(), str(PIPELINE_SCRIPT), "pbr-from-albedo", str(src_tex), str(src_tex.parent)], capture_output=True, check=True)

    # 3. Run full studio verify + filmstrip
    verify = cmd_verify(proj, full=True)
    filmstrip = cmd_filmstrip(proj, frames=60, every=30)

    weights = {
        "run": 10,
        "scenarios": 15,
        "determinism": 10,
        "fuzz": 10,
        "feel": 10,
        "screenshot": 10,
        "audio_proof": 10,
        "save_proof": 10,
        "story_proof": 5,
        "cook_verify": 5,
        "playtest_critic": 5,
    }
    score = sum(w for k, w in weights.items() if verify["checks"].get(k, {}).get("passed"))
    elapsed_s = round(time.perf_counter() - t0, 2)
    receipt = {
        "ok": score == 100 and bool(filmstrip.get("passed")),
        "passed": score == 100 and bool(filmstrip.get("passed")),
        "benchmark": "aether_oneshot_windows_v1",
        "engine": "aether",
        "score": score,
        "max_score": 100,
        "elapsed_s": elapsed_s,
        "checks": verify["checks"],
        "filmstrip_contact_sheet": filmstrip.get("contact_sheet"),
        "project_dir": str(proj),
    }
    _save_json(proj / ".harness" / "oneshot_benchmark_receipt.json", receipt)
    return receipt


def main() -> int:
    parser = argparse.ArgumentParser(prog="aether-harness", description="Custom Aether Engine Game Studio Harness")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_init = sub.add_parser("init", help="Initialize Aether Game Harness in a project")
    p_init.add_argument("project_dir", nargs="?", type=Path, default=None)
    p_init.add_argument("--name", default=None)
    p_init.add_argument("--genre", choices=["fps", "rpg", "coop", "tycoon", "sandbox"], default="sandbox")

    for name in ("context", "gate"):
        p = sub.add_parser(name)
        p.add_argument("--project", type=Path, default=None)
        p.add_argument("--json", action="store_true", dest="as_json")

    p_run = sub.add_parser("run")
    p_run.add_argument("--project", type=Path, default=None)
    p_run.add_argument("--frames", type=int, default=180)
    p_run.add_argument("--seed", type=int, default=42)
    p_run.add_argument("--input", type=Path, default=None)
    p_run.add_argument("--shot", type=Path, default=None)
    p_run.add_argument("--shot-frame", type=int, default=30)
    p_run.add_argument("--audio", type=Path, default=None)
    p_run.add_argument("--gpu", action="store_true")

    p_sc = sub.add_parser("scenario")
    p_sc.add_argument("target", nargs="?", default="all")
    p_sc.add_argument("--project", type=Path, default=None)

    p_det = sub.add_parser("determinism")
    p_det.add_argument("--project", type=Path, default=None)
    p_det.add_argument("--seed", type=int, default=42)
    p_det.add_argument("--frames", type=int, default=180)

    p_fuzz = sub.add_parser("fuzz")
    p_fuzz.add_argument("--project", type=Path, default=None)
    p_fuzz.add_argument("--seeds", type=int, default=4)
    p_fuzz.add_argument("--frames", type=int, default=150)

    p_feel = sub.add_parser("feel")
    p_feel.add_argument("--project", type=Path, default=None)
    p_feel.add_argument("--frames", type=int, default=90)

    p_shot = sub.add_parser("screenshot")
    p_shot.add_argument("--project", type=Path, default=None)
    p_shot.add_argument("--frame", type=int, default=30)
    p_shot.add_argument("--out", type=Path, default=None)

    p_fs = sub.add_parser("filmstrip")
    p_fs.add_argument("--project", type=Path, default=None)
    p_fs.add_argument("--frames", type=int, default=90)
    p_fs.add_argument("--every", type=int, default=30)
    p_fs.add_argument("--out-dir", type=Path, default=None)

    p_aud = sub.add_parser("audio-proof")
    p_aud.add_argument("--project", type=Path, default=None)
    p_aud.add_argument("--out", type=Path, default=None)

    p_save = sub.add_parser("save-proof")
    p_save.add_argument("--project", type=Path, default=None)

    p_story = sub.add_parser("story-proof")
    p_story.add_argument("--project", type=Path, default=None)
    p_story.add_argument("--story", type=Path, default=None)

    p_crit = sub.add_parser("playtest-critic")
    p_crit.add_argument("--project", type=Path, default=None)
    p_crit.add_argument("--vlm", action="store_true")

    p_cook = sub.add_parser("cook-verify")
    p_cook.add_argument("--project", type=Path, default=None)

    p_sess = sub.add_parser("session")
    p_sess.add_argument("--project", type=Path, default=None)
    p_sess.add_argument("--commands", default=None)
    p_sess.add_argument("--checkpoint", default=None)
    p_sess.add_argument("--replay", type=Path, default=None)

    p_ver = sub.add_parser("verify")
    p_ver.add_argument("--project", type=Path, default=None)
    p_ver.add_argument("--fast", action="store_true")
    p_ver.add_argument("--full", action="store_true")
    p_ver.add_argument("--json", action="store_true", dest="as_json")

    p_les = sub.add_parser("lessons")
    p_les.add_argument("--project", type=Path, default=None)
    p_les.add_argument("--add", default=None)
    p_les.add_argument("--global", action="store_true", dest="show_global")

    p_pt = sub.add_parser("playtest")
    p_pt.add_argument("action", choices=["record", "compare"])
    p_pt.add_argument("--project", type=Path, default=None)
    p_pt.add_argument("--note", default="")
    p_pt.add_argument("--outcome", choices=["pass", "fail"], default="pass")
    p_pt.add_argument("--input", default="kb", dest="input_dev")

    p_bench = sub.add_parser("benchmark-oneshot")
    p_bench.add_argument("--out-dir", type=Path, default=None)

    args = parser.parse_args()
    proj = _project_root(getattr(args, "project", None) or getattr(args, "project_dir", None))

    if args.cmd == "init":
        res = cmd_init(proj, args.name, args.genre)
    elif args.cmd == "context":
        res = cmd_context(proj)
    elif args.cmd == "gate":
        res = cmd_gate(proj)
    elif args.cmd == "run":
        res = cmd_run(proj, frames=args.frames, seed=args.seed, input_file=args.input, shot_path=args.shot, shot_frame=args.shot_frame, audio_path=args.audio, gpu=args.gpu)
    elif args.cmd == "scenario":
        res = cmd_scenario(proj, args.target)
    elif args.cmd == "determinism":
        res = cmd_determinism(proj, seed=args.seed, frames=args.frames)
    elif args.cmd == "fuzz":
        res = cmd_fuzz(proj, seeds=args.seeds, frames=args.frames)
    elif args.cmd == "feel":
        res = cmd_feel(proj, frames=args.frames)
    elif args.cmd == "screenshot":
        res = cmd_screenshot(proj, frame=args.frame, out_path=args.out)
    elif args.cmd == "filmstrip":
        res = cmd_filmstrip(proj, frames=args.frames, every=args.every, out_dir=args.out_dir)
    elif args.cmd == "audio-proof":
        res = cmd_audio_proof(proj, out_path=args.out)
    elif args.cmd == "save-proof":
        res = cmd_save_proof(proj)
    elif args.cmd == "story-proof":
        res = cmd_story_proof(proj, story_arg=args.story)
    elif args.cmd == "playtest-critic":
        res = cmd_playtest_critic(proj, use_vlm=args.vlm)
    elif args.cmd == "cook-verify":
        res = cmd_cook_verify(proj)
    elif args.cmd == "session":
        res = cmd_session(proj, args.commands, args.checkpoint, args.replay)
    elif args.cmd == "verify":
        res = cmd_verify(proj, full=bool(args.full or not args.fast))
    elif args.cmd == "lessons":
        if args.add:
            res = {"ok": True, "added": append_lesson(proj, args.add, source="manual")}
        else:
            res = {"ok": True, "global_lessons": load_global_lessons(20)}
    elif args.cmd == "playtest":
        res = cmd_playtest(proj, args.action, args.note, args.outcome, args.input_dev)
    elif args.cmd == "benchmark-oneshot":
        res = cmd_benchmark_oneshot(args.out_dir)
    else:
        return 1

    print(json.dumps(res, indent=2))
    return 0 if res.get("ok", True) else 1


if __name__ == "__main__":
    sys.exit(main())
