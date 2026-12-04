"""Tier 2 boundary, edge, and negative E2E tests for Features F1–F5 (Core & Editor)."""

from __future__ import annotations

import hashlib
import json
import math
import re
import subprocess
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

from fixtures.generators import (
    write_aether_project_json,
    write_aether_scene_text,
    write_minimal_glb,
)
from lib.clients import (
    HostProcess,
    HostRpcError,
    McpStdioClient,
    StudioProcess,
)
from lib.inspectors import audit_release_dir_no_leaks
from lib.registry import E2EContext, SkipPendingImpl, e2e_test

_NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))

_PERMISSIVE_LICENSE_TOKENS = (
    "MIT",
    "APACHE-2.0",
    "BSD-2-CLAUSE",
    "BSD-3-CLAUSE",
    "ISC",
    "ZLIB",
    "0BSD",
    "UNLICENSE",
    "CC0-1.0",
    "BSL-1.0",
    "UNICODE-3.0",
)
_FORBIDDEN_LICENSE_TOKENS = (
    "GPL",
    "AGPL",
    "LGPL",
    "SSPL",
    "EUPL",
    "CDDL",
    "EPL",
    "MPL",
    "PROPRIETARY-ROYALTY",
)


def _create_clean_release_dir(release_dir: Path) -> Path:
    """Create a synthetic flat release directory matching DEFAULT_RELEASE_ALLOWLIST."""
    release_dir.mkdir(parents=True, exist_ok=True)
    payload_files = {
        "aether-host.exe": b"MZ\x90\x00SYNTHETIC_PE_STUB",
        "Launch_AetherStudio.bat": b"@echo off\r\necho Synthetic Launcher\r\n",
        "COMMERCIAL_EULA.txt": b"AetherEngine Commercial EULA (Test Fixture)\n",
        "README_INSTALL.txt": b"Install instructions (Test Fixture)\n",
    }
    manifest_entries: list[dict[str, Any]] = []
    for fname, data in sorted(payload_files.items()):
        fpath = release_dir / fname
        fpath.write_bytes(data)
        manifest_entries.append(
            {
                "file": fname,
                "bytes": len(data),
                "sha256": hashlib.sha256(data).hexdigest(),
            }
        )
    manifest = {
        "product": "AetherEngine",
        "version": "0.1.0-test",
        "built_at_utc": "2026-12-03T00:00:00Z",
        "files": manifest_entries,
    }
    (release_dir / "RELEASE_MANIFEST.json").write_text(
        json.dumps(manifest, indent=2),
        encoding="utf-8",
    )
    return release_dir


def _all_numbers_finite(obj: Any) -> bool:
    if isinstance(obj, bool):
        return True
    if isinstance(obj, (int, float)):
        return math.isfinite(float(obj))
    if isinstance(obj, dict):
        return all(_all_numbers_finite(v) for v in obj.values())
    if isinstance(obj, (list, tuple)):
        return all(_all_numbers_finite(v) for v in obj)
    return True


def _check_spdx_permissive(license_expr: str) -> tuple[bool, str]:
    upper = license_expr.upper()
    for bad in _FORBIDDEN_LICENSE_TOKENS:
        if re.search(rf"\b{re.escape(bad)}\b", upper):
            return False, f"forbidden copyleft/weak-copyleft license token '{bad}' in '{license_expr}'"
    parts = [p.strip() for p in re.split(r"\bOR\b|\bAND\b|/|\(|\)", upper) if p.strip()]
    if not parts:
        return False, f"empty license expression '{license_expr}'"
    for part in parts:
        if part not in _PERMISSIVE_LICENSE_TOKENS:
            return False, f"non-permissive or unknown license '{part}' in '{license_expr}'"
    return True, "ok"


# ---------------------------------------------------------------------------
# F1: Workspace Clippy & Baseline Hygiene (5 tests — LIVE)
# ---------------------------------------------------------------------------


@e2e_test(
    id="T2-F01-01",
    tier=2,
    features=["F1"],
    title="Packager audit rejects forbidden source and build artifact extensions",
    milestone="M6",
)
def test_t2_f01_01_packager_rejects_forbidden_extensions(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        rel_dir = _create_clean_release_dir(iso.work / "release_clean")
        ok, findings = audit_release_dir_no_leaks(rel_dir)
        assert ok, f"Baseline synthetic release dir should pass audit: {findings}"

        for ext in (".rs", ".wgsl", ".pdb", ".rlib", ".toml", ".md", ".ps1", ".sh", ".mjs"):
            bad_dir = _create_clean_release_dir(iso.work / f"release_ext_{ext.lstrip('.')}")
            leak_file = bad_dir / f"leak_artifact{ext}"
            leak_file.write_text("leaked content\n", encoding="utf-8")
            ok_bad, bad_findings = audit_release_dir_no_leaks(bad_dir)
            assert not ok_bad, f"Expected audit failure for extension {ext}"
            joined = "\n".join(bad_findings)
            assert ext in joined, f"Expected extension '{ext}' cited in findings: {bad_findings}"
            assert "Unlisted file" in joined, f"Expected unlisted file cited for {ext}: {bad_findings}"


@e2e_test(
    id="T2-F01-02",
    tier=2,
    features=["F1"],
    title="Packager audit rejects forbidden directories and bench/eval/scorecard filenames",
    milestone="M6",
)
def test_t2_f01_02_packager_rejects_forbidden_dirs_and_names(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        for dirname in (".git", "crates", "saas", "target", "src", "node_modules"):
            bad_dir = _create_clean_release_dir(iso.work / f"rel_dir_{dirname.strip('.')}")
            (bad_dir / dirname).mkdir(parents=True, exist_ok=True)
            ok, findings = audit_release_dir_no_leaks(bad_dir)
            assert not ok, f"Expected audit failure for forbidden directory '{dirname}'"
            joined = "\n".join(findings)
            assert "Forbidden subdirectory" in joined, findings
            assert "Forbidden directory name" in joined, findings

        for fname in ("bench_suite.exe", "eval_harness.json", "scorecard_v2.txt"):
            bad_dir = _create_clean_release_dir(iso.work / f"rel_file_{fname.split('.')[0]}")
            (bad_dir / fname).write_text("internal artifact\n", encoding="utf-8")
            ok, findings = audit_release_dir_no_leaks(bad_dir)
            assert not ok, f"Expected audit failure for forbidden file name '{fname}'"
            joined = "\n".join(findings)
            assert "Forbidden file name" in joined, findings


@e2e_test(
    id="T2-F01-03",
    tier=2,
    features=["F1"],
    title="Packager manifest rejects path traversal, duplicates, sha256 mismatch, and missing files",
    milestone="M6",
)
def test_t2_f01_03_packager_manifest_rejects_tamper_and_traversal(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        # 1) Path traversal in RELEASE_MANIFEST.json
        d_trav = _create_clean_release_dir(iso.work / "rel_trav")
        m_path = d_trav / "RELEASE_MANIFEST.json"
        m = json.loads(m_path.read_text(encoding="utf-8"))
        m["files"].append({"file": "../secret.txt", "bytes": 10, "sha256": "0" * 64})
        m_path.write_text(json.dumps(m), encoding="utf-8")
        ok, findings = audit_release_dir_no_leaks(d_trav)
        assert not ok and any("traversal" in f.lower() for f in findings), findings

        # 2) Backslash separator in manifest entry
        d_bs = _create_clean_release_dir(iso.work / "rel_backslash")
        m_path = d_bs / "RELEASE_MANIFEST.json"
        m = json.loads(m_path.read_text(encoding="utf-8"))
        m["files"].append({"file": "sub\\aether-host.exe", "bytes": 10, "sha256": "0" * 64})
        m_path.write_text(json.dumps(m), encoding="utf-8")
        ok, findings = audit_release_dir_no_leaks(d_bs)
        assert not ok and any("traversal or separator" in f for f in findings), findings

        # 3) Duplicate entry
        d_dup = _create_clean_release_dir(iso.work / "rel_dup")
        m_path = d_dup / "RELEASE_MANIFEST.json"
        m = json.loads(m_path.read_text(encoding="utf-8"))
        m["files"].append(dict(m["files"][0]))
        m_path.write_text(json.dumps(m), encoding="utf-8")
        ok, findings = audit_release_dir_no_leaks(d_dup)
        assert not ok and any("Duplicate manifest entry" in f for f in findings), findings

        # 4) SHA-256 and byte mismatch
        d_hash = _create_clean_release_dir(iso.work / "rel_hash")
        (d_hash / "README_INSTALL.txt").write_bytes(b"TAMPERED_CONTENT_BYTES")
        ok, findings = audit_release_dir_no_leaks(d_hash)
        assert not ok, findings
        joined = "\n".join(findings)
        assert "byte size mismatch" in joined and "sha256 mismatch" in joined, findings

        # 5) Missing allowlisted file
        d_miss = _create_clean_release_dir(iso.work / "rel_miss")
        (d_miss / "COMMERCIAL_EULA.txt").unlink()
        ok, findings = audit_release_dir_no_leaks(d_miss)
        assert not ok and any("Missing required release file" in f for f in findings), findings


@e2e_test(
    id="T2-F01-04",
    tier=2,
    features=["F1"],
    title="Dependency license hygiene rejects GPL/AGPL/LGPL fixtures while workspace manifests pass",
    milestone="M6",
)
def test_t2_f01_04_dependency_license_hygiene(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        # Negative synthetic Cargo.toml & package.json with forbidden copyleft licenses
        for bad_lic in ("GPL-3.0", "AGPL-3.0", "LGPL-2.1"):
            cargo_fix = iso.work / f"bad_{bad_lic.replace('.', '_')}_Cargo.toml"
            cargo_fix.write_text(
                f'[package]\nname = "bad_dep"\nversion = "0.1.0"\nlicense = "{bad_lic}"\n',
                encoding="utf-8",
            )
            m = re.search(r'(?m)^license\s*=\s*"([^"]+)"', cargo_fix.read_text(encoding="utf-8"))
            assert m is not None
            ok_lic, reason = _check_spdx_permissive(m.group(1))
            assert not ok_lic, f"Expected rejection of {bad_lic}, got ok"
            assert "forbidden" in reason.lower(), reason

            pkg_fix = iso.work / f"bad_{bad_lic.replace('.', '_')}_package.json"
            pkg_fix.write_text(
                json.dumps({"name": "bad-js-dep", "version": "1.0.0", "license": bad_lic}),
                encoding="utf-8",
            )
            pkg_lic = json.loads(pkg_fix.read_text(encoding="utf-8"))["license"]
            ok_pkg, _ = _check_spdx_permissive(pkg_lic)
            assert not ok_pkg, f"Expected npm fixture license '{bad_lic}' to be rejected"

        # Positive verification against real workspace Cargo.toml & crates/*/Cargo.toml
        root_cargo = ctx.engine_root / "Cargo.toml"
        assert root_cargo.is_file(), f"Missing workspace Cargo.toml: {root_cargo}"
        root_text = root_cargo.read_text(encoding="utf-8")
        m_root = re.search(r'(?m)^license\s*=\s*"([^"]+)"', root_text)
        assert m_root is not None, "Workspace Cargo.toml missing [workspace.package].license"
        ok_root, reason_root = _check_spdx_permissive(m_root.group(1))
        assert ok_root, f"Workspace Cargo.toml license invalid: {reason_root}"

        crates_dir = ctx.engine_root / "crates"
        for crate_toml in sorted(crates_dir.glob("*/Cargo.toml")):
            ctext = crate_toml.read_text(encoding="utf-8")
            if re.search(r"(?m)^license\.workspace\s*=\s*true", ctext):
                continue
            m_crate = re.search(r'(?m)^license\s*=\s*"([^"]+)"', ctext)
            assert m_crate is not None, f"{crate_toml} missing explicit or workspace license"
            ok_c, reason_c = _check_spdx_permissive(m_crate.group(1))
            assert ok_c, f"{crate_toml} failed permissive license check: {reason_c}"


@e2e_test(
    id="T2-F01-05",
    tier=2,
    features=["F1"],
    title="Host CLI rejects unknown flags, missing values, conflicting modes, and modifier-only flags",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f01_05_host_cli_rejects_invalid_flags(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_host is not None
    host_exe = str(ctx.binaries.aether_host)
    with ctx.new_isolated_env() as iso:
        env = iso.build_env()
        cases = [
            (["--not-a-real-flag", "--mcp"], "unknown flag"),
            (["--agent-http"], "requires a host:port"),
            (["--mcp", "--agent-stdio"], "choose one of"),
            (["--mcp", "--agent-http", "127.0.0.1:0"], "choose one of"),
            (["--vulkan", "--width", "320"], "specify --mcp"),
        ]
        for args, expected_substr in cases:
            proc = subprocess.run(
                [host_exe, *args],
                env=env,
                cwd=str(iso.work),
                capture_output=True,
                text=True,
                timeout=ctx.timeout,
                check=False,
            )
            assert proc.returncode == 1, (
                f"Expected exit code 1 for {args}, got {proc.returncode}; stderr={proc.stderr!r}"
            )
            assert "aether-host error:" in proc.stderr, (
                f"Expected 'aether-host error:' in stderr for {args}: {proc.stderr!r}"
            )
            assert expected_substr in proc.stderr, (
                f"Expected {expected_substr!r} in stderr for {args}: {proc.stderr!r}"
            )


# ---------------------------------------------------------------------------
# F2: Engine Comparison & Research Optimizations (5 tests — LIVE)
# ---------------------------------------------------------------------------


@e2e_test(
    id="T2-F02-01",
    tier=2,
    features=["F2"],
    title="Host CLI clamps --width 0 --height 0 cleanly and rejects non-positive/non-integer dimensions",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f02_01_cli_dimension_clamping_and_rejection(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_host is not None
    host_exe = str(ctx.binaries.aether_host)
    with ctx.new_isolated_env() as iso:
        env = iso.build_env()
        for bad_args, err_substr in (
            (["--width", "abc", "--mcp"], "requires a positive integer"),
            (["--height", "-1", "--mcp"], "requires a positive integer"),
            (["--width"], "requires a positive integer"),
        ):
            proc = subprocess.run(
                [host_exe, *bad_args],
                env=env,
                cwd=str(iso.work),
                capture_output=True,
                text=True,
                timeout=ctx.timeout,
                check=False,
            )
            assert proc.returncode == 1, f"Expected exit 1 for {bad_args}, got {proc.returncode}"
            assert err_substr in proc.stderr, proc.stderr

        # Zero dimensions must clamp >= 1x1 without panic/div-by-zero
        with McpStdioClient(
            ctx.binaries.aether_host,
            iso,
            extra_args=["--width", "0", "--height", "0"],
            timeout=ctx.timeout,
        ) as mcp:
            mcp.initialize()
            mcp.ping()
            status, is_err = mcp.call_tool("native_render_status", {})
            assert not is_err, status
            extent = status.get("extent", [])
            assert len(extent) == 2 and extent[0] >= 1 and extent[1] >= 1, status


@e2e_test(
    id="T2-F02-02",
    tier=2,
    features=["F2"],
    title="POST /api/viewport/step handles invalid JSON fallback and clamps frames/quality bounds",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f02_02_viewport_step_invalid_json_and_clamping(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            req = urllib.request.Request(
                f"{host.base_url}/api/viewport/step",
                data=b"{not-valid-json",
                headers={"Content-Type": "application/json"},
                method="POST",
            )
            with _NO_PROXY_OPENER.open(req, timeout=ctx.timeout) as resp:
                assert resp.status == 200
                ctype = resp.headers.get("Content-Type", "")
                assert "image/jpeg" in ctype, ctype
                jpeg_bytes = resp.read()
                assert jpeg_bytes[:2] == b"\xff\xd8", "Expected valid JPEG SOI marker"

            img_low, _ = host.client.viewport_step(frames=0, quality=1)
            assert img_low[:2] == b"\xff\xd8"
            img_high, _ = host.client.viewport_step(frames=999, quality=100)
            assert img_high[:2] == b"\xff\xd8"
            assert "protocol" in host.client.health()


@e2e_test(
    id="T2-F02-03",
    tier=2,
    features=["F2"],
    title="Render config rejects out-of-range render_scale, non-positive exposure, >90deg sun, and bad tone_map",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f02_03_render_config_negative_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            for bad_scale in (0.49, 1.01, 0.0, -1.0):
                for tool in ("native_render_config", "native_set_render_scale"):
                    try:
                        host.client.call(tool, {"render_scale": bad_scale})
                        raise AssertionError(f"{tool} should reject render_scale={bad_scale}")
                    except HostRpcError as exc:
                        assert "render scale" in str(exc).lower(), str(exc)

            for bad_exp in (0.0, -0.5):
                try:
                    host.client.call("native_render_config", {"exposure": bad_exp})
                    raise AssertionError(f"Expected error for exposure={bad_exp}")
                except HostRpcError as exc:
                    assert "exposure" in str(exc).lower(), str(exc)

            for bad_sun in (-1.0, 90.5):
                try:
                    host.client.call("native_render_config", {"sun_angular_radius_deg": bad_sun})
                    raise AssertionError(f"Expected error for sun_angular_radius_deg={bad_sun}")
                except HostRpcError as exc:
                    assert "sun angular radius" in str(exc).lower(), str(exc)

            try:
                host.client.call("native_render_config", {"tone_map": "vintage_sepia"})
                raise AssertionError("Expected error for invalid tone_map")
            except HostRpcError as exc:
                assert "tone_map" in str(exc).lower(), str(exc)


@e2e_test(
    id="T2-F02-04",
    tier=2,
    features=["F2"],
    title="native_render_config clamps rcas_sharpness [0,1] and native_render_frame clamps frames [1,256]",
    requires=("has_host",),
    milestone="M2",
)
def test_t2_f02_04_rcas_and_render_frame_clamping(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=64, height=64, startup_timeout=ctx.timeout) as host:
            st_lo = host.client.call("native_render_config", {"rcas_sharpness": -2.0})
            assert abs(float(st_lo["rcas_sharpness"]) - 0.0) < 1e-5, st_lo

            st_hi = host.client.call("native_render_config", {"rcas_sharpness": 5.0})
            assert abs(float(st_hi["rcas_sharpness"]) - 1.0) < 1e-5, st_hi

            rf_zero = host.client.call("native_render_frame", {"frames": 0})
            assert rf_zero["frames"] == 1, rf_zero

            rf_over = host.client.call("native_render_frame", {"frames": 999}, timeout=max(ctx.timeout, 30.0))
            assert rf_over["frames"] == 256, rf_over


@e2e_test(
    id="T2-F02-05",
    tier=2,
    features=["F2"],
    title="Empty/zero-entity SoA scene frame timing, profile_gpu, and live_profiler stay finite and non-negative",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f02_05_empty_scene_profiler_sanity(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            frame = host.client.call("native_render_frame", {"frames": 1})
            assert math.isfinite(float(frame["wall_ms"])) and float(frame["wall_ms"]) >= 0.0, frame

            prof_gpu = host.client.call("native_profile_gpu", {"warmup": 0, "frames": 1})
            assert prof_gpu["measured_frames"] >= 1, prof_gpu
            total_ms = float(prof_gpu["total_median_ms"])
            assert math.isfinite(total_ms) and total_ms >= 0.0, prof_gpu

            live = host.client.call("native_live_profiler", {})
            assert live["ok"] is True, live
            assert math.isfinite(float(live["cpu_ms"])) and float(live["cpu_ms"]) >= 0.0, live
            assert math.isfinite(float(live["vram_mb"])) and float(live["vram_mb"]) >= 0.0, live


# ---------------------------------------------------------------------------
# F3: Unified Scene Graph & .aether Format (5 tests: 3 LIVE, 2 GATED)
# ---------------------------------------------------------------------------


@e2e_test(
    id="T2-F03-01",
    tier=2,
    features=["F3"],
    title="native_scene_graph rejects root deletion, missing entity mutations, and unknown actions",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f03_01_scene_graph_negative_boundaries(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            try:
                host.client.call("native_scene_graph", {"action": "delete", "id": 1})
                raise AssertionError("Deleting root node id=1 must fail")
            except HostRpcError as exc:
                assert "cannot delete root" in str(exc).lower(), str(exc)

            for act in ("transform", "delete", "reparent", "select", "set_material_preset"):
                try:
                    host.client.call("native_scene_graph", {"action": act, "id": 999999})
                    raise AssertionError(f"Action '{act}' on id=999999 must fail")
                except HostRpcError as exc:
                    assert "not found" in str(exc).lower(), f"{act}: {exc}"

            try:
                host.client.call("native_scene_graph", {"action": "explode_everything"})
                raise AssertionError("Unknown native_scene_graph action must fail")
            except HostRpcError as exc:
                assert "unknown native_scene_graph action" in str(exc).lower(), str(exc)


@e2e_test(
    id="T2-F03-02",
    tier=2,
    features=["F3"],
    title="native_scene_graph undo/redo on empty stack and double-undo behave as safe no-ops",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f03_02_scene_graph_empty_undo_redo(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            u0 = host.client.call("native_scene_graph", {"action": "undo"})
            assert u0["ok"] is True and u0["extra"]["undone"] is False and u0["undo_depth"] == 0, u0

            r0 = host.client.call("native_scene_graph", {"action": "redo"})
            assert r0["ok"] is True and r0["extra"]["redone"] is False and r0["redo_depth"] == 0, r0

            spawned = host.client.call("native_scene_graph", {"action": "spawn", "name": "TempCrate"})
            assert spawned["undo_depth"] == 1, spawned

            u1 = host.client.call("native_scene_graph", {"action": "undo"})
            assert u1["extra"]["undone"] is True and u1["undo_depth"] == 0, u1

            u2 = host.client.call("native_scene_graph", {"action": "undo"})
            assert u2["extra"]["undone"] is False and u2["undo_depth"] == 0, u2


@e2e_test(
    id="T2-F03-03",
    tier=2,
    features=["F3"],
    title="native_load_project rejects missing file, corrupt JSON, and unsupported project version",
    requires=("has_host",),
    milestone="M1",
)
def test_t2_f03_03_load_project_corrupt_missing_and_bad_version(ctx: E2EContext) -> None:
    with ctx.new_isolated_env() as iso:
        corrupt_path = iso.work / "corrupt.aether.json"
        corrupt_path.write_text("{not valid json!!!", encoding="utf-8")

        bad_ver_path = iso.work / "bad_ver.aether.json"
        write_aether_project_json(bad_ver_path)
        data = json.loads(bad_ver_path.read_text(encoding="utf-8"))
        data["version"] = "wrong.v99"
        bad_ver_path.write_text(json.dumps(data), encoding="utf-8")

        missing_path = iso.work / "does_not_exist.aether.json"

        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            try:
                host.client.call("native_load_project", {"path": str(missing_path)})
                raise AssertionError("Missing project file must fail")
            except HostRpcError as exc:
                assert "read project" in str(exc).lower(), str(exc)

            try:
                host.client.call("native_load_project", {"path": str(corrupt_path)})
                raise AssertionError("Corrupt project JSON must fail")
            except HostRpcError as exc:
                assert "parse project" in str(exc).lower(), str(exc)

            try:
                host.client.call("native_load_project", {"path": str(bad_ver_path)})
                raise AssertionError("Unsupported project version must fail")
            except HostRpcError as exc:
                assert "unsupported project version" in str(exc).lower(), str(exc)


@e2e_test(
    id="T2-F03-04",
    tier=2,
    features=["F3"],
    title=".aether text scene codec rejects empty, unclosed, NaN-transform, and bad-version scenes",
    milestone="M3",
)
def test_t2_f03_04_aether_text_scene_codec_boundaries(ctx: E2EContext) -> None:
    has_host_codec = ctx.caps.has_host and (
        "native_load_scene" in ctx.caps.tools or ctx.caps.has_tx_tools
    )
    has_studio_codec = ctx.caps.has_studio and ctx.binaries.aether_studio is not None
    if not (has_host_codec or has_studio_codec):
        raise SkipPendingImpl("requires native_load_scene/.aether host support or has_studio")

    with ctx.new_isolated_env() as iso:
        valid_aether = write_aether_scene_text(iso.work / "valid_scene.aether")

        empty_aether = iso.work / "empty.aether"
        empty_aether.write_text("", encoding="utf-8")

        unclosed_aether = iso.work / "unclosed.aether"
        unclosed_aether.write_text('scene "Broken" {\n  entity "Cube" {\n    kind = "cube"\n', encoding="utf-8")

        nan_aether = iso.work / "nan_xform.aether"
        nan_aether.write_text(
            'scene "NanScene" {\n'
            '  entity "Bad" {\n'
            "    transform = [NaN, 0.0, 0.0] rot [0.0, 0.0, 0.0] scale [1.0, 1.0, 1.0]\n"
            "  }\n"
            "}\n",
            encoding="utf-8",
        )

        unknown_key_aether = iso.work / "unknown_key.aether"
        unknown_key_aether.write_text(
            'scene "BadKey" {\n  mystery_block "X" {\n    foo = 123\n  }\n}\n',
            encoding="utf-8",
        )

        if has_host_codec:
            with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
                assert host.client is not None
                if "native_load_scene" in ctx.caps.tools:
                    load_tool = "native_load_scene"
                    ok_res = host.client.call(load_tool, {"path": str(valid_aether)})
                else:
                    load_tool = "native_load_project"
                    try:
                        ok_res = host.client.call(load_tool, {"path": str(valid_aether)})
                    except HostRpcError as exc:
                        msg = str(exc).lower()
                        if any(
                            tok in msg
                            for tok in (
                                "parse project",
                                "unsupported project version",
                                "expected 'aether.project.v1'",
                                "unknown tool",
                                "not implemented",
                            )
                        ):
                            raise SkipPendingImpl(
                                "requires native_load_scene or .aether text support in native_load_project"
                            ) from exc
                        raise
                assert isinstance(ok_res, dict), ok_res

                for bad_file in (empty_aether, unclosed_aether, nan_aether, unknown_key_aether):
                    try:
                        host.client.call(load_tool, {"path": str(bad_file)})
                        raise AssertionError(f"Expected .aether parse error for {bad_file.name}")
                    except HostRpcError as exc:
                        msg = str(exc).lower()
                        assert (
                            msg
                            and "not implemented" not in msg
                            and "unknown tool" not in msg
                            and "parse project json" not in msg
                        ), f"Unexpected error for {bad_file.name}: {exc}"
                assert "protocol" in host.client.health()
        else:
            valid_proc = StudioProcess(
                ctx.binaries.aether_studio,
                iso,
                args=["--headless-ui-test", "--scene", str(valid_aether)],
                timeout=ctx.timeout,
            )
            v_rc, v_out, v_err = valid_proc.wait()
            v_combined = f"{v_out}\n{v_err}".lower()
            if v_rc != 0 and ("unknown" in v_combined or "unrecognized" in v_combined):
                raise SkipPendingImpl("aether-studio --headless-ui-test not yet wired")
            assert v_rc == 0, f"Studio should load valid .aether scene cleanly: rc={v_rc}\n{v_combined}"

            for bad_file in (empty_aether, unclosed_aether, nan_aether, unknown_key_aether):
                proc = StudioProcess(
                    ctx.binaries.aether_studio,
                    iso,
                    args=["--headless-ui-test", "--scene", str(bad_file)],
                    timeout=ctx.timeout,
                )
                rc, stdout, stderr = proc.wait()
                combined = (stdout + "\n" + stderr).lower()
                assert rc != 0, f"Studio should report parse error for {bad_file.name}: rc={rc}, out={combined!r}"
                assert "unknown flag" not in combined and "unrecognized" not in combined, combined
                assert any(k in combined for k in ("error", "parse", "failed", "invalid", "nan")), (
                    f"Studio should report parse error for {bad_file.name}: rc={rc}, out={combined!r}"
                )


@e2e_test(
    id="T2-F03-05",
    tier=2,
    features=["F3"],
    title="UnifiedScene transactional reparenting rejects parent cycles, preserves deep-hierarchy transforms, and rolls back cleanly",
    requires=("has_host", "has_tx_tools"),
    milestone="M3",
)
def test_t2_f03_05_unified_scene_reparent_cycle_and_deep_hierarchy(ctx: E2EContext) -> None:
    def _extract_tx_id(resp: Any) -> Any:
        if isinstance(resp, dict):
            return resp.get("tx_id") if resp.get("tx_id") is not None else resp.get("id")
        return resp

    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            assert host.client is not None

            base_hash = host.client.call("world_hash", {})
            base_scene = host.client.call("native_scene_graph", {"action": "inspect"})
            assert isinstance(base_scene.get("nodes"), list), base_scene
            base_count = int(base_scene["entity_count"])
            base_ids = {n["id"] for n in base_scene["nodes"]}

            # Open outer M3 transaction immediately (prevents pre-M3 pass if has_tx_tools is probed/forced).
            tx_outer = _extract_tx_id(host.client.call("begin_tx", {"label": "unified_hierarchy_tx"}))
            assert tx_outer is not None

            p_res = host.client.call(
                "native_scene_graph",
                {"action": "spawn", "name": "CycleParent", "pos": [1.0, 2.0, 3.0]},
            )
            parent_id = int(p_res["extra"]["spawned_id"])
            c_res = host.client.call(
                "native_scene_graph",
                {"action": "spawn", "name": "CycleChild", "parent": parent_id, "pos": [0.5, 0.5, 0.5]},
            )
            child_id = int(c_res["extra"]["spawned_id"])

            init_nodes = {n["id"]: n for n in c_res["nodes"]}
            assert init_nodes[child_id].get("parent") == parent_id, init_nodes[child_id]
            for actual, expected in zip(init_nodes[child_id]["world_pos"], (1.5, 2.5, 3.5)):
                assert abs(float(actual) - expected) < 1e-3, init_nodes[child_id]
            pre_cycle_parent = init_nodes[parent_id].get("parent")

            # Self-parenting and ancestor-under-descendant must be rejected without cycle/panic.
            for target_parent in (parent_id, child_id):
                try:
                    host.client.call(
                        "native_scene_graph",
                        {"action": "reparent", "id": parent_id, "parent": target_parent},
                    )
                except HostRpcError as exc:
                    msg = str(exc).lower()
                    assert msg and "not implemented" not in msg and "unknown tool" not in msg, str(exc)
                    assert any(k in msg for k in ("cycle", "ancestor", "self", "invalid", "reject", "failed")), str(exc)
                after_cycle = host.client.call("native_scene_graph", {"action": "inspect"})
                nodes = {n["id"]: n for n in after_cycle["nodes"]}
                assert nodes[parent_id].get("parent") == pre_cycle_parent, (target_parent, nodes[parent_id])
                assert nodes[parent_id].get("parent") != target_parent, (
                    f"Cycle created: parent {parent_id} reparented under {target_parent}"
                )
                assert nodes[child_id].get("parent") == parent_id, nodes[child_id]

            # Nested transaction builds a 32-level deep hierarchy and validates finite accumulated transforms.
            tx_deep = _extract_tx_id(host.client.call("begin_tx", {"label": "deep_hierarchy_tx"}))
            assert tx_deep is not None and tx_deep != tx_outer

            prev_id = child_id
            for depth in range(32):
                step = host.client.call(
                    "native_scene_graph",
                    {"action": "spawn", "name": f"Deep_{depth}", "parent": prev_id, "pos": [0.1, 0.05, 0.0]},
                )
                prev_id = int(step["extra"]["spawned_id"])

            final = host.client.call("native_scene_graph", {"action": "inspect"})
            assert int(final["entity_count"]) == base_count + 34, final
            for node in final["nodes"]:
                for key in ("world_pos", "local_pos", "pos", "position"):
                    if key in node:
                        assert _all_numbers_finite(node[key]), node

            leaf = next(n for n in final["nodes"] if n["id"] == prev_id)
            for actual, expected in zip(leaf["world_pos"], (4.7, 4.1, 3.5)):
                assert abs(float(actual) - expected) < 1e-2, leaf

            # Commit inner tx into outer tx, then rollback outer tx to restore baseline atomically.
            host.client.call("commit", {"tx_id": tx_deep})
            mid = host.client.call("native_scene_graph", {"action": "inspect"})
            assert int(mid["entity_count"]) == base_count + 34, mid

            host.client.call("rollback", {"tx_id": tx_outer})
            restored = host.client.call("native_scene_graph", {"action": "inspect"})
            assert int(restored["entity_count"]) == base_count, restored
            assert {n["id"] for n in restored["nodes"]} == base_ids, restored
            assert host.client.call("world_hash", {}) == base_hash

            # Positive commit persists hierarchy and updates world_hash.
            tx_commit = _extract_tx_id(host.client.call("begin_tx", {"label": "commit_hierarchy_tx"}))
            assert tx_commit is not None
            cp_res = host.client.call(
                "native_scene_graph",
                {"action": "spawn", "name": "CommittedParent", "pos": [2.0, 0.0, 0.0]},
            )
            cp_id = int(cp_res["extra"]["spawned_id"])
            cc_res = host.client.call(
                "native_scene_graph",
                {"action": "spawn", "name": "CommittedChild", "parent": cp_id, "pos": [0.0, 1.5, 0.0]},
            )
            cc_id = int(cc_res["extra"]["spawned_id"])
            host.client.call("commit", {"tx_id": tx_commit})

            persisted = host.client.call("native_scene_graph", {"action": "inspect"})
            persisted_nodes = {n["id"]: n for n in persisted["nodes"]}
            assert cc_id in persisted_nodes and persisted_nodes[cc_id].get("parent") == cp_id, persisted_nodes
            for actual, expected in zip(persisted_nodes[cc_id]["world_pos"], (2.0, 1.5, 0.0)):
                assert abs(float(actual) - expected) < 1e-3, persisted_nodes[cc_id]
            assert host.client.call("world_hash", {}) != base_hash


# ---------------------------------------------------------------------------
# F4: Native Desktop Editor aether-studio.exe (5 tests — GATED on M4)
# ---------------------------------------------------------------------------


@e2e_test(
    id="T2-F04-01",
    tier=2,
    features=["F4"],
    title="aether-studio.exe rejects unknown CLI flags and clamps --width 0 --height 0 cleanly",
    requires=("has_studio",),
    milestone="M4",
)
def test_t2_f04_01_studio_cli_invalid_flags_and_zero_dims(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_studio is not None
    with ctx.new_isolated_env() as iso:
        proc_bad = subprocess.run(
            [str(ctx.binaries.aether_studio), "--unknown-studio-flag"],
            env=iso.build_env(),
            cwd=str(iso.work),
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert proc_bad.returncode != 0, "Expected non-zero exit on unknown studio flag"
        assert (proc_bad.stderr or proc_bad.stdout).strip(), "Expected diagnostic message on stderr/stdout"

        studio_zero = StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=["--smoke-test", "--width", "0", "--height", "0"],
            timeout=ctx.timeout,
        )
        rc, stdout, stderr = studio_zero.wait()
        assert rc == 0, f"Studio --width 0 --height 0 --smoke-test should clamp >=1x1 cleanly: rc={rc}\n{stderr}\n{stdout}"


@e2e_test(
    id="T2-F04-02",
    tier=2,
    features=["F4"],
    title="aether-studio.exe reports load error cleanly for missing or corrupt .aether scene",
    requires=("has_studio",),
    milestone="M4",
)
def test_t2_f04_02_studio_missing_and_corrupt_scene_load(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_studio is not None
    with ctx.new_isolated_env() as iso:
        missing_scene = iso.work / "nonexistent.aether"
        corrupt_scene = iso.work / "corrupt.aether"
        corrupt_scene.write_text("scene { <<< CORRUPT_BINARY_\x00\xff", encoding="utf-8")

        for path in (missing_scene, corrupt_scene):
            proc = StudioProcess(
                ctx.binaries.aether_studio,
                iso,
                args=["--headless-ui-test", "--scene", str(path)],
                timeout=ctx.timeout,
            )
            rc, stdout, stderr = proc.wait()
            combined = (stdout + "\n" + stderr).lower()
            assert "unknown flag" not in combined and "unrecognized" not in combined, combined
            assert rc != 0 and ("error" in combined or "failed" in combined), (
                f"Expected structured load error for {path.name}: rc={rc}, out={combined!r}"
            )


@e2e_test(
    id="T2-F04-03",
    tier=2,
    features=["F4"],
    title="aether-studio.exe refuses DRM/malformed drag-drop import paths without crashing",
    requires=("has_studio",),
    milestone="M4",
)
def test_t2_f04_03_studio_refuses_drm_and_missing_drag_drop(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_studio is not None
    with ctx.new_isolated_env() as iso:
        drm_uasset = iso.work / "ProprietaryAsset.uasset"
        drm_uasset.write_bytes(b"\xc1\x83\x2a\x9eFAKE_UASSET")
        drm_pak = iso.work / "EncryptedGame.pak"
        drm_pak.write_bytes(b"FAKE_PAK")
        missing_glb = iso.work / "missing.glb"

        for bad_import in (drm_uasset, drm_pak, missing_glb):
            proc = StudioProcess(
                ctx.binaries.aether_studio,
                iso,
                args=["--headless-ui-test", "--import", str(bad_import)],
                timeout=ctx.timeout,
            )
            rc, stdout, stderr = proc.wait()
            combined = (stdout + "\n" + stderr).lower()
            assert "unknown flag" not in combined and "unrecognized" not in combined, combined
            assert rc != 0, f"Studio should refuse {bad_import.name} with non-zero exit"
            assert any(k in combined for k in ("refused", "not exist", "not found", "error", "drm")), combined


@e2e_test(
    id="T2-F04-04",
    tier=2,
    features=["F4"],
    title="aether-host.exe --studio rejects conflicting modes and handles isolated launch",
    requires=("has_host", "has_cli_studio"),
    milestone="M4",
)
def test_t2_f04_04_host_cli_studio_conflicting_modes(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_host is not None
    with ctx.new_isolated_env() as iso:
        proc = subprocess.run(
            [str(ctx.binaries.aether_host), "--studio", "--mcp"],
            env=iso.build_env(),
            cwd=str(iso.work),
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert proc.returncode != 0, "Conflicting --studio --mcp flags must fail"
        assert "error" in (proc.stderr + proc.stdout).lower(), proc.stderr

        proc_studio = subprocess.run(
            [str(ctx.binaries.aether_host), "--studio", "--smoke-test"],
            env=iso.build_env(),
            cwd=str(iso.work),
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert proc_studio.returncode == 0, f"--studio --smoke-test failed: {proc_studio.stderr}"


@e2e_test(
    id="T2-F04-05",
    tier=2,
    features=["F4"],
    title="aether-studio.exe handles empty-stack Undo/Redo and clamps invalid inspector bounds",
    requires=("has_studio",),
    milestone="M4",
)
def test_t2_f04_05_studio_empty_undo_and_inspector_bounds(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_studio is not None
    with ctx.new_isolated_env() as iso:
        scene_path = write_aether_scene_text(iso.work / "studio_bounds.aether")
        script_json = iso.work / "ui_actions.json"
        script_json.write_text(
            json.dumps(
                {
                    "actions": [
                        {"op": "undo"},
                        {"op": "redo"},
                        {"op": "set_material", "roughness": -1.0, "metallic": 2.5},
                        {"op": "set_transform", "scale": [0.0, 0.0, 0.0]},
                    ]
                }
            ),
            encoding="utf-8",
        )
        proc = StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=["--headless-ui-test", "--scene", str(scene_path), "--ui-script", str(script_json)],
            timeout=ctx.timeout,
        )
        rc, stdout, stderr = proc.wait()
        assert rc == 0, f"Studio headless UI bounds test failed: rc={rc}\n{stderr}\n{stdout}"
        assert "panic" not in (stdout + stderr).lower()


# ---------------------------------------------------------------------------
# F5: GPU Object-ID Picking & In-Pass 3D Gizmos (5 tests — GATED on M2/M4)
# ---------------------------------------------------------------------------


@e2e_test(
    id="T2-F05-01",
    tier=2,
    features=["F5"],
    title="GPU Object-ID picking at out-of-bounds coordinates returns null without panic",
    requires=("has_host",),
    milestone="M4",
)
def test_t2_f05_01_gpu_pick_out_of_bounds(ctx: E2EContext) -> None:
    pick_tool = next(
        (t for t in ("native_pick_object", "pick_object_id", "native_gpu_pick") if t in ctx.caps.tools),
        None,
    )
    if pick_tool is None:
        raise SkipPendingImpl("requires GPU Object-ID picking tool (e.g. native_pick_object)")

    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            for x, y in ((160, 45), (80, 90), (2**31 - 1, 0), (-5, -5)):
                res = host.client.call(pick_tool, {"x": x, "y": y})
                picked_id = res.get("entity_id", res.get("id"))
                assert picked_id is None, f"Out-of-bounds pick ({x}, {y}) must return None: {res}"
            assert "protocol" in host.client.health()


@e2e_test(
    id="T2-F05-02",
    tier=2,
    features=["F5"],
    title="GPU Object-ID picking on empty sky/background pixel returns null",
    requires=("has_host",),
    milestone="M4",
)
def test_t2_f05_02_gpu_pick_empty_background(ctx: E2EContext) -> None:
    pick_tool = next(
        (t for t in ("native_pick_object", "pick_object_id", "native_gpu_pick") if t in ctx.caps.tools),
        None,
    )
    if pick_tool is None:
        raise SkipPendingImpl("requires GPU Object-ID picking tool (e.g. native_pick_object)")

    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            # Point camera straight up at empty sky before picking center pixel
            host.client.call(
                "native_render_config",
                {"camera": {"eye": [0.0, 50.0, 0.0], "target": [0.0, 100.0, 0.0], "fovy_deg": 60.0}},
            )
            host.client.call("native_render_frame", {"frames": 1})
            res = host.client.call(pick_tool, {"x": 80, "y": 45})
            picked_id = res.get("entity_id", res.get("id"))
            assert picked_id is None, f"Empty sky pick must return None: {res}"


@e2e_test(
    id="T2-F05-03",
    tier=2,
    features=["F5"],
    title="GPU Object-ID picking invalidates stale ID after entity deletion",
    requires=("has_host",),
    milestone="M4",
)
def test_t2_f05_03_gpu_pick_deleted_entity_invalidation(ctx: E2EContext) -> None:
    pick_tool = next(
        (t for t in ("native_pick_object", "pick_object_id", "native_gpu_pick") if t in ctx.caps.tools),
        None,
    )
    if pick_tool is None:
        raise SkipPendingImpl("requires GPU Object-ID picking tool (e.g. native_pick_object)")

    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            glb = write_minimal_glb(iso.work / "pick_target.glb")
            host.client.call("native_import_asset", {"path": str(glb)})
            spawned = host.client.call(
                "native_scene_graph",
                {"action": "spawn", "name": "PickableBox", "pos": [0.0, 0.0, 0.0]},
            )
            eid = spawned["extra"]["spawned_id"]
            host.client.call(
                "native_render_config",
                {"camera": {"eye": [0.0, 0.5, 3.0], "target": [0.0, 0.0, 0.0], "fovy_deg": 60.0}},
            )
            host.client.call("native_render_frame", {"frames": 1})
            host.client.call("native_scene_graph", {"action": "delete", "id": eid})
            host.client.call("native_render_frame", {"frames": 1})
            res = host.client.call(pick_tool, {"x": 80, "y": 45})
            picked_id = res.get("entity_id", res.get("id"))
            assert picked_id != eid, f"Pick returned deleted entity ID {eid}: {res}"


@e2e_test(
    id="T2-F05-04",
    tier=2,
    features=["F5"],
    title="3D Gizmo handles zero/negative snap increments as no-snap and rejects invalid mode/axis",
    requires=("has_host",),
    milestone="M4",
)
def test_t2_f05_04_gizmo_snap_and_invalid_mode_boundaries(ctx: E2EContext) -> None:
    if "native_gizmo" not in ctx.caps.tools:
        raise SkipPendingImpl("requires tool:native_gizmo for 3D gizmo controls")

    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            for snap in (0.0, -0.5, None):
                res = host.client.call(
                    "native_gizmo",
                    {"action": "configure", "mode": "translate", "snap_increment": snap},
                )
                assert res.get("ok") is True, res
            try:
                host.client.call("native_gizmo", {"action": "configure", "mode": "teleport_warp"})
                raise AssertionError("Invalid gizmo mode must be rejected")
            except HostRpcError as exc:
                msg = str(exc).lower()
                assert "unknown tool" not in msg and "not implemented" not in msg, str(exc)
                assert any(k in msg for k in ("mode", "invalid", "unsupported", "unknown gizmo")), str(exc)


@e2e_test(
    id="T2-F05-05",
    tier=2,
    features=["F5"],
    title="3D Gizmo ray-hit and drag with no active selection or degenerate ray returns no-op without NaN",
    requires=("has_host",),
    milestone="M4",
)
def test_t2_f05_05_gizmo_no_selection_and_degenerate_ray(ctx: E2EContext) -> None:
    if "native_gizmo" not in ctx.caps.tools:
        raise SkipPendingImpl("requires tool:native_gizmo for 3D gizmo controls")

    with ctx.new_isolated_env() as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, startup_timeout=ctx.timeout) as host:
            host.client.call("native_scene_graph", {"action": "select", "id": None})
            res_hit = host.client.call(
                "native_gizmo",
                {"action": "ray_hit", "origin": [0.0, 0.0, 0.0], "direction": [0.0, 0.0, 0.0]},
            )
            assert _all_numbers_finite(res_hit), f"Non-finite values in ray_hit response: {res_hit}"
            assert res_hit.get("axis") in (None, "None", "none"), res_hit
            res_drag = host.client.call(
                "native_gizmo",
                {"action": "drag", "delta": [1.0, 2.0, 3.0]},
            )
            assert _all_numbers_finite(res_drag), f"Non-finite values in drag response: {res_drag}"
            assert (
                res_drag.get("applied") is False
                or res_drag.get("moved") is False
                or res_drag.get("delta") == [0.0, 0.0, 0.0]
            ), res_drag
