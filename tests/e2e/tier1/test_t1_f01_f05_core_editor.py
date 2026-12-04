"""Tier 1 opaque-box E2E tests for Features F1–F5 (Core Hygiene, Optimizations, Scene, Studio, Picking/Gizmos)."""

from __future__ import annotations

import json
import math
import os
import shutil
import subprocess
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

from fixtures.generators import (
    existing_public_paths,
    write_aether_project_json,
    write_aether_scene_text,
)
from lib.clients import (
    AgentStdioClient,
    HostProcess,
    McpStdioClient,
    StudioProcess,
    pick_free_port,
)
from lib.registry import E2EContext, SkipPendingImpl, e2e_test

_NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))

_PERMISSIVE_LICENSE_TOKENS = ("MIT", "Apache-2.0", "BSD", "ISC", "Zlib", "0BSD", "Unlicense")
_COPYLEFT_TOKENS = ("GPL", "AGPL", "LGPL", "MPL-2.0", "SSPL", "EUPL")


def _cargo_tool_env(ctx: E2EContext, iso: Any) -> dict[str, str]:
    """Build isolated env while preserving read-only CARGO_HOME / RUSTUP_HOME for --offline toolchain access."""
    real_home = Path(os.environ.get("USERPROFILE") or os.environ.get("HOME") or str(Path.home()))
    overrides: dict[str, str | None] = {
        "CARGO_HOME": os.environ.get("CARGO_HOME") or str(real_home / ".cargo"),
        "RUSTUP_HOME": os.environ.get("RUSTUP_HOME") or str(real_home / ".rustup"),
        "RUSTUP_AUTO_INSTALL": "0",
    }
    if ctx.binaries.cargo_target_dir is not None:
        overrides["CARGO_TARGET_DIR"] = str(ctx.binaries.cargo_target_dir)
    return iso.build_env(overrides)


def _http_get_raw(url: str, timeout: float = 15.0) -> tuple[int, dict[str, str], bytes]:
    req = urllib.request.Request(url, method="GET")
    try:
        with _NO_PROXY_OPENER.open(req, timeout=timeout) as resp:
            headers = {k.lower(): v for k, v in resp.headers.items()}
            return int(resp.status), headers, resp.read()
    except urllib.error.HTTPError as exc:
        headers = {k.lower(): v for k, v in exc.headers.items()} if exc.headers else {}
        body = exc.read() if exc.fp is not None else b""
        return int(exc.code), headers, body


def _find_node(nodes: list[dict[str, Any]], *, node_id: int | None = None, name: str | None = None) -> dict[str, Any]:
    for node in nodes:
        if node_id is not None and node.get("id") == node_id:
            return node
        if name is not None and node.get("name") == name:
            return node
    raise AssertionError(f"Node not found (id={node_id}, name={name}) in {len(nodes)} nodes")


def _assert_vec3_close(actual: list[float] | tuple[float, ...], expected: tuple[float, float, float], tol: float = 1e-3) -> None:
    assert len(actual) == 3, f"Expected vec3, got {actual!r}"
    for idx, (a, e) in enumerate(zip(actual, expected)):
        assert math.isfinite(float(a)), f"Non-finite component [{idx}] in {actual!r}"
        assert abs(float(a) - e) <= tol, f"Component [{idx}] expected {e}±{tol}, got {a} ({actual!r})"


# ============================================================================
# F1: Workspace Clippy & Baseline Hygiene (5 tests)
# ============================================================================


@e2e_test(
    id="T1_F01_01",
    tier=1,
    features=["F1"],
    title="aether-host 0-arg smoke runner outputs valid protocol, SoA, GPU render, and HostConnect",
    requires=("has_host",),
)
def test_f01_host_zero_arg_smoke(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_host is not None
    with ctx.new_isolated_env("aether_t1_f01_01_") as iso:
        proc = subprocess.run(
            [str(ctx.binaries.aether_host)],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=ctx.timeout,
            check=False,
        )
        assert proc.returncode == 0, f"rc={proc.returncode}\nSTDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"
        out = proc.stdout
        assert "protocol=aether.agent.v1" in out, out
        assert (lambda m, ws, tc: m is not None and tuple(int(x) for x in m.group(1).split(".")) >= (1, 87) and tuple(int(x) for x in ws.split(".")[:2]) >= (1, 87) and (not __import__("re").match(r"^\d+\.\d+", tc) or tuple(int(x) for x in tc.split(".")[:2]) >= tuple(int(x) for x in ws.split(".")[:2])) and m.group(1) == ".".join(ws.split(".")[:2]))(__import__("re").search(r"msrv_hint=rustc>=(\d+\.\d+)", out), __import__("tomllib").loads((ctx.engine_root / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["rust-version"], __import__("tomllib").loads((ctx.engine_root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]), out
        assert "soa bodies=64 checks=" in out, out
        assert "tools n=" in out and "observe_schema_bytes=" in out, out
        assert "render backend=Wgpu gpu=true" in out, out
        assert "render capture_bytes=921600" in out, out
        assert "intent_weave " in out and "weave_stats tool " in out, out
        assert "host_connect " in out and "invoke_ok=true" in out, out


@e2e_test(
    id="T1_F01_02",
    tier=1,
    features=["F1"],
    title="Cargo workspace metadata resolves offline with edition 2021, MSRV 1.87, and permissive licenses",
    requires=("has_cargo",),
)
def test_f01_cargo_metadata_hygiene(ctx: E2EContext) -> None:
    assert ctx.binaries.cargo is not None
    with ctx.new_isolated_env("aether_t1_f01_02_") as iso:
        env = _cargo_tool_env(ctx, iso)
        proc = subprocess.run(
            [str(ctx.binaries.cargo), "metadata", "--no-deps", "--offline", "--format-version", "1"],
            cwd=str(ctx.engine_root),
            env=env,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=ctx.timeout,
            check=False,
        )
        assert proc.returncode == 0, f"cargo metadata failed: {proc.stderr}"
        meta = json.loads(proc.stdout)
        pkgs = {pkg["name"]: pkg for pkg in meta.get("packages", [])}
        for crate_name in ("aether-core", "aether-agent", "aether-render", "aether-host"):
            assert crate_name in pkgs, f"Missing workspace crate {crate_name}; found {sorted(pkgs)}"
            pkg = pkgs[crate_name]
            assert pkg.get("edition") == "2021", f"{crate_name} edition={pkg.get('edition')}"
            assert (lambda rv, ws, tc: rv is not None and tuple(int(x) for x in rv.split(".")[:2]) >= (1, 87) and rv == ws and (not __import__("re").match(r"^\d+\.\d+", tc) or tuple(int(x) for x in tc.split(".")[:2]) >= tuple(int(x) for x in rv.split(".")[:2])))(pkg.get("rust_version"), __import__("tomllib").loads((ctx.engine_root / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["rust-version"], __import__("tomllib").loads((ctx.engine_root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]), f"{crate_name} rust_version={pkg.get('rust_version')}"
            lic = str(pkg.get("license") or "")
            assert any(tok in lic for tok in _PERMISSIVE_LICENSE_TOKENS), f"{crate_name} license={lic!r}"
            assert not any(bad in lic.upper() for bad in _COPYLEFT_TOKENS), f"{crate_name} copyleft license={lic!r}"


@e2e_test(
    id="T1_F01_03",
    tier=1,
    features=["F1"],
    title="aether-host starts and shuts down cleanly across HTTP, MCP stdio, and Agent stdio transports",
    requires=("has_host",),
)
def test_f01_multi_transport_lifecycle(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f01_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            health = host.client.health()
            assert health.get("protocol") == "aether.agent.v1", health
            assert health.get("gpu") is True, health
            intro = host.client.introspect()
            assert intro.get("ok") is True and intro.get("protocol") == "aether.agent.v1", intro
            tools_doc = host.client.tools_json()
            assert tools_doc.get("protocol") == "aether.agent.v1", tools_doc
            assert len(tools_doc.get("tools", [])) >= 50

        with McpStdioClient(ctx.binaries.aether_host, iso, timeout=ctx.timeout) as mcp:
            init = mcp.initialize()
            assert init.get("protocolVersion") == "2024-11-05", init
            mcp.notify("notifications/initialized")
            assert mcp.ping() == {}
            resources = mcp.list_resources()
            assert any(r.get("uri") == "aether://engine/state" for r in resources), resources
            mcp_tools = mcp.list_tools()
            assert len(mcp_tools) >= 50

        with AgentStdioClient(ctx.binaries.aether_host, iso, timeout=ctx.timeout) as agent:
            pong = agent.call("ping")
            assert pong.get("ok") is True and pong.get("protocol") == "aether.agent.v1", pong


@e2e_test(
    id="T1_F01_04",
    tier=1,
    features=["F1"],
    title="aether-bench compare returns SSIM 1.0 and identical_pixels on identical GPU PNG captures",
    requires=("has_host", "has_bench"),
)
def test_f01_bench_compare_identical_png(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_bench is not None
    with ctx.new_isolated_env("aether_t1_f01_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("boot_playable", {"goal": "baseline compare scene"})
            png_bytes = host.client.frame_png()
            assert png_bytes[:8] == b"\x89PNG\r\n\x1a\n"

        ref_png = iso.path("ref.png")
        cand_png = iso.path("cand.png")
        ref_png.write_bytes(png_bytes)
        cand_png.write_bytes(png_bytes)

        proc = subprocess.run(
            [str(ctx.binaries.aether_bench), "compare", str(ref_png), str(cand_png)],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=ctx.timeout,
            check=False,
        )
        assert proc.returncode == 0, f"aether-bench compare failed: {proc.stderr}\n{proc.stdout}"
        report = json.loads(proc.stdout)
        assert report["identical_pixels"] is True, report
        assert abs(float(report["display_luma_ssim"]) - 1.0) < 1e-9, report
        assert float(report["linear_display_rgb_rmse"]) == 0.0, report


@e2e_test(
    id="T1_F01_05",
    tier=1,
    features=["F1"],
    title="Workspace cargo clippy passes with -D warnings (F1 active M1/M2/M3 crates)",
    requires=("has_cargo",),
    milestone="M1/M2/M3",
)
def test_f01_workspace_clippy_clean(ctx: E2EContext) -> None:
    assert ctx.binaries.cargo is not None
    active_crate_prefixes = (
        "crates/aether-core/",
        "crates/aether-render/",
        "crates/aether-agent/",
    )
    engine_prefix = str(ctx.engine_root.resolve()).replace("\\", "/").rstrip("/") + "/"

    with ctx.new_isolated_env("aether_t1_f01_05_") as iso:
        env = _cargo_tool_env(ctx, iso)

        proc = subprocess.run(
            [
                str(ctx.binaries.cargo),
                "clippy",
                "--workspace",
                "--offline",
                "--message-format=json",
                "--",
                "-D",
                "warnings",
            ],
            cwd=str(ctx.engine_root),
            env=env,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=max(ctx.timeout, 180.0),
            check=False,
        )
        if proc.returncode == 0:
            return

        diagnostics: list[dict[str, Any]] = []
        for raw_line in proc.stdout.splitlines():
            line = raw_line.strip()
            if not line or not line.startswith("{"):
                continue
            try:
                obj = json.loads(line)
            except json.JSONDecodeError:
                continue
            if obj.get("reason") != "compiler-message":
                continue
            msg = obj.get("message") or {}
            level = str(msg.get("level") or "")
            if level not in ("error", "warning"):
                continue
            text = str(msg.get("message") or "")
            code_obj = msg.get("code") or {}
            code_str = str(code_obj.get("code") or "")
            # Exclude Cargo summary lines alongside real compiler diagnostics.
            if not code_str and (
                text.startswith("aborting due to")
                or text.startswith("could not compile")
                or text.endswith("warning emitted")
                or text.endswith("warnings emitted")
            ):
                continue

            spans = [sp for sp in (msg.get("spans") or []) if isinstance(sp, dict)]
            primary = next((sp for sp in spans if sp.get("is_primary")), spans[0] if spans else None)
            raw_file = str(primary.get("file_name") or "") if primary else ""
            norm_file = raw_file.replace("\\", "/")
            if norm_file.lower().startswith(engine_prefix.lower()):
                norm_file = norm_file[len(engine_prefix) :]
            elif norm_file.startswith("./"):
                norm_file = norm_file[2:]

            line_no = primary.get("line_start") if primary else None
            loc = (
                f"{norm_file}:{line_no}"
                if (norm_file and line_no is not None)
                else (norm_file or "<no-span>")
            )
            code_label = code_str or level
            diag_summary = f"{loc} {code_label}: {text}"
            rendered = str(msg.get("rendered") or text)
            diagnostics.append(
                {
                    "file": norm_file,
                    "summary": diag_summary,
                    "rendered": rendered,
                    "in_active_crates": any(norm_file.startswith(p) for p in active_crate_prefixes),
                }
            )

        if not diagnostics:
            raise AssertionError(
                f"cargo clippy failed (rc={proc.returncode}) with no parsed compiler diagnostics\n"
                f"STDERR:\n{proc.stderr[-1500:]}"
            )

        outside = [d for d in diagnostics if not d["in_active_crates"]]
        if outside:
            details = "\n---\n".join(f"{d['summary']}\n{d['rendered']}" for d in outside)
            raise AssertionError(
                f"cargo clippy failed outside F1 active M1/M2/M3 crates (rc={proc.returncode}):\n"
                f"{details}\nSTDERR:\n{proc.stderr[-1500:]}"
            )

        summary = "; ".join(d["summary"] for d in diagnostics)
        if ctx.mode == "progressive":
            raise SkipPendingImpl(
                f"F1 workspace clippy pending M1/M2/M3 completion: {summary}"
            )
        raise AssertionError(
            f"cargo clippy failed in strict mode (rc={proc.returncode}): {summary}"
        )


# ============================================================================
# F2: Engine Comparison & Research Optimizations (6 tests)
# ============================================================================


@e2e_test(
    id="T1_F02_01",
    tier=1,
    features=["F2"],
    title="native_profile_gpu measures GPU p50/p95 PBR and total pass timings",
    requires=("has_host",),
)
def test_f02_profile_gpu_timings(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f02_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("boot_playable", {"goal": "gpu timing benchmark"})
            prof = host.client.call("native_profile_gpu", {"warmup": 4, "frames": 12})
            assert prof["warmup_frames"] == 4, prof
            assert prof["measured_frames"] == 12, prof
            pbr_p50 = float(prof["pbr_median_ms"])
            pbr_p95 = float(prof["pbr_p95_ms"])
            tot_p50 = float(prof["total_median_ms"])
            tot_p95 = float(prof["total_p95_ms"])
            fps = float(prof["effective_gpu_fps"])
            assert math.isfinite(pbr_p50) and pbr_p50 >= 0.0, prof
            assert math.isfinite(pbr_p95) and pbr_p95 >= pbr_p50, prof
            assert math.isfinite(tot_p50) and tot_p50 > 0.0, prof
            assert math.isfinite(tot_p95) and tot_p95 >= tot_p50, prof
            assert math.isfinite(fps) and fps > 0.0, prof


@e2e_test(
    id="T1_F02_02",
    tier=1,
    features=["F2"],
    title="native_framegen_benchmark exercises cross-platform compute 2x/4x frame generation",
    requires=("has_host",),
)
def test_f02_framegen_benchmark(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f02_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("boot_playable", {"goal": "framegen benchmark"})
            fg = host.client.call("native_framegen_benchmark", {"frames": 6})
            assert fg.get("ok") is True, fg
            assert fg["measured_pairs"] == 6, fg
            assert fg["cross_platform"] is True, fg
            assert fg["scales"] == ["2x", "3x", "4x"], fg
            p2x = float(fg["pass_2x_median_ms"])
            p4x = float(fg["pass_4x_per_interp_median_ms"])
            assert math.isfinite(p2x) and p2x >= 0.0, fg
            assert math.isfinite(p4x) and p4x >= 0.0, fg


@e2e_test(
    id="T1_F02_03",
    tier=1,
    features=["F2"],
    title="native_set_render_scale configures AetherSR scaling, RCAS sharpening, and RT denoising",
    requires=("has_host",),
)
def test_f02_aethersr_render_scale(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f02_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            scaled = host.client.call(
                "native_set_render_scale",
                {"render_scale": 0.67, "rcas_sharpness": 0.5, "rt_denoise": 0.4},
            )
            assert scaled["extent"] == [320, 180], scaled
            rw, rh = scaled["render_extent"]
            assert 0 < rw < 320 and 0 < rh < 180, scaled
            assert abs(float(scaled["render_scale"]) - 0.67) < 0.02, scaled
            assert abs(float(scaled["rcas_sharpness"]) - 0.5) < 0.02, scaled
            assert abs(float(scaled["rt_denoise"]) - 0.4) < 0.02, scaled

            status = host.client.call("native_render_status")
            assert status["render_extent"] == [rw, rh], status
            frame = host.client.call("native_render_frame", {"frames": 2})
            assert frame["frames"] == 2 and frame["gpu"] is True, frame


@e2e_test(
    id="T1_F02_04",
    tier=1,
    features=["F2"],
    title="native_live_profiler and native_list_providers report active GPU, meshlets, BC7 VRAM, and upscalers",
    requires=("has_host",),
)
def test_f02_live_profiler_and_providers(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f02_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("native_scene_graph", {"action": "spawn", "name": "OptProp", "pos": [0.0, 1.0, 0.0]})
            host.client.call("native_render_frame", {"frames": 2})

            prof = host.client.call("native_live_profiler")
            assert prof.get("ok") is True, prof
            assert float(prof["vram_bc7_mb"]) >= 0.0, prof
            assert float(prof["bc7_savings_pct"]) >= 0.0, prof
            assert int(prof["meshlet_count"]) > 0, prof

            provs = host.client.call("native_list_providers")
            assert provs["gpu_active"] is True, provs
            by_id = {p["id"]: p for p in provs.get("providers", [])}
            for pid in ("aether_taa", "aether_sr", "aether_framegen"):
                assert pid in by_id and by_id[pid]["available"] is True, by_id


@e2e_test(
    id="T1_F02_05",
    tier=1,
    features=["F2"],
    title="aether-bench compare scores native 1.0x vs AetherSR 0.75x+RCAS upscaled captures",
    requires=("has_host", "has_bench"),
)
def test_f02_compare_native_vs_upscaled(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_bench is not None
    with ctx.new_isolated_env("aether_t1_f02_05_") as iso:
        ref_path = iso.path("native_1x.png")
        up_path = iso.path("aethersr_075x.png")
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("boot_playable", {"goal": "upscaler parity check"})
            host.client.call("native_set_render_scale", {"render_scale": 1.0, "rcas_sharpness": 0.0})
            host.client.call("native_capture_png", {"frames": 2, "path": str(ref_path)})

            host.client.call("native_set_render_scale", {"render_scale": 0.75, "rcas_sharpness": 0.5})
            host.client.call("native_capture_png", {"frames": 2, "path": str(up_path)})

        proc = subprocess.run(
            [str(ctx.binaries.aether_bench), "compare", str(ref_path), str(up_path)],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=ctx.timeout,
            check=False,
        )
        assert proc.returncode == 0, f"compare failed: {proc.stderr}"
        metrics = json.loads(proc.stdout)
        assert metrics["evaluated_pixels"] == 320 * 180, metrics
        ssim = float(metrics["display_luma_ssim"])
        assert 0.0 < ssim <= 1.0, metrics
        if metrics["identical_pixels"]:
            assert metrics["linear_display_rgb_psnr_db"] is None
        else:
            assert float(metrics["linear_display_rgb_psnr_db"]) > 0.0, metrics


@e2e_test(
    id="T1_F02_06",
    tier=1,
    features=["F2"],
    title="Host live profiler exposes M2 research optimization telemetry (bindless, Hi-Z, visbuffer, VTex, BLAS refit)",
    requires=("has_host",),
    milestone="M2",
)
def test_f02_m2_research_optimization_telemetry(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f02_06_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            prof = host.client.call("native_live_profiler")
            intro = host.client.introspect()
            renderer_status = intro.get("renderer") if isinstance(intro.get("renderer"), dict) else {}
            merged = {**renderer_status, **prof}
            expected_keys = (
                "bindless_active",
                "hiz_culled_meshlets",
                "visbuffer_active",
                "vtex_budget_bytes",
                "blas_refit_ms",
            )
            missing = [k for k in expected_keys if k not in merged]
            if missing:
                raise SkipPendingImpl(
                    f"M2 research optimization telemetry not yet exposed in aether-host: missing {missing}"
                )
            assert merged["bindless_active"] is True, merged
            hiz_culled = merged["hiz_culled_meshlets"]
            assert isinstance(hiz_culled, int) and not isinstance(hiz_culled, bool) and hiz_culled >= 0, merged
            assert merged["visbuffer_active"] is True, merged
            vtex_budget = merged["vtex_budget_bytes"]
            assert isinstance(vtex_budget, int) and not isinstance(vtex_budget, bool) and vtex_budget > 0, merged
            blas_refit_ms = float(merged["blas_refit_ms"])
            assert math.isfinite(blas_refit_ms) and blas_refit_ms >= 0.0, merged


# ============================================================================
# F3: Unified Scene Graph & .aether Format (6 tests)
# ============================================================================


@e2e_test(
    id="T1_F03_01",
    tier=1,
    features=["F3"],
    title="native_scene_graph supports hierarchical spawn, reparent, transform, and material presets",
    requires=("has_host",),
)
def test_f03_scene_graph_hierarchy_and_materials(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f03_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            p_res = host.client.call(
                "native_scene_graph",
                {
                    "action": "spawn",
                    "name": "ParentRig",
                    "kind": "rig",
                    "pos": [2.0, 1.0, 0.0],
                },
            )
            parent_id = int(p_res["extra"]["spawned_id"])

            c_res = host.client.call(
                "native_scene_graph",
                {
                    "action": "spawn",
                    "name": "ChildTurret",
                    "kind": "turret",
                    "pos": [0.0, 3.0, -1.0],
                },
            )
            child_id = int(c_res["extra"]["spawned_id"])

            rep_res = host.client.call(
                "native_scene_graph",
                {"action": "reparent", "id": child_id, "parent": parent_id},
            )
            assert rep_res["extra"]["parent"] == parent_id, rep_res

            mat_res = host.client.call(
                "native_scene_graph",
                {"action": "set_material_preset", "id": child_id, "preset": "gold_polished"},
            )
            assert mat_res["extra"]["material_preset"] == "gold_polished", mat_res

            insp = host.client.call("native_scene_graph", {"action": "inspect"})
            child_node = _find_node(insp["nodes"], node_id=child_id)
            assert child_node["parent"] == parent_id, child_node
            assert child_node["material_preset"] == "gold_polished", child_node
            _assert_vec3_close(child_node["world_pos"], (2.0, 4.0, -1.0), tol=1e-3)


@e2e_test(
    id="T1_F03_02",
    tier=1,
    features=["F3"],
    title="native_scene_graph deterministic undo and redo restores transforms and stack depths",
    requires=("has_host",),
)
def test_f03_scene_graph_undo_redo(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f03_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            sp = host.client.call(
                "native_scene_graph",
                {"action": "spawn", "name": "UndoCube", "pos": [1.0, 2.0, 3.0]},
            )
            eid = int(sp["extra"]["spawned_id"])
            depth_after_spawn = int(sp["undo_depth"])

            mv = host.client.call(
                "native_scene_graph",
                {"action": "transform", "id": eid, "pos": [10.0, 5.0, -4.0]},
            )
            assert mv["undo_depth"] == depth_after_spawn + 1, mv
            assert mv["redo_depth"] == 0, mv
            _assert_vec3_close(_find_node(mv["nodes"], node_id=eid)["pos"], (10.0, 5.0, -4.0))

            undone = host.client.call("native_scene_graph", {"action": "undo"})
            assert undone["extra"]["undone"] is True, undone
            assert undone["redo_depth"] == 1, undone
            _assert_vec3_close(_find_node(undone["nodes"], node_id=eid)["pos"], (1.0, 2.0, 3.0))

            redone = host.client.call("native_scene_graph", {"action": "redo"})
            assert redone["extra"]["redone"] is True, redone
            assert redone["redo_depth"] == 0, redone
            _assert_vec3_close(_find_node(redone["nodes"], node_id=eid)["pos"], (10.0, 5.0, -4.0))


@e2e_test(
    id="T1_F03_03",
    tier=1,
    features=["F3"],
    title="native_scene_graph spawn_prefab instantiates multi-node prefab and delete removes nodes",
    requires=("has_host",),
)
def test_f03_scene_graph_prefab_and_delete(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f03_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            before = host.client.call("native_scene_graph", {"action": "inspect"})
            base_count = int(before["entity_count"])

            pf = host.client.call(
                "native_scene_graph",
                {"action": "spawn_prefab", "prefab": "guard_tower", "name": "WatchPost", "pos": [2.0, 0.0, -3.0]},
            )
            spawned_ids = [int(i) for i in pf["extra"]["spawned_ids"]]
            assert len(spawned_ids) == 2, pf
            assert pf["entity_count"] == base_count + 2, pf

            root_node = _find_node(pf["nodes"], name="WatchPost")
            beacon_node = _find_node(pf["nodes"], name="WatchPost_Beacon")
            assert beacon_node["parent"] == root_node["id"], beacon_node
            _assert_vec3_close(beacon_node["world_pos"], (2.0, 2.5, -3.0), tol=1e-3)

            deleted = host.client.call("native_scene_graph", {"action": "delete", "id": beacon_node["id"]})
            assert deleted["extra"]["deleted_id"] == beacon_node["id"], deleted
            assert deleted["entity_count"] == base_count + 1, deleted
            assert all(n["id"] != beacon_node["id"] for n in deleted["nodes"])


@e2e_test(
    id="T1_F03_04",
    tier=1,
    features=["F3"],
    title="native_save_project and native_load_project round-trip entities, lights, and world_hash",
    requires=("has_host",),
)
def test_f03_project_json_save_load_roundtrip(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f03_04_") as iso:
        seed_path = write_aether_project_json(iso.path("seed_project.aether.json"), name="RoundtripScene")
        save_path = iso.path("saved_project.aether.json")
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            loaded_seed = host.client.call("native_load_project", {"path": str(seed_path)})
            assert loaded_seed["point_light_count"] == 1, loaded_seed
            seed_hash = loaded_seed["world_hash"]
            assert isinstance(seed_hash, str) and len(seed_hash) > 0, loaded_seed

            saved = host.client.call("native_save_project", {"path": str(save_path)})
            assert saved["ok"] is True and save_path.is_file(), saved
            assert saved["entities"] == 2, saved
            assert saved["point_lights"] == 1, saved
            assert saved["world_hash"] == seed_hash, saved

            # Mutate world then reload saved project and confirm exact world_hash restoration
            host.client.call("spawn", {"kind": "tower", "x": 9.0, "y": 0.0, "z": -5.0})
            mutated = host.client.call("world_hash")
            assert mutated["hash"] != seed_hash

            reloaded = host.client.call("native_load_project", {"path": str(save_path)})
            assert reloaded["world_hash"] == seed_hash, reloaded
            assert reloaded["point_light_count"] == 1, reloaded


@e2e_test(
    id="T1_F03_05",
    tier=1,
    features=["F3"],
    title="aether.agent.v1 spawn, set_material, undo_checkpoint, and undo restore deterministic world_hash",
    requires=("has_host",),
)
def test_f03_agent_runtime_world_hash_undo(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f03_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            sp1 = host.client.call("spawn", {"kind": "monolith", "x": 0.0, "y": 0.5, "z": -2.0, "tag": "pillar"})
            eid1 = int(sp1["id"])
            mat = host.client.call("set_material", {"id": eid1, "material": "gold_emit"})
            assert mat["material"] == "gold_emit", mat

            cp = host.client.call("undo_checkpoint", {"label": "before_second_spawn"})
            assert cp["label"] == "before_second_spawn" and int(cp["depth"]) >= 1, cp
            hash_before = host.client.call("world_hash")["hash"]

            host.client.call("spawn", {"kind": "orb", "x": 3.0, "y": 1.0, "z": 0.0})
            hash_after = host.client.call("world_hash")["hash"]
            assert hash_after != hash_before

            undone = host.client.call("undo")
            assert undone["undone"] is True, undone
            hash_restored = host.client.call("world_hash")["hash"]
            assert hash_restored == hash_before, f"{hash_restored} != {hash_before}"


@e2e_test(
    id="T1_F03_06",
    tier=1,
    features=["F3"],
    title="Host UnifiedScene & text-native .aether scene format round-trip",
    requires=("has_host",),
    milestone="M3",
)
def test_f03_unified_scene_aether_text_format(ctx: E2EContext) -> None:
    if not ctx.caps.has_tx_tools:
        raise SkipPendingImpl("M3 pending: UnifiedScene/.aether host integration (tx tools absent)")
    with ctx.new_isolated_env("aether_t1_f03_06_") as iso:
        aether_file = write_aether_scene_text(iso.path("scene.aether"), scene_name="Tier1Unified")
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            res = host.client.call("native_load_project", {"path": str(aether_file)})
            assert isinstance(res, dict) and res.get("world_hash"), res


# ============================================================================
# F4: Native Desktop Editor (aether-studio.exe) (6 tests)
# ============================================================================


@e2e_test(
    id="T1_F04_01",
    tier=1,
    features=["F4"],
    title="Host HTTP GET / serves the Aether Engine Studio HTML UI shell",
    requires=("has_host",),
)
def test_f04_host_serves_studio_html(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f04_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            status, headers, body = _http_get_raw(f"{host.base_url}/", timeout=ctx.timeout)
            assert status == 200, f"GET / status={status}"
            assert "text/html" in headers.get("content-type", ""), headers
            html = body.decode("utf-8", errors="replace")
            assert "AETHER ENGINE STUDIO" in html
            assert 'id="viewport"' in html
            assert "outliner" in html.lower()


@e2e_test(
    id="T1_F04_02",
    tier=1,
    features=["F4"],
    title="POST /api/viewport/step streams valid JPEG frames with latency and dimension headers",
    requires=("has_host",),
)
def test_f04_viewport_step_jpeg_streaming(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f04_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("boot_playable", {"goal": "viewport stream check"})
            for kwargs in (
                {"frames": 1, "orbit_yaw": 0.25},
                {"frames": 1, "pan_x": 0.1, "zoom_delta": -0.1},
                {"frames": 1, "reset": True},
            ):
                jpg, hdrs = host.client.viewport_step(**kwargs)
                assert jpg[:2] == b"\xff\xd8" and len(jpg) > 512, f"Invalid JPEG len={len(jpg)}"
                assert float(hdrs["x-aether-ms"]) >= 0.0, hdrs
                assert float(hdrs["x-aether-fps"]) >= 0.0, hdrs
                assert hdrs["x-aether-width"] == "320", hdrs
                assert hdrs["x-aether-height"] == "180", hdrs


@e2e_test(
    id="T1_F04_03",
    tier=1,
    features=["F4"],
    title="native_render_config studio_mode loads Lantern GLB + HDRI floor and passes capture quality gates",
    requires=("has_host",),
)
def test_f04_studio_mode_lantern_hdri(ctx: E2EContext) -> None:
    pub = existing_public_paths(ctx.engine_root)
    assert pub["lantern_glb"].is_file() and pub["studio_hdr"].is_file()
    with ctx.new_isolated_env("aether_t1_f04_03_") as iso:
        public_copy = iso.path("public_copy")
        shutil.copytree(pub["public_dir"] / "scenes", public_copy / "scenes")
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            cfg = host.client.call(
                "native_render_config",
                {"studio_mode": True, "studio_assets": str(public_copy)},
            )
            assert cfg["studio_mode"] is True, cfg
            cap_path = iso.path("studio_lantern.png")
            cap = host.client.call("native_capture_png", {"frames": 2, "path": str(cap_path)})
            assert cap["width"] == 320 and cap["height"] == 180, cap
            q = cap["quality"]
            assert int(q["unique_rgb_bins"]) >= 12, cap
            assert 8.0 <= float(q["mean_luma"]) <= 220.0, cap
            assert float(q["luma_variance"]) >= 40.0, cap
            assert float(q["edge_energy"]) >= 0.25, cap
            png_bytes = host.client.frame_png()
            assert png_bytes[:8] == b"\x89PNG\r\n\x1a\n" and len(png_bytes) > 1000


@e2e_test(
    id="T1_F04_04",
    tier=1,
    features=["F4"],
    title="aether-studio.exe native desktop editor launches on DX12/Vulkan swapchain and passes --smoke-test",
    requires=("has_studio",),
    milestone="M4",
)
def test_f04_native_studio_smoke_launch(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f04_04_") as iso:
        with StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=["--smoke-test"],
            timeout=max(ctx.timeout, 30.0),
        ) as studio:
            rc, stdout, stderr = studio.wait(timeout=max(ctx.timeout, 30.0))
            assert rc == 0, f"aether-studio --smoke-test failed (rc={rc})\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}"


@e2e_test(
    id="T1_F04_05",
    tier=1,
    features=["F4"],
    title="aether-host.exe --studio and --http CLI modes launch cleanly",
    requires=("has_host", "has_cli_studio", "has_cli_http"),
    milestone="M4",
)
def test_f04_host_cli_studio_and_http_flags(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_host is not None
    with ctx.new_isolated_env("aether_t1_f04_05_") as iso:
        port = pick_free_port("127.0.0.1")
        proc = subprocess.Popen(
            [str(ctx.binaries.aether_host), "--http", f"127.0.0.1:{port}", "--width", "320", "--height", "180"],
            cwd=str(iso.work),
            env=iso.build_env(),
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        try:
            import time

            deadline = time.monotonic() + 15.0
            ok = False
            while time.monotonic() < deadline:
                if proc.poll() is not None:
                    break
                try:
                    st, _, body = _http_get_raw(f"http://127.0.0.1:{port}/health", timeout=1.5)
                    if st == 200 and json.loads(body).get("protocol") == "aether.agent.v1":
                        ok = True
                        break
                except Exception:
                    time.sleep(0.05)
            assert ok, f"--http mode did not become healthy on port {port}"
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=3.0)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=2.0)
            for stream in (proc.stdout, proc.stderr):
                if stream is not None:
                    try:
                        stream.close()
                    except OSError:
                        pass

        studio_proc = subprocess.Popen(
            [str(ctx.binaries.aether_host), "--studio", "--width", "320", "--height", "180"],
            cwd=str(iso.work),
            env=iso.build_env(),
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        try:
            try:
                rc = studio_proc.wait(timeout=1.5)
            except subprocess.TimeoutExpired:
                assert studio_proc.poll() is None
            else:
                out_b, err_b = studio_proc.communicate()
                assert rc == 0, (
                    f"--studio mode exited with code {rc}\n"
                    f"STDOUT:\n{out_b.decode('utf-8', errors='replace')}\n"
                    f"STDERR:\n{err_b.decode('utf-8', errors='replace')}"
                )
        finally:
            if studio_proc.poll() is None:
                studio_proc.terminate()
                try:
                    studio_proc.wait(timeout=3.0)
                except subprocess.TimeoutExpired:
                    studio_proc.kill()
                    studio_proc.wait(timeout=2.0)
            for stream in (studio_proc.stdout, studio_proc.stderr):
                if stream is not None:
                    try:
                        stream.close()
                    except OSError:
                        pass


@e2e_test(
    id="T1_F04_06",
    tier=1,
    features=["F4"],
    title="aether-studio.exe headless UI test verifies scene edit, material/light edit, and dock/dialog hooks",
    requires=("has_studio",),
    milestone="M4",
)
def test_f04_native_studio_headless_ui_integration(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f04_06_") as iso:
        with StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=["--help"],
            timeout=max(ctx.timeout, 30.0),
        ) as help_proc:
            rc_help, out_help, err_help = help_proc.wait(timeout=max(ctx.timeout, 30.0))
            help_text = f"{out_help}\n{err_help}".lower()
            if "--headless-ui-test" not in help_text:
                raise SkipPendingImpl(
                    f"M4 pending: aether-studio.exe --help does not expose --headless-ui-test (rc={rc_help})"
                )

        scene_path = write_aether_scene_text(iso.path("studio_scene.aether"), scene_name="StudioUITest")
        with StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=["--headless-ui-test", "--scene", str(scene_path)],
            timeout=max(ctx.timeout, 30.0),
        ) as studio:
            rc, stdout, stderr = studio.wait(timeout=max(ctx.timeout, 30.0))
            combined_lines = f"{stderr}\n{stdout}".lower().splitlines()
            is_flag_rejection = any(
                "--headless-ui-test" in line
                and (
                    "unknown flag" in line
                    or "unknown argument" in line
                    or "unrecognized option" in line
                )
                for line in combined_lines
            )
            if rc != 0 and is_flag_rejection:
                raise SkipPendingImpl(
                    f"M4 pending: aether-studio --headless-ui-test flag not yet wired ({stderr.strip() or stdout.strip()})"
                )
            assert rc == 0, f"aether-studio --headless-ui-test failed (rc={rc})\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}"


# ============================================================================
# F5: GPU Object-ID Picking & In-Pass 3D Gizmos (5 tests)
# ============================================================================


@e2e_test(
    id="T1_F05_01",
    tier=1,
    features=["F5"],
    title="native_scene_graph tracks active selection and applies implicit transforms to selected entity",
    requires=("has_host",),
)
def test_f05_scene_graph_selection_state(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f05_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            id_a = int(
                host.client.call(
                    "native_scene_graph",
                    {"action": "spawn", "name": "SelectableA", "pos": [-2.0, 0.0, 0.0]},
                )["extra"]["spawned_id"]
            )
            id_b = int(
                host.client.call(
                    "native_scene_graph",
                    {"action": "spawn", "name": "SelectableB", "pos": [2.0, 0.0, 0.0]},
                )["extra"]["spawned_id"]
            )

            sel_a = host.client.call("native_scene_graph", {"action": "select", "id": id_a})
            assert sel_a["selected_entity"] == id_a, sel_a

            sel_b = host.client.call("native_scene_graph", {"action": "select", "id": id_b})
            assert sel_b["selected_entity"] == id_b, sel_b

            # Transform without explicit id targets currently selected entity (id_b)
            tr = host.client.call("native_scene_graph", {"action": "transform", "pos": [5.0, 1.5, -1.0]})
            assert tr["extra"]["transformed_id"] == id_b, tr
            _assert_vec3_close(_find_node(tr["nodes"], node_id=id_b)["pos"], (5.0, 1.5, -1.0))
            _assert_vec3_close(_find_node(tr["nodes"], node_id=id_a)["pos"], (-2.0, 0.0, 0.0))


@e2e_test(
    id="T1_F05_02",
    tier=1,
    features=["F5"],
    title="native_raycast hits spawned physics sphere with exact body_id, distance, point, and normal",
    requires=("has_host",),
)
def test_f05_physics_raycast_hit(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("aether_t1_f05_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            step_res = host.client.call(
                "native_physics_step",
                {
                    "reset": True,
                    "dt": 0.0,
                    "steps": 1,
                    "spawn_bodies": [{"position": [0.0, 1.5, 0.0], "mass": 1.0, "radius": 0.75}],
                },
            )
            sphere_bodies = [b for b in step_res["bodies"] if int(b["id"]) != 0]
            assert len(sphere_bodies) == 1, step_res
            sphere_id = int(sphere_bodies[0]["id"])

            hit = host.client.call(
                "native_raycast",
                {"origin": [0.0, 1.5, 5.0], "direction": [0.0, 0.0, -1.0], "max_dist": 25.0},
            )
            assert hit["hit"] is True, hit
            assert int(hit["body_id"]) == sphere_id, hit
            assert abs(float(hit["distance"]) - 4.25) < 1e-2, hit
            _assert_vec3_close(hit["point"], (0.0, 1.5, 0.75), tol=1e-2)
            _assert_vec3_close(hit["normal"], (0.0, 0.0, 1.0), tol=1e-2)


@e2e_test(
    id="T1_F05_03",
    tier=1,
    features=["F5"],
    title="GPU Object-ID pick RPC selects centered entity pixel and returns null on background pixel",
    requires=("has_host",),
    milestone="M4",
)
def test_f05_gpu_object_id_picking_rpc(ctx: E2EContext) -> None:
    pick_tool = next(
        (t for t in ("native_pick_object", "pick_object_id", "native_gpu_pick") if t in ctx.caps.tools),
        None,
    )
    if pick_tool is None:
        raise SkipPendingImpl("M2/M4 pending: GPU Object-ID picking RPC not yet exposed in aether-host")
    with ctx.new_isolated_env("aether_t1_f05_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            sp = host.client.call("spawn", {"kind": "monolith", "x": 0.0, "y": 0.5, "z": 0.0})
            eid = int(sp["id"])
            host.client.call(
                "native_render_config",
                {"camera": {"eye": [0.0, 0.6, 3.2], "target": [0.0, 0.5, 0.0], "fovy_deg": 50.0}},
            )
            host.client.call("native_render_frame", {"frames": 2})

            center_pick = host.client.call(pick_tool, {"x": 160, "y": 90})
            assert isinstance(center_pick, dict) and ("entity_id" in center_pick or "id" in center_pick), center_pick
            picked_id = center_pick.get("entity_id", center_pick.get("id"))
            assert picked_id == eid, center_pick

            bg_pick = host.client.call(pick_tool, {"x": 2, "y": 2})
            assert isinstance(bg_pick, dict) and ("entity_id" in bg_pick or "id" in bg_pick), bg_pick
            bg_id = bg_pick.get("entity_id", bg_pick.get("id"))
            assert bg_id is None, bg_pick


@e2e_test(
    id="T1_F05_04",
    tier=1,
    features=["F5"],
    title="In-pass 3D Translate/Rotate/Scale gizmos render visibly into viewport capture",
    requires=("has_host",),
    milestone="M4",
)
def test_f05_in_pass_3d_gizmo_visual_render(ctx: E2EContext) -> None:
    gizmo_tool = next(
        (t for t in ("native_set_gizmo", "set_gizmo_state", "native_gizmo") if t in ctx.caps.tools),
        None,
    )
    if gizmo_tool is None:
        raise SkipPendingImpl("M2/M4 pending: 3D gizmo RPC not yet exposed in aether-host")
    with ctx.new_isolated_env("aether_t1_f05_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("boot_playable", {"goal": "gizmo visual diff"})
            base_png = host.client.frame_png()
            assert base_png[:8] == b"\x89PNG\r\n\x1a\n"
            for mode in ("translate", "rotate", "scale"):
                gizmo_res = host.client.call(
                    gizmo_tool,
                    {"enabled": True, "mode": mode, "position": [0.0, 0.8, 0.0], "scale": 1.0},
                )
                assert isinstance(gizmo_res, dict) and gizmo_res.get("ok") is True, gizmo_res
                gizmo_png = host.client.frame_png()
                assert gizmo_png[:8] == b"\x89PNG\r\n\x1a\n"
                assert gizmo_png != base_png, f"Gizmo mode={mode} did not alter rendered capture"


@e2e_test(
    id="T1_F05_05",
    tier=1,
    features=["F5"],
    title="3D gizmo drag quantized by snap_increment produces exact snapped transforms",
    requires=("has_host",),
    milestone="M4",
)
def test_f05_snapped_gizmo_drag(ctx: E2EContext) -> None:
    gizmo_tool = next(
        (t for t in ("native_gizmo_drag", "native_set_gizmo", "native_gizmo") if t in ctx.caps.tools),
        None,
    )
    if gizmo_tool is None or "native_gizmo_drag" not in ctx.caps.tools:
        raise SkipPendingImpl("M2/M4 pending: Snapped 3D gizmo drag RPC not yet exposed in aether-host")
    with ctx.new_isolated_env("aether_t1_f05_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            sp = host.client.call("native_scene_graph", {"action": "spawn", "name": "SnapBox", "pos": [0.0, 0.0, 0.0]})
            eid = int(sp["extra"]["spawned_id"])
            drag_res = host.client.call(
                "native_gizmo_drag",
                {"entity_id": eid, "mode": "translate", "axis": "x", "delta": 1.37, "snap_increment": 0.5},
            )
            assert drag_res.get("ok") is True, drag_res
            insp = host.client.call("native_scene_graph", {"action": "inspect"})
            node = _find_node(insp["nodes"], node_id=eid)
            _assert_vec3_close(node["pos"], (1.5, 0.0, 0.0), tol=1e-3)
