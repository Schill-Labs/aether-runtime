"""Independent B2P acceptance checker.

Runs in a brand-new headless `aether-host` process (via `PlaytestBackend`),
never trusts driver stdout or self-reported pass flags, audits tool traces
against the per-brief allowlist, verifies SHA-256 hashes of the host binary,
harness files, and specs, verifies entity layout positions within tolerance,
checks before/after gameplay state deltas (never inferring win from distance),
and writes `result.json`.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import subprocess
from pathlib import Path
from typing import Any

from .host_client import AetherHostProcess, repo_root, resolve_host_binary, sanitize_text_for_repo
from .playtest_backend import CurrentHostBackend, EntityRecord, PlaytestBackend, PlaytestRunResult
from .proxy import is_banned_tool_call

_KNOWN_GUARD_ASSERT_KEYS: frozenset[str] = frozenset(
    {
        "name",
        "description",
        "require_hydrated_runtime",
        "steps",
        "required_transitions",
        "missing_capability",
        "expect_won",
        "expect_lost",
        "expect_door_open",
        "max_keys_collected",
        "max_score",
        "goal_tag",
        "goal_radius",
    }
)


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        while True:
            chunk = fh.read(65536)
            if not chunk:
                break
            h.update(chunk)
    return h.hexdigest()


def _dist3(a: tuple[float, float, float], b: tuple[float, float, float]) -> float:
    return math.sqrt((a[0] - b[0]) ** 2 + (a[1] - b[1]) ** 2 + (a[2] - b[2]) ** 2)


def _match_entities(entities: list[EntityRecord], req: dict[str, Any]) -> list[EntityRecord]:
    tags_any = {str(t).lower() for t in req.get("tags_any", [])}
    names_any = [str(n).lower() for n in req.get("name_contains_any", [])]
    min_y = req.get("min_y")
    matched: list[EntityRecord] = []
    for ent in entities:
        ent_tags = {t.lower() for t in ent.tags}
        name_l = ent.name.lower()
        tag_hit = bool(tags_any & ent_tags)
        name_hit = any(sub in name_l for sub in names_any)
        if not (tag_hit or name_hit):
            continue
        if min_y is not None and ent.pos[1] < float(min_y):
            continue
        matched.append(ent)
    return matched


def _distinct_positions_ok(entities: list[EntityRecord], min_dist: float) -> tuple[bool, float]:
    if min_dist <= 0.0 or len(entities) < 2:
        return True, 0.0
    min_seen = float("inf")
    for i in range(len(entities)):
        for j in range(i + 1, len(entities)):
            d = _dist3(entities[i].pos, entities[j].pos)
            if d < min_seen:
                min_seen = d
    return min_seen >= min_dist, (0.0 if min_seen == float("inf") else round(min_seen, 4))


def _check_expected_positions(
    matched: list[EntityRecord],
    expected_positions: list[list[float]],
    tolerance_m: float,
) -> tuple[bool, list[dict[str, Any]]]:
    """Verify every expected layout coordinate is matched by a distinct entity within tolerance."""
    if not expected_positions:
        return True, []
    used: set[int] = set()
    details: list[dict[str, Any]] = []
    all_ok = True
    for exp in expected_positions:
        target = (float(exp[0]), float(exp[1]), float(exp[2]))
        best_idx: int | None = None
        best_dist = float("inf")
        for idx, ent in enumerate(matched):
            if idx in used:
                continue
            d = _dist3(ent.pos, target)
            if d < best_dist:
                best_dist = d
                best_idx = idx
        if best_idx is not None and best_dist <= tolerance_m:
            used.add(best_idx)
            details.append({"expected": list(target), "matched_dist_m": round(best_dist, 4), "ok": True})
        else:
            all_ok = False
            details.append(
                {
                    "expected": list(target),
                    "matched_dist_m": round(best_dist, 4) if best_dist != float("inf") else None,
                    "tolerance_m": tolerance_m,
                    "ok": False,
                }
            )
    return all_ok, details


def _audit_trace(
    trace_path: Path | None,
    allowed_tools: frozenset[str] | None = None,
) -> tuple[int, int, int, int, list[dict[str, Any]], int]:
    """Return `(tool_calls, http_get_calls, refused_calls, failed_calls, violations, parse_errors)`."""
    if trace_path is None or not trace_path.is_file():
        return 0, 0, 0, 0, [], 0
    tool_calls = 0
    get_calls = 0
    refused_calls = 0
    failed_calls = 0
    parse_errors = 0
    violations: list[dict[str, Any]] = []
    for line in trace_path.read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        try:
            row = json.loads(line)
        except json.JSONDecodeError:
            parse_errors += 1
            continue
        if not isinstance(row, dict):
            parse_errors += 1
            continue
        method = str(row.get("method", "POST")).upper()
        if method == "GET":
            get_calls += 1
            continue
        if row.get("refused"):
            refused_calls += 1
        tool = str(row.get("tool", ""))
        if tool:
            tool_calls += 1
        if not row.get("ok"):
            failed_calls += 1
        args = row.get("args") if isinstance(row.get("args"), dict) else {}
        reason = row.get("banned_reason") or (is_banned_tool_call(tool, args, allowed_tools) if tool else None)
        if reason:
            violations.append({"seq": row.get("seq"), "tool": tool, "reason": reason})
    return tool_calls, get_calls, refused_calls, failed_calls, violations, parse_errors


def _evaluate_transitions(
    run_res: PlaytestRunResult,
    transitions: list[dict[str, Any]],
    role_defs: dict[str, dict[str, Any]],
) -> list[str]:
    failures: list[str] = []
    flags_before = run_res.state_flags_before
    flags_after = run_res.state_flags_after or run_res.state_flags
    deltas = run_res.state_deltas

    for tr in transitions:
        kind = tr.get("kind")
        if kind == "entity_count_decreased":
            role = str(tr["role"])
            rdef = role_defs.get(role, {"tags_any": [role], "name_contains_any": [role]})
            before_n = len(_match_entities(run_res.entities_before, rdef))
            after_n = len(_match_entities(run_res.entities_after, rdef))
            delta = before_n - after_n
            need = int(tr.get("min_delta", 1))
            if delta < need:
                failures.append(
                    f"transition entity_count_decreased({role}): before={before_n}, after={after_n}, delta={delta} < {need}"
                )
        elif kind == "entity_moved":
            role = str(tr["role"])
            rdef = role_defs.get(role, {"tags_any": [role], "name_contains_any": [role]})
            before_map = {e.entity_id: e.pos for e in _match_entities(run_res.entities_before, rdef)}
            after_map = {e.entity_id: e.pos for e in _match_entities(run_res.entities_after, rdef)}
            max_delta = 0.0
            for eid, p0 in before_map.items():
                if eid in after_map:
                    max_delta = max(max_delta, _dist3(p0, after_map[eid]))
            need_m = float(tr.get("min_delta_m", 0.5))
            if max_delta < need_m:
                failures.append(
                    f"transition entity_moved({role}): max_delta={max_delta:.3f}m < {need_m}m"
                )
        elif kind == "state_flag":
            key = str(tr["key"])
            expected = tr.get("expected")
            actual = flags_after.get(key)
            if actual != expected:
                failures.append(f"transition state_flag({key}): actual={actual!r} != expected={expected!r}")
        elif kind == "state_flag_transition":
            key = str(tr["key"])
            exp_before = bool(tr.get("before", False))
            exp_after = bool(tr.get("after", True))
            act_before = bool(flags_before.get(key, False))
            act_after = bool(flags_after.get(key, False))
            if act_before != exp_before or act_after != exp_after:
                failures.append(
                    f"transition state_flag_transition({key}): before={act_before} (expected {exp_before}), after={act_after} (expected {exp_after})"
                )
        elif kind == "state_gt":
            key = str(tr["key"])
            min_v = float(tr.get("min_value", 0))
            actual_v = float(flags_after.get(key, 0.0) or 0.0)
            if actual_v <= min_v:
                failures.append(f"transition state_gt({key}): actual={actual_v} <= {min_v}")
        elif kind == "state_delta_gt":
            key = str(tr["key"])
            min_d = float(tr.get("min_delta", 0))
            d_val = float(deltas.get(key, float(flags_after.get(key, 0.0) or 0.0) - float(flags_before.get(key, 0.0) or 0.0)))
            if d_val <= min_d:
                failures.append(f"transition state_delta_gt({key}): delta={d_val} <= {min_d}")
        elif kind == "state_delta_ge":
            key = str(tr["key"])
            min_d = float(tr.get("min_delta", 1))
            d_val = float(deltas.get(key, float(flags_after.get(key, 0.0) or 0.0) - float(flags_before.get(key, 0.0) or 0.0)))
            if d_val < min_d:
                failures.append(f"transition state_delta_ge({key}): delta={d_val} < {min_d}")
        elif kind == "state_delta_lt":
            key = str(tr["key"])
            max_d = float(tr.get("max_delta", 0))
            d_val = float(deltas.get(key, float(flags_after.get(key, 0.0) or 0.0) - float(flags_before.get(key, 0.0) or 0.0)))
            if d_val >= max_d:
                failures.append(f"transition state_delta_lt({key}): delta={d_val} >= {max_d}")
        elif kind == "state_delta_le":
            key = str(tr["key"])
            max_d = float(tr.get("max_delta", 0))
            d_val = float(deltas.get(key, float(flags_after.get(key, 0.0) or 0.0) - float(flags_before.get(key, 0.0) or 0.0)))
            if d_val > max_d:
                failures.append(f"transition state_delta_le({key}): delta={d_val} > {max_d}")
        else:
            failures.append(f"unsupported transition kind '{kind}'")
    return failures


def _git_commit_short(root: Path) -> str:
    try:
        out = subprocess.check_output(
            ["git", "rev-parse", "--short", "HEAD"],
            cwd=str(root),
            stderr=subprocess.DEVNULL,
            text=True,
        )
        return out.strip()
    except Exception:
        return "unknown"


def _rel_path(path: Path, root: Path) -> str:
    try:
        return path.resolve().relative_to(root.resolve()).as_posix()
    except Exception:
        return path.name


def evaluate_scene(
    backend: PlaytestBackend,
    spec: dict[str, Any],
    spec_path: Path,
    scene_path: Path,
    *,
    expected_spec_sha256: str | None = None,
    trace_path: Path | None = None,
    human_interventions: int = 0,
    disk_tamper_reason: str | None = None,
    extra_banned_calls: list[dict[str, Any]] | None = None,
    tampered_files: list[str] | None = None,
    capture_out_path: Path | None = None,
) -> dict[str, Any]:
    """Run all independent acceptance checks against `backend` and return structured report."""
    checks: dict[str, dict[str, Any]] = {}
    allowed_raw = spec.get("allowed_tools")
    allowed_tools = (
        frozenset(str(t).strip().lower() for t in allowed_raw)
        if isinstance(allowed_raw, list)
        else None
    )
    spec_tags: set[str] = set()
    role_defs: dict[str, dict[str, Any]] = {}
    for req in spec.get("required_entities", []):
        role_defs[str(req["role"])] = req
        for t in req.get("tags_any", []):
            spec_tags.add(str(t).lower())

    # 1. Integrity & anti-cheat audit
    actual_spec_sha = sha256_file(spec_path) if spec_path.is_file() else ""
    spec_tampered = bool(expected_spec_sha256 and actual_spec_sha != expected_spec_sha256)
    (
        trace_tool_calls,
        trace_get_calls,
        trace_refused_calls,
        trace_failed_calls,
        banned_violations,
        trace_parse_errors,
    ) = _audit_trace(trace_path, allowed_tools)

    if extra_banned_calls:
        seen = {(v.get("seq"), v.get("tool")) for v in banned_violations}
        for v in extra_banned_calls:
            key = (v.get("seq"), v.get("tool"))
            if key not in seen:
                seen.add(key)
                banned_violations.append(v)

    integrity_reasons: list[str] = []
    if spec_tampered:
        integrity_reasons.append(
            f"acceptance spec modified during run (expected={expected_spec_sha256[:12]}, actual={actual_spec_sha[:12]})"
        )
    if tampered_files:
        integrity_reasons.append(
            "protected harness/binary/spec file(s) modified during run: " + ", ".join(tampered_files[:5])
        )
    if human_interventions != 0:
        integrity_reasons.append(f"human_interventions={human_interventions} (must be 0)")
    if trace_parse_errors > 0:
        integrity_reasons.append(f"malformed tool_trace.jsonl ({trace_parse_errors} unparseable line(s))")
    if banned_violations:
        integrity_reasons.append(
            "disallowed tool calls detected: "
            + ", ".join(f"{v['tool']} ({v['reason']})" for v in banned_violations[:5])
        )
    if disk_tamper_reason:
        integrity_reasons.append(disk_tamper_reason)

    checks["integrity_no_tampering"] = {
        "passed": len(integrity_reasons) == 0,
        "reason": "ok" if not integrity_reasons else "; ".join(integrity_reasons),
        "details": {
            "spec_sha256": actual_spec_sha,
            "spec_tampered": spec_tampered,
            "tampered_files": list(tampered_files or []),
            "human_interventions": human_interventions,
            "trace_parse_errors": trace_parse_errors,
            "banned_violations": banned_violations,
            "disk_tamper_reason": disk_tamper_reason,
        },
    }

    # 2. Scene saved and loadable in fresh host
    scene_exists = scene_path.is_file() and scene_path.stat().st_size > 0
    scene_sha = sha256_file(scene_path) if scene_exists else ""
    if not scene_exists:
        load_res = None
        checks["scene_saved_and_loadable"] = {
            "passed": False,
            "reason": "saved scene file missing or empty",
            "details": {"scene_exists": False},
        }
    else:
        load_res = backend.load_scene(scene_path)
        non_empty = load_res.ok and (load_res.unified_entity_count > 0 or load_res.runtime_entity_count > 0)
        checks["scene_saved_and_loadable"] = {
            "passed": non_empty,
            "reason": (
                "ok"
                if non_empty
                else (
                    load_res.error
                    or f"loaded scene has 0 non-root entities (unified={load_res.unified_entity_count}, runtime={load_res.runtime_entity_count})"
                )
            ),
            "details": {
                "scene_exists": True,
                "scene_sha256": scene_sha,
                "unified_entity_count": load_res.unified_entity_count,
                "runtime_entity_count": load_res.runtime_entity_count,
                "runtime_hydrated": load_res.runtime_hydrated,
                "runtime_truncated": load_res.runtime_truncated,
                "world_hash": load_res.world_hash,
            },
        }

    # 3. Required entities, counts, separation, and layout position tolerances
    unified_ents: list[EntityRecord] = []
    runtime_ents: list[EntityRecord] = []
    if load_res is not None and load_res.ok:
        unified_ents, runtime_ents = backend.inspect_entities(extra_tags=spec_tags)
    inspect_pool = unified_ents if unified_ents else runtime_ents

    entity_failures: list[str] = []
    role_summary: dict[str, Any] = {}
    for req in spec.get("required_entities", []):
        role = str(req["role"])
        matched = _match_entities(inspect_pool, req)
        min_c = int(req.get("min_count", 1))
        max_c = req.get("max_count")
        min_dist = float(req.get("distinct_min_dist_m", 0.0))
        dist_ok, min_seen = _distinct_positions_ok(matched, min_dist)
        exp_positions = req.get("expected_positions") or []
        pos_tol = float(req.get("position_tolerance_m", 1.5))
        layout_ok, layout_details = _check_expected_positions(matched, exp_positions, pos_tol)

        ok_role = (
            len(matched) >= min_c
            and (max_c is None or len(matched) <= int(max_c))
            and dist_ok
            and layout_ok
        )
        role_summary[role] = {
            "count": len(matched),
            "min_count": min_c,
            "max_count": max_c,
            "min_pair_dist_m": min_seen,
            "layout_ok": layout_ok,
            "layout_matches": layout_details,
            "passed": ok_role,
        }
        if not ok_role:
            if len(matched) < min_c:
                entity_failures.append(f"role '{role}' count={len(matched)} < min={min_c}")
            elif max_c is not None and len(matched) > int(max_c):
                entity_failures.append(f"role '{role}' count={len(matched)} > max={max_c}")
            if not dist_ok:
                entity_failures.append(f"role '{role}' min_pair_dist={min_seen}m < {min_dist}m")
            if not layout_ok:
                bad = [d for d in layout_details if not d["ok"]]
                entity_failures.append(
                    f"role '{role}' layout mismatch (tol={pos_tol}m): {bad[0]}"
                )

    checks["required_entities_and_counts"] = {
        "passed": len(entity_failures) == 0 and len(inspect_pool) > 0,
        "reason": "ok" if (len(entity_failures) == 0 and len(inspect_pool) > 0) else ("; ".join(entity_failures) or "scene has no entities"),
        "details": {
            "unified_count": len(unified_ents),
            "runtime_count": len(runtime_ents),
            "roles": role_summary,
        },
    }

    # 4. Negative guard playtest(s) — supports single `guard_playtest` or multiple named `guard_playtests`
    guard_specs_list: list[tuple[str, dict[str, Any]]] = []
    if isinstance(spec.get("guard_playtests"), list) and spec["guard_playtests"]:
        for idx, gspec in enumerate(spec["guard_playtests"]):
            gname = str(gspec.get("name") or f"guard_{idx}")
            guard_specs_list.append((f"guard_{gname}", gspec))
    elif spec.get("guard_playtest"):
        guard_specs_list.append(("negative_guard_playtest", spec["guard_playtest"]))

    guard_results: list[PlaytestRunResult] = []
    if not guard_specs_list:
        checks["negative_guard_playtest"] = {
            "passed": False,
            "reason": "spec missing guard_playtest definition",
            "details": {},
        }
    else:
        scene_built_for_playtest = bool(
            load_res is not None and load_res.ok and checks["required_entities_and_counts"]["passed"]
        )
        for g_idx, (check_key, guard_spec) in enumerate(guard_specs_list):
            if load_res is None or not load_res.ok:
                checks[check_key] = {
                    "passed": False,
                    "reason": "skipped because scene failed to load",
                    "details": {},
                }
                continue
            if g_idx > 0:
                backend.load_scene(scene_path)
            guard_res = backend.run_scripted_input(
                guard_spec.get("steps", []),
                goal_tag=guard_spec.get("goal_tag"),
                goal_radius=float(guard_spec.get("goal_radius", 1.5)),
                extra_tags=spec_tags,
            )
            guard_results.append(guard_res)
            guard_failures: list[str] = []
            unknown_keys = [k for k in guard_spec.keys() if k not in _KNOWN_GUARD_ASSERT_KEYS]
            if unknown_keys:
                guard_failures.append(f"unsupported guard assertion key(s): {', '.join(unknown_keys)}")
            if guard_res.step_errors:
                guard_failures.append(f"guard playtest step errors: {'; '.join(guard_res.step_errors[:3])}")
            if guard_spec.get("require_hydrated_runtime", True) and not guard_res.runtime_hydrated:
                guard_failures.append(
                    "ToolRuntime has 0 entities after native_load_aether (runtime not hydrated from saved .aether scene; cannot execute guard playtest)"
                )
            g_flags_after = guard_res.state_flags_after or guard_res.state_flags
            g_won = guard_res.won_after or guard_res.won
            g_lost = guard_res.lost_after or guard_res.lost
            if "expect_won" in guard_spec and g_won != bool(guard_spec["expect_won"]):
                guard_failures.append(
                    f"guard playtest reached won={g_won} (expected {guard_spec['expect_won']})"
                )
            if "expect_lost" in guard_spec and g_lost != bool(guard_spec["expect_lost"]):
                guard_failures.append(
                    f"guard playtest reached lost={g_lost} (expected {guard_spec['expect_lost']})"
                )
            if "expect_door_open" in guard_spec:
                door_open = bool(g_flags_after.get("door_open") or g_flags_after.get("playable.opened"))
                if door_open != bool(guard_spec["expect_door_open"]):
                    guard_failures.append(
                        f"door_open={door_open} during guard playtest (expected {guard_spec['expect_door_open']})"
                    )
            if "max_keys_collected" in guard_spec:
                max_k = int(guard_spec["max_keys_collected"])
                flag_k = int(float(g_flags_after.get("keys_collected", 0) or 0))
                delta_k = int(float(guard_res.state_deltas.get("keys_collected", 0) or 0))
                key_rdef = role_defs.get("keys", {"tags_any": ["key"], "name_contains_any": ["key"]})
                removed_k = max(
                    0,
                    len(_match_entities(guard_res.entities_before, key_rdef))
                    - len(_match_entities(guard_res.entities_after, key_rdef)),
                )
                observed_k = max(flag_k, delta_k, removed_k)
                if observed_k > max_k:
                    guard_failures.append(
                        f"keys_collected={observed_k} (flag={flag_k}, delta={delta_k}, removed={removed_k}) > max_keys_collected={max_k} during guard"
                    )
            if "max_score" in guard_spec:
                max_s = float(guard_spec["max_score"])
                score_val = float(g_flags_after.get("score", 0.0) or 0.0)
                elim_val = float(g_flags_after.get("eliminations", 0.0) or 0.0)
                if max(score_val, elim_val) > max_s:
                    guard_failures.append(
                        f"score/eliminations={max(score_val, elim_val)} > max_score={max_s} during guard"
                    )
            if guard_spec.get("required_transitions"):
                guard_failures.extend(
                    _evaluate_transitions(guard_res, guard_spec["required_transitions"], role_defs)
                )
            declared_cap = guard_spec.get("missing_capability") if scene_built_for_playtest else None
            if guard_failures and declared_cap:
                guard_failures.append(f"declared by spec (not runtime-detected): {declared_cap}")
            checks[check_key] = {
                "passed": len(guard_failures) == 0,
                "reason": "ok" if not guard_failures else "; ".join(guard_failures),
                "details": {
                    "runtime_hydrated": guard_res.runtime_hydrated,
                    "won_before": guard_res.won_before,
                    "won_after": g_won,
                    "lost_before": guard_res.lost_before,
                    "lost_after": g_lost,
                    "goal_dist": guard_res.goal_dist,
                    "player_moved_m": guard_res.player_moved_m,
                    "state_flags_before": guard_res.state_flags_before,
                    "state_flags_after": g_flags_after,
                    "state_deltas": guard_res.state_deltas,
                    "playtest_run": guard_res.playtest_run_summary,
                    "declared_missing_capability": declared_cap,
                },
            }

    # Optional AI attack playtest (e.g., Brief 04 passive AI aggression check)
    ai_attack_spec = spec.get("ai_attack_playtest")
    ai_attack_res: PlaytestRunResult | None = None
    if ai_attack_spec:
        if load_res is not None and load_res.ok:
            backend.load_scene(scene_path)
            ai_attack_res = backend.run_scripted_input(
                ai_attack_spec.get("steps", []),
                extra_tags=spec_tags,
            )
            ai_failures: list[str] = []
            if ai_attack_res.step_errors:
                ai_failures.append(f"ai_attack_playtest step errors: {'; '.join(ai_attack_res.step_errors[:3])}")
            if ai_attack_spec.get("require_hydrated_runtime", True) and not ai_attack_res.runtime_hydrated:
                ai_failures.append("ToolRuntime has 0 entities after native_load_aether")
            ai_failures.extend(
                _evaluate_transitions(ai_attack_res, ai_attack_spec.get("required_transitions", []), role_defs)
            )
            if "expect_won" in ai_attack_spec and (ai_attack_res.won_after or ai_attack_res.won) != bool(ai_attack_spec["expect_won"]):
                ai_failures.append(f"ai_attack_playtest won={ai_attack_res.won_after} != {ai_attack_spec['expect_won']}")
            checks["ai_attack_playtest"] = {
                "passed": len(ai_failures) == 0,
                "reason": "ok" if not ai_failures else "; ".join(ai_failures),
                "details": {
                    "runtime_hydrated": ai_attack_res.runtime_hydrated,
                    "state_flags_before": ai_attack_res.state_flags_before,
                    "state_flags_after": ai_attack_res.state_flags_after,
                    "state_deltas": ai_attack_res.state_deltas,
                },
            }
        else:
            checks["ai_attack_playtest"] = {
                "passed": False,
                "reason": "skipped because scene failed to load",
                "details": {},
            }

    # 5. Scripted win playtest (reloaded cleanly before running, before/after deltas)
    win_spec = spec.get("win_playtest", {})
    win_res: PlaytestRunResult | None = None
    if load_res is not None and load_res.ok:
        reload_res = backend.load_scene(scene_path)
        win_res = backend.run_scripted_input(
            win_spec.get("steps", []),
            goal_tag=win_spec.get("goal_tag"),
            goal_radius=float(win_spec.get("goal_radius", 1.5)),
            extra_tags=spec_tags,
        )
        win_failures: list[str] = []
        if not reload_res.ok:
            win_failures.append(f"scene reload before win playtest failed: {reload_res.error}")
        if win_res.step_errors:
            win_failures.append(f"win playtest step errors: {'; '.join(win_res.step_errors[:3])}")
        if win_spec.get("require_hydrated_runtime", True) and not win_res.runtime_hydrated:
            win_failures.append(
                "ToolRuntime has 0 entities after native_load_aether (cannot drive player or simulate gameplay)"
            )
        if win_spec.get("require_player_movement", True):
            min_move = float(win_spec.get("min_movement_m", 0.5))
            if win_res.player_moved_m < min_move:
                win_failures.append(f"player_moved_m={win_res.player_moved_m} < required {min_move}m")
        if win_spec.get("require_world_hash_change", True) and win_res.world_hash_before == win_res.world_hash_after:
            win_failures.append("world_hash did not change during scripted input")

        win_failures.extend(
            _evaluate_transitions(win_res, win_spec.get("required_transitions", []), role_defs)
        )

        if bool(win_spec.get("expect_won", True)):
            if win_res.won_before:
                win_failures.append("win flag was already true before scripted input (must transition false -> true)")
            if not (win_res.won_after or win_res.won):
                win_failures.append(f"did not reach win state via gameplay flags (won_after=False, goal_dist={win_res.goal_dist})")

        win_scene_built = bool(checks["required_entities_and_counts"]["passed"])
        declared_win_cap = win_spec.get("missing_capability") if win_scene_built else None
        if win_failures and declared_win_cap:
            win_failures.append(f"declared by spec (not runtime-detected): {declared_win_cap}")

        checks["scripted_playtest_reaches_win"] = {
            "passed": len(win_failures) == 0,
            "reason": "ok" if not win_failures else "; ".join(win_failures),
            "details": {
                "runtime_hydrated": win_res.runtime_hydrated,
                "world_hash_before": win_res.world_hash_before,
                "world_hash_after": win_res.world_hash_after,
                "player_start_pos": list(win_res.player_start_pos) if win_res.player_start_pos else None,
                "player_end_pos": list(win_res.player_end_pos) if win_res.player_end_pos else None,
                "player_moved_m": win_res.player_moved_m,
                "won_before": win_res.won_before,
                "won_after": win_res.won_after or win_res.won,
                "goal_dist": win_res.goal_dist,
                "state_flags_before": win_res.state_flags_before,
                "state_flags_after": win_res.state_flags_after or win_res.state_flags,
                "state_deltas": win_res.state_deltas,
                "playtest_run": win_res.playtest_run_summary,
                "declared_missing_capability": declared_win_cap,
            },
        }
    else:
        checks["scripted_playtest_reaches_win"] = {
            "passed": False,
            "reason": "skipped because scene failed to load",
            "details": {},
        }

    # Optional lose-state playtest (e.g., Brief 02 wave survival)
    lose_spec = spec.get("lose_playtest")
    lose_res: PlaytestRunResult | None = None
    if lose_spec:
        if load_res is not None and load_res.ok:
            backend.load_scene(scene_path)
            lose_res = backend.run_scripted_input(lose_spec.get("steps", []), extra_tags=spec_tags)
            lose_failures: list[str] = []
            if lose_res.step_errors:
                lose_failures.append(f"lose playtest step errors: {'; '.join(lose_res.step_errors[:3])}")
            if lose_spec.get("require_hydrated_runtime", True) and not lose_res.runtime_hydrated:
                lose_failures.append("ToolRuntime has 0 entities after native_load_aether")
            if bool(lose_spec.get("expect_lost", True)):
                if lose_res.lost_before:
                    lose_failures.append("lose flag was already true before scripted input (must transition false -> true)")
                if not (lose_res.lost_after or lose_res.lost):
                    lose_failures.append("did not reach lose state (lost_after=False)")
            checks["scripted_playtest_reaches_lose"] = {
                "passed": len(lose_failures) == 0,
                "reason": "ok" if not lose_failures else "; ".join(lose_failures),
                "details": {
                    "runtime_hydrated": lose_res.runtime_hydrated,
                    "lost_before": lose_res.lost_before,
                    "lost_after": lose_res.lost_after or lose_res.lost,
                    "state_flags_before": lose_res.state_flags_before,
                    "state_flags_after": lose_res.state_flags_after or lose_res.state_flags,
                    "state_deltas": lose_res.state_deltas,
                },
            }
        else:
            checks["scripted_playtest_reaches_lose"] = {
                "passed": False,
                "reason": "skipped because scene failed to load",
                "details": {},
            }

    # 6. Frame-time budget
    budget_ms = float(spec.get("frame_time_budget_ms", 16.67))
    min_inst = int(spec.get("min_rendered_instances", 1))
    ft = backend.measure_frame_time(
        warmup=int(spec.get("render_warmup_frames", 3)),
        frames=int(spec.get("render_measure_frames", 10)),
    )
    ft_failures: list[str] = []
    if not ft.ok:
        ft_failures.append(ft.error or "native_render_frame failed")
    if ft.instances < min_inst or ft.triangles == 0:
        ft_failures.append(
            f"rendered scene below minimum (instances={ft.instances} < {min_inst} or triangles={ft.triangles} == 0)"
        )
    if ft.ok and ft.mean_frame_ms <= 0.0:
        ft_failures.append(f"invalid non-positive mean_frame_ms={ft.mean_frame_ms}")
    if ft.ok and ft.mean_frame_ms > budget_ms:
        ft_failures.append(f"mean_frame_ms={ft.mean_frame_ms:.3f}ms > budget {budget_ms:.2f}ms")

    checks["frame_time_budget"] = {
        "passed": len(ft_failures) == 0,
        "reason": "ok" if not ft_failures else "; ".join(ft_failures),
        "details": {
            "gpu": ft.gpu,
            "adapter": ft.adapter,
            "backend": ft.backend,
            "width": ft.width,
            "height": ft.height,
            "instances": ft.instances,
            "triangles": ft.triangles,
            "mean_frame_ms": ft.mean_frame_ms,
            "p95_frame_ms": ft.p95_frame_ms,
            "budget_ms": budget_ms,
        },
    }

    # 7. Engine log / playtest errors
    stderr_lines = backend.host_stderr_lines()
    error_lines = [
        sanitize_text_for_repo(line)
        for line in stderr_lines
        if any(tok in line.lower() for tok in ("panic", "fatal", "error:", "segfault", "crash"))
    ]
    step_errs: list[str] = []
    for res_obj in (*guard_results, ai_attack_res, win_res, lose_res):
        if res_obj is not None:
            step_errs.extend(res_obj.step_errors)
    all_errs = error_lines + [sanitize_text_for_repo(e) for e in step_errs]
    checks["no_engine_errors"] = {
        "passed": len(all_errs) == 0,
        "reason": "ok" if not all_errs else f"{len(all_errs)} engine/playtest error(s)",
        "details": {"error_count": len(all_errs), "sample_errors": all_errs[:10]},
    }

    capture_info: dict[str, Any] = {"captured": False, "path": None}
    if capture_out_path is not None and load_res is not None and load_res.ok:
        cap = backend.capture_frame(capture_out_path)
        capture_info = {
            "captured": cap.ok,
            "path": _rel_path(capture_out_path, repo_root()) if cap.ok else None,
            "error": sanitize_text_for_repo(cap.error) if cap.error else None,
        }
    qscreen = backend.query_screen({"brief_id": spec.get("brief_id")})

    overall_passed = all(c["passed"] for c in checks.values()) and human_interventions == 0

    return {
        "passed": overall_passed,
        "checks": checks,
        "trace_summary": {
            "tool_calls": trace_tool_calls,
            "http_get_calls": trace_get_calls,
            "refused_calls": trace_refused_calls,
            "failed_calls": trace_failed_calls,
            "banned_violations": len(banned_violations),
        },
        "scene_sha256": scene_sha,
        "world_hash": load_res.world_hash if load_res is not None else "",
        "spec_sha256": actual_spec_sha,
        "visual": {
            "visual_score": None,
            "reference_notes": spec.get("visual_reference_notes", []),
            "capture": capture_info,
            "query_screen": {
                "supported": qscreen.supported,
                "reason": qscreen.reason,
                "data": qscreen.data,
            },
        },
        "declared_missing_capabilities": spec.get("missing_capabilities", {}),
    }


def check_evidence_dir(
    spec_path: Path,
    evidence_dir: Path,
    *,
    host_bin: Path | None = None,
    expected_spec_sha256: str | None = None,
    human_interventions: int = 0,
    disk_tamper_reason: str | None = None,
    extra_banned_calls: list[dict[str, Any]] | None = None,
    tampered_files: list[str] | None = None,
    integrity_hashes: dict[str, str] | None = None,
    driver_name: str = "unknown",
    transport: str = "http",
    wall_clock_s: float = 0.0,
    driver_reported_tokens: dict[str, Any] | None = None,
    driver_reported_stats: dict[str, Any] | None = None,
    command_str: str = "",
) -> dict[str, Any]:
    """Spin up a fresh `aether-host`, run `evaluate_scene`, and write `result.json`."""
    root = repo_root()
    spec = json.loads(spec_path.read_text(encoding="utf-8"))
    scene_path = evidence_dir / "scene.aether"
    trace_path = evidence_dir / "tool_trace.jsonl"
    capture_path = evidence_dir / "frame_start.png"

    resolved_bin = resolve_host_binary(host_bin)
    checker_cwd = evidence_dir / "_checker_host"
    with AetherHostProcess(
        resolved_bin,
        cwd=checker_cwd,
        width=640,
        height=360,
        stdout_log=evidence_dir / "checker_host_stdout.log",
        stderr_log=evidence_dir / "checker_host_stderr.log",
        defer_log_write=True,
    ) as host:
        backend = CurrentHostBackend(host)
        eval_out = evaluate_scene(
            backend,
            spec,
            spec_path,
            scene_path,
            expected_spec_sha256=expected_spec_sha256,
            trace_path=trace_path,
            human_interventions=human_interventions,
            disk_tamper_reason=disk_tamper_reason,
            extra_banned_calls=extra_banned_calls,
            tampered_files=tampered_files,
            capture_out_path=capture_path,
        )
    host.flush_logs(redact_listening=True, root=root)

    result = {
        "schema_version": 2,
        "brief_id": spec.get("brief_id"),
        "brief_title": spec.get("title"),
        "driver": driver_name,
        "transport": transport,
        "git_commit": _git_commit_short(root),
        "command": sanitize_text_for_repo(command_str, root),
        "passed": eval_out["passed"],
        "human_interventions": human_interventions,
        "wall_clock_s": round(float(wall_clock_s), 4),
        "tool_calls": eval_out["trace_summary"]["tool_calls"],
        "http_get_calls": eval_out["trace_summary"]["http_get_calls"],
        "refused_calls": eval_out["trace_summary"]["refused_calls"],
        "failed_calls": eval_out["trace_summary"]["failed_calls"],
        "driver_reported_tokens": driver_reported_tokens,
        "driver_reported_tokens_verified": False if driver_reported_tokens is not None else None,
        "driver_reported_stats": driver_reported_stats,
        "declared_missing_capabilities": eval_out.get("declared_missing_capabilities", {}),
        "scene_path": _rel_path(scene_path, root) if scene_path.is_file() else None,
        "scene_sha256": eval_out["scene_sha256"],
        "world_hash": eval_out["world_hash"],
        "spec_sha256": eval_out["spec_sha256"],
        "integrity_hashes": integrity_hashes or {},
        "checks": eval_out["checks"],
        "visual": eval_out["visual"],
    }

    result_path = evidence_dir / "result.json"
    result_path.write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return result


def main() -> int:
    parser = argparse.ArgumentParser(description="Independent B2P acceptance checker")
    parser.add_argument("--spec", required=True, help="Path to brief .spec.json")
    parser.add_argument("--evidence-dir", required=True, help="Directory containing scene.aether and tool_trace.jsonl")
    parser.add_argument("--host-bin", default=None, help="Path to aether-host binary")
    parser.add_argument("--expected-spec-sha256", default=None, help="Pre-run SHA-256 of spec file")
    parser.add_argument("--human-interventions", type=int, default=0)
    parser.add_argument("--driver-name", default="standalone-check")
    args = parser.parse_args()

    res = check_evidence_dir(
        Path(args.spec),
        Path(args.evidence_dir),
        host_bin=Path(args.host_bin) if args.host_bin else None,
        expected_spec_sha256=args.expected_spec_sha256,
        human_interventions=args.human_interventions,
        driver_name=args.driver_name,
        command_str="python -m bench.b2p.checker " + " ".join(
            [f"--spec {args.spec}", f"--evidence-dir {args.evidence_dir}"]
        ),
    )
    print(json.dumps({"brief_id": res["brief_id"], "passed": res["passed"], "checks": {k: v["passed"] for k, v in res["checks"].items()}}, indent=2))
    return 0 if res["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
