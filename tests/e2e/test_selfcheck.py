"""End-to-end self-check suite exercising every E2E-M1 harness component against real processes."""

from __future__ import annotations

import base64
import hashlib
import json
import os
import re
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
import zlib
from pathlib import Path
from typing import Any, Callable

E2E_ROOT = Path(__file__).resolve().parent
if str(E2E_ROOT) not in sys.path:
    sys.path.insert(0, str(E2E_ROOT))

from fixtures.generators import (  # noqa: E402
    build_ai_provenance_dict,
    create_aetherport_bundle,
    create_mock_forge3d_dir,
    create_unity_project_fixture,
    create_unreal_project_fixture,
    existing_eval_paths,
    existing_public_paths,
    write_aether_meta,
    write_aether_project_json,
    write_aether_scene_text,
    write_ai_provenance_fixture,
    write_heightfield_png16,
    write_ink_json,
    write_invalid_gltf,
    write_ldtk_json,
    write_minimal_flac,
    write_minimal_glb,
    write_minimal_obj,
    write_minimal_ogg,
    write_minimal_opus,
    write_minimal_wav,
    write_splatmap_rgba_png,
    write_tiled_tmj,
    write_trenchbroom_map,
    write_yarn_script,
)
from lib.clients import (  # noqa: E402
    AgentStdioClient,
    CookProcess,
    HostHttpClient,
    HostProcess,
    McpStdioClient,
    PlayerProcess,
    SaasClient,
    SaasProcess,
    StudioProcess,
    WebSocketClient,
    WebSocketClosedError,
    WebSocketError,
    pick_free_port,
)
from lib.env import (  # noqa: E402
    Capabilities,
    IsolatedEnv,
    discover_binaries,
    find_engine_root,
    probe_capabilities,
)
from lib.inspectors import (  # noqa: E402
    audit_release_dir_no_leaks,
    inspect_pe_imports,
    is_encrypted_apak,
    is_valid_uuid128,
    parse_aether_meta,
    parse_aether_scene_text,
    parse_apak_v1,
    parse_glb,
    parse_license_token,
    parse_wav,
    scan_binary_for_secret,
    validate_aether_meta,
    validate_aether_scene_text,
    validate_glb,
    validate_provenance_manifest,
    validate_vo_facs_json,
    verify_apak_v1_checksums,
    verify_v1_hmac,
)
from lib.mock_servers import (  # noqa: E402
    HTTP_BYOK_PROVIDERS,
    MockByokServer,
    MockComfyUiServer,
    MockForge3dServer,
    create_mock_forge3d_dir as mock_srv_create_forge3d_dir,
    sign_stripe_webhook,
)
from lib.registry import (  # noqa: E402
    ALL_FEATURES,
    LEGACY_FEATURES,
    PIPELINE_FEATURES,
    SkipPendingImpl,
    clear_registry,
    discover_tests,
    e2e_test,
    filter_tests,
    normalize_features,
    run_tests,
)

_NO_PROXY_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def _snapshot_dir(path: Path) -> dict[str, tuple[int, int]]:
    """Snapshot file relative paths -> (size, mtime_ns) without mutating anything."""
    if not path.exists():
        return {}
    snap: dict[str, tuple[int, int]] = {}
    for p in sorted(path.rglob("*")):
        if p.is_file():
            st = p.stat()
            snap[p.relative_to(path).as_posix()] = (st.st_size, st.st_mtime_ns)
    return snap


def _direct_http(
    method: str,
    url: str,
    body: dict[str, Any] | None = None,
    headers: dict[str, str] | None = None,
    timeout: float = 5.0,
) -> tuple[int, bytes]:
    data = json.dumps(body).encode("utf-8") if body is not None else None
    hdrs = dict(headers or {})
    if body is not None:
        hdrs.setdefault("Content-Type", "application/json")
    req = urllib.request.Request(url, data=data, headers=hdrs, method=method)
    try:
        with _NO_PROXY_OPENER.open(req, timeout=timeout) as resp:
            return int(resp.status), resp.read()
    except urllib.error.HTTPError as exc:
        return int(exc.code), exc.read()


def _direct_http_timeout(method: str, url: str, timeout: float = 0.1) -> tuple[int, bytes]:
    req = urllib.request.Request(url, method=method)
    with _NO_PROXY_OPENER.open(req, timeout=timeout) as resp:
        return int(resp.status), resp.read()


def check_registry_and_cli() -> None:
    """Verify decorator registry, tier/feature filtering, progressive/strict exit codes, and CLI."""
    engine_root = find_engine_root(E2E_ROOT)
    with IsolatedEnv(prefix="aether_sc_reg_") as iso:
        fake_e2e = iso.work / "fake_e2e"
        (fake_e2e / "tier1").mkdir(parents=True)
        (fake_e2e / "tier2").mkdir(parents=True)
        (fake_e2e / "tier3").mkdir(parents=True)  # empty tier dir

        (fake_e2e / "tier1" / "test_alpha.py").write_text(
            "from lib.registry import SkipPendingImpl, e2e_test\n\n"
            "@e2e_test('T1_ALPHA', tier=1, features=['F1', 'F3'], title='Alpha passes')\n"
            "def test_alpha(ctx):\n"
            "    assert ctx.engine_root.is_dir()\n\n"
            "@e2e_test('T1_PEND', tier=1, features='F4', title='Pending studio', requires=('has_studio',), milestone='M4')\n"
            "def test_pend(ctx):\n"
            "    raise AssertionError('should not execute when cap missing')\n",
            encoding="utf-8",
        )
        (fake_e2e / "tier2" / "test_beta.py").write_text(
            "from lib.registry import SkipPendingImpl, e2e_test\n\n"
            "@e2e_test('T2_BETA', tier=2, features=['F14'], title='Beta dynamic skip')\n"
            "def test_beta(ctx):\n"
            "    raise SkipPendingImpl('synthetic pending')\n",
            encoding="utf-8",
        )

        # Repeated discover_tests(..., reset_registry=True) in the same process must re-register all tests
        discovered = discover_tests(fake_e2e, reset_registry=True)
        assert [t.id for t in discovered] == ["T1_ALPHA", "T1_PEND", "T2_BETA"], discovered

        discovered_repeat = discover_tests(fake_e2e, reset_registry=True)
        assert [t.id for t in discovered_repeat] == ["T1_ALPHA", "T1_PEND", "T2_BETA"], discovered_repeat

        filtered_f1 = filter_tests(discovered_repeat, tiers=[1], features=["F1"])
        assert [t.id for t in filtered_f1] == ["T1_ALPHA"]

        bins = discover_binaries(engine_root)
        caps = Capabilities(has_host=True, has_studio=False)

        prog_summary = run_tests(discovered_repeat, mode="progressive", engine_root=engine_root, binaries=bins, caps=caps)
        assert prog_summary.passed == 1
        assert prog_summary.skipped_pending == 2
        assert prog_summary.failed == 0
        assert prog_summary.errors == 0
        assert prog_summary.exit_code == 0

        strict_summary = run_tests(discovered_repeat, mode="strict", engine_root=engine_root, binaries=bins, caps=caps)
        assert strict_summary.skipped_pending == 2
        assert strict_summary.exit_code == 1

        report_file = iso.work / "report.json"
        report_file.write_text(prog_summary.to_json(), encoding="utf-8")
        parsed_report = json.loads(report_file.read_text(encoding="utf-8"))
        assert parsed_report["total"] == 3
        assert parsed_report["by_tier"]["1"]["passed"] == 1
        assert parsed_report["by_feature"]["F14"]["skipped_pending"] == 1

        # Reset global registry & e2e_discovered_* modules via discover_tests(..., reset_registry=True)
        assert discover_tests(iso.work / "empty_e2e", reset_registry=True) == []

        # Synthetic CLI root with zero dependency on workspace capabilities (invariant across M1-M7)
        cli_e2e = iso.work / "cli_e2e"
        (cli_e2e / "tier1").mkdir(parents=True)
        (cli_e2e / "tier2").mkdir(parents=True)
        (cli_e2e / "tier1" / "test_cli_pass.py").write_text(
            "from lib.registry import e2e_test\n\n"
            "@e2e_test('T1_CLI_PASS', tier=1, features=['F1', 'F3'], title='CLI pass')\n"
            "def test_cli_pass(ctx):\n"
            "    assert ctx.engine_root.is_dir()\n",
            encoding="utf-8",
        )
        (cli_e2e / "tier2" / "test_cli_skip.py").write_text(
            "from lib.registry import SkipPendingImpl, e2e_test\n\n"
            "@e2e_test('T2_CLI_SKIP', tier=2, features=['F14'], title='CLI skip pending')\n"
            "def test_cli_skip(ctx):\n"
            "    raise SkipPendingImpl('synthetic cli pending')\n",
            encoding="utf-8",
        )

        cli_prog_json = iso.work / "cli_prog_report.json"
        cli_strict_json = iso.work / "cli_strict_report.json"

        cli_cases = (
            (["--tests-root", str(iso.work / "nonexistent_e2e")], 2),
            (["--tests-root", str(cli_e2e), "--list"], 0),
            (["--tests-root", str(cli_e2e), "--mode", "progressive", "--report-json", str(cli_prog_json)], 0),
            (["--tests-root", str(cli_e2e), "--mode", "strict", "--report-json", str(cli_strict_json)], 1),
            (["--tests-root", str(cli_e2e), "--tier", "1", "--feature", "F1", "--mode", "strict"], 0),
        )
        for cli_args, expected_rc in cli_cases:
            proc = subprocess.run(
                [sys.executable, str(E2E_ROOT / "run_e2e.py"), *cli_args],
                cwd=str(engine_root),
                capture_output=True,
                text=True,
                timeout=45.0,
                check=False,
            )
            assert proc.returncode == expected_rc, (
                f"run_e2e.py {cli_args} returned {proc.returncode} (expected {expected_rc})\n"
                f"{proc.stdout}\n{proc.stderr}"
            )
            if "--list" in cli_args:
                assert "Discovered 2 E2E test(s)" in proc.stdout, proc.stdout
                assert "T1_CLI_PASS" in proc.stdout and "T2_CLI_SKIP" in proc.stdout, proc.stdout

        prog_data = json.loads(cli_prog_json.read_text(encoding="utf-8"))
        assert prog_data["total"] == 2
        assert prog_data["passed"] == 1
        assert prog_data["skipped_pending"] == 1
        assert prog_data["failed"] == 0
        assert prog_data["errors"] == 0
        assert prog_data["exit_code"] == 0

        strict_data = json.loads(cli_strict_json.read_text(encoding="utf-8"))
        assert strict_data["total"] == 2
        assert strict_data["passed"] == 1
        assert strict_data["skipped_pending"] == 1
        assert strict_data["failed"] == 0
        assert strict_data["errors"] == 0
        assert strict_data["exit_code"] == 1

    # Non-executing --list checks against the real tests/e2e root
    list_all = subprocess.run(
        [sys.executable, str(E2E_ROOT / "run_e2e.py"), "--list"],
        cwd=str(engine_root),
        capture_output=True,
        text=True,
        timeout=45.0,
        check=False,
    )
    assert list_all.returncode == 0, f"run_e2e.py --list failed: {list_all.returncode}\n{list_all.stdout}\n{list_all.stderr}"
    m = re.search(r"Discovered (\d+) E2E test\(s\)", list_all.stdout)
    assert m is not None and int(m.group(1)) >= 266, list_all.stdout
    for tier_tag in ("| T1 |", "| T2 |", "| T3 |", "| T4 |"):
        assert tier_tag in list_all.stdout, f"Missing {tier_tag} in --list output"
    t1_count = sum(1 for line in list_all.stdout.splitlines() if "| T1 |" in line)
    t2_count = sum(1 for line in list_all.stdout.splitlines() if "| T2 |" in line)
    t3_count = sum(1 for line in list_all.stdout.splitlines() if "| T3 |" in line)
    t4_count = sum(1 for line in list_all.stdout.splitlines() if "| T4 |" in line)
    assert t1_count >= 115 and t2_count >= 115 and t3_count >= 24 and t4_count >= 12, (
        t1_count, t2_count, t3_count, t4_count
    )

    list_filtered = subprocess.run(
        [sys.executable, str(E2E_ROOT / "run_e2e.py"), "--tier", "1", "--feature", "F1,F3", "--list"],
        cwd=str(engine_root),
        capture_output=True,
        text=True,
        timeout=45.0,
        check=False,
    )
    assert list_filtered.returncode == 0, (
        f"run_e2e.py --tier 1 --feature F1,F3 --list failed: {list_filtered.returncode}\n"
        f"{list_filtered.stdout}\n{list_filtered.stderr}"
    )
    assert "Discovered " in list_filtered.stdout, list_filtered.stdout
    filtered_lines = [line for line in list_filtered.stdout.splitlines() if " | T" in line]
    assert len(filtered_lines) > 0 and all("| T1 |" in line for line in filtered_lines), filtered_lines


def check_isolated_env_and_capabilities() -> None:
    """Verify IsolatedEnv scrubs env vars and never touches real user state, plus Capabilities probing."""
    engine_root = find_engine_root(E2E_ROOT)
    bins = discover_binaries(engine_root)
    assert bins.aether_host is not None and bins.aether_host.is_file(), "aether-host.exe missing"
    assert bins.saas_server is not None and bins.saas_server.is_file(), "saas/server.mjs missing"
    assert bins.node is not None and bins.node.is_file(), "node missing"
    assert bins.dxc is not None and bins.dxc.is_file(), "dxc.exe missing"
    assert bins.signtool is not None and bins.signtool.is_file(), "signtool.exe missing"

    caps = probe_capabilities(bins)
    assert caps.has_host is True
    assert caps.has_saas is True
    assert "native_cook_and_package" in caps.tools
    assert "aether://engine/state" in caps.resources

    sandbox_root: Path
    with IsolatedEnv(prefix="aether_sc_iso_") as iso:
        sandbox_root = iso.root
        env = iso.build_env()
        assert env["LOCALAPPDATA"] == str(iso.localappdata)
        assert env["PSModuleAnalysisCachePath"] == str(
            iso.localappdata / "Microsoft" / "Windows" / "PowerShell" / "ModuleAnalysisCache"
        )
        assert env["AETHER_ENTITLEMENTS_PATH"] == str(iso.entitlements_path)
        assert env["STRIPE_SECRET_KEY"] == ""
        for key in ("OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GEMINI_API_KEY"):
            assert key not in env
        assert sandbox_root.is_dir()
    assert not sandbox_root.exists(), f"IsolatedEnv cleanup left {sandbox_root}"

    # Read-only (0o444) files & directories must be cleaned up immediately without 5.5s retry stalls
    ro_root: Path
    with IsolatedEnv(prefix="aether_sc_ro_") as ro_iso:
        ro_root = ro_iso.root
        nested_ro_dir = ro_iso.work / "deep" / "ro_dir"
        nested_ro_dir.mkdir(parents=True, exist_ok=True)
        ro_file = nested_ro_dir / "readonly.txt"
        ro_file.write_text("immutable fixture", encoding="utf-8")
        os.chmod(ro_file, 0o444)
        os.chmod(nested_ro_dir, 0o444)
        t_exit = time.perf_counter()
    exit_elapsed = time.perf_counter() - t_exit
    assert not ro_root.exists(), f"IsolatedEnv failed to delete 0o444 read-only tree: {ro_root}"
    assert exit_elapsed < 2.0, f"IsolatedEnv read-only cleanup took too long ({exit_elapsed:.2f}s)"


def check_mock_byok_and_host_integration() -> None:
    """Verify MockByokServer across all 9 HTTP providers + fault injection + real HostHttpClient BYOK calls."""
    engine_root = find_engine_root(E2E_ROOT)
    bins = discover_binaries(engine_root)

    with IsolatedEnv(prefix="aether_sc_byok_") as iso, MockByokServer() as mock_srv:
        assert create_mock_forge3d_dir is mock_srv_create_forge3d_dir
        forge_dir = create_mock_forge3d_dir(iso.forge3d)
        assert (forge_dir / "generate.py").is_file()
        nested_forge_out = iso.work / "nested" / "sub" / "forge_out.glb"
        forge_proc = subprocess.run(
            [sys.executable, str(forge_dir / "generate.py"), "--prompt", "crate", "--output", str(nested_forge_out)],
            capture_output=True,
            text=True,
            timeout=10.0,
            check=False,
        )
        assert forge_proc.returncode == 0, forge_proc.stderr
        assert nested_forge_out.is_file() and nested_forge_out.read_bytes()[:4] == b"glTF"

        # 1) Direct HTTP contract & fault-injection checks for all 9 providers
        st, raw = _direct_http("GET", f"{mock_srv.endpoint_for('openai_codex')}/models", headers={"Authorization": "Bearer sk-test"})
        assert st == 200 and b"gpt-5.2-codex" in raw
        st, raw = _direct_http("POST", f"{mock_srv.endpoint_for('anthropic_claude')}/messages", body={"messages": []})
        assert st == 200 and b"Mock Anthropic Claude" in raw
        st, raw = _direct_http("POST", f"{mock_srv.endpoint_for('google_gemini')}/models/gemini-2.5-pro:generateContent", body={})
        assert st == 200 and b"Mock Google Gemini" in raw
        st, raw = _direct_http("GET", f"{mock_srv.endpoint_for('local_ollama')}/models")
        assert st == 200 and b"qwen2.5-coder:14b" in raw
        st, raw = _direct_http("GET", f"{mock_srv.endpoint_for('meshy')}/text-to-3d/meshy_task_001")
        assert st == 200 and b"SUCCEEDED" in raw
        meshy_glb_url = json.loads(raw)["model_urls"]["glb"]
        st, glb_raw = _direct_http("GET", meshy_glb_url)
        assert st == 200 and glb_raw[:4] == b"glTF", (st, glb_raw[:16])

        st, raw = _direct_http("GET", f"{mock_srv.endpoint_for('tripo')}/task/tripo_task_001")
        assert st == 200 and b"success" in raw
        tripo_glb_url = json.loads(raw)["data"]["output"]["model"]
        st, tripo_glb_raw = _direct_http("GET", tripo_glb_url)
        assert st == 200 and tripo_glb_raw[:4] == b"glTF", (st, tripo_glb_raw[:16])

        st, raw = _direct_http("GET", f"{mock_srv.endpoint_for('rodin')}/status")
        assert st == 200 and b"Done" in raw
        st, raw = _direct_http("POST", f"{mock_srv.endpoint_for('elevenlabs')}/sound-generation", body={"text": "boom"})
        assert st == 200 and raw[:4] == b"RIFF" and raw[8:12] == b"WAVE"
        st, raw = _direct_http("POST", f"{mock_srv.endpoint_for('skybox')}/skybox", body={"prompt": "nebula"})
        assert st == 200 and isinstance(json.loads(raw)["id"], int)
        st, raw = _direct_http("GET", f"{mock_srv.endpoint_for('skybox')}/imagine/requests/98765")
        assert st == 200
        skybox_hdr_url = json.loads(raw)["file_url"]
        st, hdr_raw = _direct_http("GET", skybox_hdr_url)
        assert st == 200 and hdr_raw.startswith(b"#?RADIANCE"), (st, hdr_raw[:32])

        # Fault injection direct check
        mock_srv.set_fault("tripo", status=503, body={"error": "upstream_down"})
        st, _ = _direct_http("GET", f"{mock_srv.endpoint_for('tripo')}/user/balance")
        assert st == 503
        mock_srv.set_fault("rodin", invalid_json=True)
        st, raw = _direct_http("POST", f"{mock_srv.endpoint_for('rodin')}/rodin", body={})
        assert st == 200 and raw == b"{not-valid-json"
        mock_srv.set_fault("meshy", delay_s=0.5)
        try:
            _direct_http_timeout("GET", f"{mock_srv.endpoint_for('meshy')}/text-to-3d", timeout=0.1)
            raise AssertionError("Expected timeout on delayed mock route")
        except (TimeoutError, urllib.error.URLError, OSError):
            pass
        mock_srv.clear_faults()
        mock_srv.clear_requests()

        # 2) Real aether-host.exe BYOK sign-in, agent chat, asset generation, and fault fallback
        with HostProcess(bins.aether_host, iso, env_overrides={"FORGE3D_HOME": str(forge_dir)}) as host:
            assert host.client is not None
            for prov in HTTP_BYOK_PROVIDERS:
                res = host.client.call(
                    "native_ai_accounts",
                    {
                        "action": "sign_in",
                        "provider": prov,
                        "api_key": f"e2e_key_{prov}",
                        "endpoint": mock_srv.endpoint_for(prov),
                    },
                )
                assert res.get("ok") is True and res["provider"]["id"] == prov, res

            # Coding LLM providers (live mock response -> fallback not triggered)
            for llm_prov in ("openai_codex", "anthropic_claude", "google_gemini", "local_ollama"):
                chat_res = host.client.call(
                    "native_ai_agent_chat",
                    {"provider": llm_prov, "prompt": "Inspect the current scene", "auto_execute": False},
                )
                assert chat_res.get("fallback") is not True, f"{llm_prov} unexpectedly fell back: {chat_res}"
                assert "Mock " in str(chat_res.get("reply", "")), chat_res

            # Fault injection on openai_codex -> must fall back gracefully without crashing host
            mock_srv.set_fault("openai_codex", status=500)
            fb_res = host.client.call(
                "native_ai_agent_chat",
                {"provider": "openai_codex", "prompt": "Build a crate", "auto_execute": False},
            )
            assert fb_res.get("fallback") is True, fb_res
            assert fb_res.get("requested_provider") == "openai_codex", fb_res
            mock_srv.clear_faults()

            # Asset generation HTTP providers + forge3d_local
            for asset_prov in ("meshy", "tripo", "rodin", "elevenlabs", "skybox", "forge3d_local"):
                gen_res = host.client.call(
                    "native_ai_generate_asset",
                    {"provider": asset_prov, "prompt": "Sci-fi crate", "auto_spawn": False},
                )
                assert gen_res.get("ok") is True, f"{asset_prov} failed: {gen_res}"
                if asset_prov == "skybox":
                    assert '"' not in str(gen_res.get("poll_url", "")), gen_res

            # Verify recorded auth headers for key providers
            openai_reqs = mock_srv.requests_for("openai_codex")
            assert any(r.headers.get("authorization") == "Bearer e2e_key_openai_codex" for r in openai_reqs)
            claude_reqs = mock_srv.requests_for("anthropic_claude")
            assert any(
                r.headers.get("x-api-key") == "e2e_key_anthropic_claude"
                and r.headers.get("anthropic-version") == "2023-06-01"
                for r in claude_reqs
            )
            gemini_reqs = mock_srv.requests_for("google_gemini")
            assert any(r.headers.get("x-goog-api-key") == "e2e_key_google_gemini" for r in gemini_reqs)
            eleven_reqs = mock_srv.requests_for("elevenlabs")
            assert any(r.headers.get("xi-api-key") == "e2e_key_elevenlabs" for r in eleven_reqs)


def check_saas_and_host_and_inspectors() -> None:
    """Verify SaasProcess, HostProcess/MCP/AgentStdio, ApakInspector, Porting, and PE/leak inspectors."""
    engine_root = find_engine_root(E2E_ROOT)
    bins = discover_binaries(engine_root)

    real_localappdata_aether = Path(os.environ.get("LOCALAPPDATA", "")) / "AetherEngine"
    real_saas_data = engine_root / "saas" / ".data"
    real_packaged = engine_root.parent / "evidence" / "packaged-game"
    snap_local_before = _snapshot_dir(real_localappdata_aether)
    snap_saas_before = _snapshot_dir(real_saas_data)
    snap_pkg_before = _snapshot_dir(real_packaged)

    with IsolatedEnv(prefix="aether_sc_e2e_") as iso:
        # 1) SaasProcess + SaasClient full lifecycle (mock Stripe mode)
        with SaasProcess(bins.node, bins.saas_server, iso) as saas:
            assert saas.client is not None
            st, health = saas.client.health()
            assert st == 200 and health["ok"] is True

            st, tiers = saas.client.license_tiers()
            assert st == 200 and tiers["royalty_percent"] == 0 and len(tiers["tiers"]) == 4

            st, co = saas.client.checkout(tier="studio", email="e2e@aether.local")
            assert st == 200 and co["tier"] == "studio" and "key=" in co["url"]
            api_key = urllib.parse.parse_qs(urllib.parse.urlparse(co["url"]).query)["key"][0]

            st, ent = saas.client.entitlement(api_key)
            assert st == 200 and ent["entitled"] is True and ent["tier"] == "studio"

            st, unauth = saas.client.get_agent_tools(api_key="")
            assert st == 401, unauth

            st, lease_resp = saas.client.license_lease(api_key=api_key, tier="studio", ttl_days=14)
            assert st == 200 and lease_resp["ok"] is True
            v2_token = lease_resp["token"]
            assert v2_token.startswith("aeth_lic_v2.")

            st, ver = saas.client.license_verify(v2_token)
            assert st == 200 and ver["valid"] is True and ver["tier"] == "studio"

            # v2 Ed25519 token inspector check
            parsed_v2 = parse_license_token(v2_token)
            assert (
                parsed_v2.version == 2
                and parsed_v2.payload["tier"] == "studio"
                and len(parsed_v2.signature_bytes) == 64
            )

            # Synthetic v1 token inspector & HMAC check (preserves verify_v1_hmac coverage)
            import base64
            import hashlib
            import hmac
            import json as _json

            _syn_payload_b64 = (
                base64.urlsafe_b64encode(
                    _json.dumps(
                        {"version": 1, "tier": "studio", "customer_id": "cus_selfcheck"},
                        separators=(",", ":"),
                    ).encode("utf-8")
                )
                .decode("ascii")
                .rstrip("=")
            )
            _syn_sig_hex = hmac.new(
                b"aether-dev-signing-secret-change-in-prod",
                _syn_payload_b64.encode("ascii"),
                hashlib.sha256,
            ).hexdigest()
            syn_v1_token = f"aeth_lic_v1.{_syn_payload_b64}.{_syn_sig_hex}"
            parsed_v1 = parse_license_token(syn_v1_token)
            assert parsed_v1.version == 1 and parsed_v1.payload["tier"] == "studio"
            assert verify_v1_hmac(syn_v1_token, "aether-dev-signing-secret-change-in-prod") is True
            assert verify_v1_hmac(syn_v1_token, "wrong-secret") is False

            st, onb = saas.client.onboarding(api_key=api_key, name="E2ESpace", goal="test")
            assert st == 200 and onb["workspaceName"] == "E2ESpace"

            st, portal = saas.client.portal(api_key=api_key)
            assert st == 200 and "url" in portal

        # 2) Signed Stripe webhook test in separate SaasProcess
        wh_secret = "whsec_e2e_selfcheck_secret"
        with SaasProcess(
            bins.node,
            bins.saas_server,
            iso,
            env_overrides={"STRIPE_WEBHOOK_SECRET": wh_secret},
        ) as saas_wh:
            assert saas_wh.client is not None
            event = {
                "id": "evt_e2e_001",
                "type": "checkout.session.completed",
                "data": {
                    "object": {
                        "id": "cs_e2e_001",
                        "customer": "cus_e2e_001",
                        "subscription": "sub_e2e_001",
                        "customer_details": {"email": "wh@aether.local"},
                    }
                },
            }
            st, wh_ok = saas_wh.client.webhook(event, webhook_secret=wh_secret)
            assert st == 200 and wh_ok.get("received") is True, (st, wh_ok)
            st, wh_bad = saas_wh.client.webhook(event, signature="t=1,v1=0000")
            assert st == 400, (st, wh_bad)

            # Test sign_stripe_webhook directly
            sig = sign_stripe_webhook(b"{}", wh_secret, timestamp=1700000000)
            assert sig.startswith("t=1700000000,v1=") and len(sig.split("v1=")[1]) == 64

        # 3) HostProcess + HostHttpClient + license activation + cook + port + asset import
        with HostProcess(bins.aether_host, iso) as host:
            assert host.client is not None
            h = host.client.health()
            assert "protocol" in h or "entities" in h
            intro = host.client.introspect()
            assert "tools" in intro or "first_try_guide" in intro
            tools = host.client.tools_json()
            assert tools.get("protocol") == "aether.agent.v1" and len(tools.get("tools", [])) > 10

            jpg, jpg_hdrs = host.client.frame_fast()
            assert jpg[:2] == b"\xff\xd8" and "x-aether-ms" in jpg_hdrs
            png = host.client.frame_png()
            assert png[:8] == b"\x89PNG\r\n\x1a\n"
            step_jpg, _ = host.client.viewport_step(frames=1, look_yaw=0.1)
            assert step_jpg[:2] == b"\xff\xd8"

            # Activate v2 Ed25519 license on host
            act = host.client.call("native_license", {"action": "activate", "lease_token": v2_token})
            assert act.get("active") is True and act.get("tier") == "studio", act
            st_lic = host.client.call("native_license", {"action": "status"})
            assert st_lic.get("active") is True and st_lic.get("tier") == "studio", st_lic
            deact = host.client.call("native_license", {"action": "deactivate"})
            assert deact.get("active") is False, deact

            # Cook & package into explicit temp dir -> ApakInspector
            cook_dir = iso.cook_out / "pkg_v1"
            cook_res = host.client.call(
                "native_cook_and_package",
                {"output_dir": str(cook_dir), "target": "windows", "texture_dim": 32},
            )
            assert cook_res.get("ok") is True, cook_res
            apak_path = cook_dir / "game.apak"
            assert apak_path.is_file()
            assert is_encrypted_apak(apak_path) is False
            bundle = parse_apak_v1(apak_path)
            assert bundle.header.entry_count == 5
            ok, errs = verify_apak_v1_checksums(apak_path)
            assert ok and not errs, errs

            # Tamper 1 byte -> verify_apak_v1_checksums must detect corruption
            tampered_path = iso.work / "tampered.apak"
            raw_apak = bytearray(apak_path.read_bytes())
            raw_apak[20] ^= 0xFF
            tampered_path.write_bytes(bytes(raw_apak))
            ok_bad, errs_bad = verify_apak_v1_checksums(tampered_path)
            assert not ok_bad and errs_bad

            # Asset fixtures & import round-trips
            glb_path = write_minimal_glb(iso.work / "tri.glb")
            imp_glb = host.client.call("native_import_asset", {"path": str(glb_path)})
            assert "imported" in imp_glb, imp_glb

            obj_path = write_minimal_obj(iso.work / "tri.obj", with_mtl=True)
            imp_obj = host.client.call("native_import_asset", {"path": str(obj_path)})
            assert "imported" in imp_obj, imp_obj

            wav_path = write_minimal_wav(iso.work / "tone.wav")
            wav_bytes = wav_path.read_bytes()
            assert wav_bytes[:4] == b"RIFF" and wav_bytes[36:40] == b"data"

            proj_json = write_aether_project_json(iso.work / "scene.aether.json")
            load_res = host.client.call("native_load_project", {"path": str(proj_json)})
            assert isinstance(load_res, dict), load_res
            scene_txt = write_aether_scene_text(iso.work / "scene.aether")
            assert 'scene "E2EDeterministicScene"' in scene_txt.read_text(encoding="utf-8")

            # Unity, Unreal, and .aetherport fixtures -> native_port_project & /api/port/upload
            unity_dir = create_unity_project_fixture(iso.work / "unity_proj")
            port_u = host.client.call(
                "native_port_project",
                {"action": "port_dir", "path": str(unity_dir), "engine": "unity", "apply_to_scene": True},
            )
            assert len(port_u.get("entities", [])) >= 1, port_u

            unreal_dir = create_unreal_project_fixture(iso.work / "unreal_proj")
            port_ue = host.client.call(
                "native_port_project",
                {"action": "port_dir", "path": str(unreal_dir), "engine": "unreal", "apply_to_scene": True},
            )
            assert len(port_ue.get("entities", [])) >= 1, port_ue

            ap_dir = create_aetherport_bundle(iso.work / "bundle.aetherport", engine="unity", as_zip=False)
            ap_zip = create_aetherport_bundle(iso.work / "bundle_zip.aetherport", engine="unreal", as_zip=True)
            assert (ap_dir / "manifest.json").is_file() and ap_zip.is_file()
            export_json = (ap_dir / "aether_unity_export.json").read_text(encoding="utf-8")
            up_res = host.client.port_upload({"aether_unity_export.json": export_json}, engine="unity")
            assert len(up_res.get("entities", [])) >= 1, up_res

        # 4) McpStdioClient real process
        with McpStdioClient(bins.aether_host, iso) as mcp:
            init = mcp.initialize()
            assert init["protocolVersion"] == "2024-11-05"
            mcp.notify("notifications/initialized")
            assert mcp.ping() == {}
            res_list = mcp.list_resources()
            assert any(r["uri"] == "aether://engine/state" for r in res_list)
            state_doc = mcp.read_resource("aether://engine/state")
            assert isinstance(state_doc, dict)
            prompts = mcp.list_prompts()
            assert len(prompts) >= 3
            tools_list = mcp.list_tools()
            assert any(t["name"] == "native_scene_graph" for t in tools_list)
            sg, is_err = mcp.call_tool("native_scene_graph", {"action": "inspect"})
            assert not is_err and isinstance(sg, dict)

        # 5) AgentStdioClient real process
        with AgentStdioClient(bins.aether_host, iso) as agent:
            sg2 = agent.call("native_scene_graph", {"action": "inspect"})
            assert isinstance(sg2, dict)

        # 6) StudioProcess & PlayerProcess skip check when not yet built
        if bins.aether_studio is None:
            try:
                StudioProcess(bins.aether_studio, iso)
                raise AssertionError("Expected SkipPendingImpl for missing aether-studio.exe")
            except SkipPendingImpl:
                pass
        if bins.aether_player is None:
            try:
                PlayerProcess(bins.aether_player, iso)
                raise AssertionError("Expected SkipPendingImpl for missing aether-player.exe")
            except SkipPendingImpl:
                pass

        # 7) Synthetic aeth_lic_v2, PE imports, secret scan, release-dir audit, read-only fixtures
        v2_payload = base64.urlsafe_b64encode(
            json.dumps(
                {
                    "version": 2,
                    "license_id": "lic_v2_001",
                    "customer_id": "cus_001",
                    "tier": "enterprise",
                    "machine_id": "0123456789abcdef",
                    "issued_at_unix": 1700000000,
                    "expires_at_unix": 1702592000,
                    "offline_grace_days": 14,
                    "features": ["ray_tracing"],
                }
            ).encode("utf-8")
        ).decode("ascii").rstrip("=")
        v2_sig = base64.urlsafe_b64encode(b"\xab" * 64).decode("ascii").rstrip("=")
        parsed_v2 = parse_license_token(f"aeth_lic_v2.{v2_payload}.{v2_sig}")
        assert parsed_v2.version == 2 and len(parsed_v2.signature_bytes) == 64

        # Strict base64url rejection for !, standard +/, and whitespace
        std_b64_sig = base64.b64encode(b"\xfb\xff" * 32).decode("ascii").rstrip("=")
        assert "+" in std_b64_sig or "/" in std_b64_sig
        for bad_sig in (
            f"!!{v2_sig}",
            f"!!{v2_sig[2:]}",
            std_b64_sig,
            f"{v2_sig[:10]} {v2_sig[11:]}",
            f"{v2_sig[:10]}\n{v2_sig[11:]}",
        ):
            try:
                parse_license_token(f"aeth_lic_v2.{v2_payload}.{bad_sig}")
                raise AssertionError(f"Expected ValueError for non-base64url signature {bad_sig!r}")
            except ValueError:
                pass
        try:
            parse_license_token(f"aeth_lic_v2.{v2_payload}\n.{v2_sig}")
            raise AssertionError("Expected ValueError for newline inside payload segment")
        except ValueError:
            pass

        pe = inspect_pe_imports(bins.aether_host)
        assert pe.is_pe32_plus is True
        assert "kernel32.dll" in pe.dlls
        assert "ws2_32.dll" in pe.dlls
        assert any(s.startswith("ORD:") for s in pe.dll_imports["ws2_32.dll"])

        sentinel_hits = scan_binary_for_secret(bins.aether_host, ["AETHER_E2E_IMPOSSIBLE_SENTINEL_998877"])
        assert sentinel_hits == []

        synth_bin = iso.work / "synth_blob.bin"
        synth_bin.write_bytes(b"\x00\x01" + b"SECRET_UTF8_TOKEN" + b"\x00" + "SECRET_U16".encode("utf-16le"))
        hits = scan_binary_for_secret(synth_bin, ["SECRET_UTF8_TOKEN", "SECRET_U16"])
        assert len(hits) == 2

        # Multi-KB regex straddling chunk boundary must be caught via >=64 KiB regex overlap
        boundary_bin = iso.work / "boundary_regex.bin"
        chunk_sz = 128 * 1024
        multi_kb_secret = b"MULTI_KB_BEGIN_" + (b"X" * 3000) + b"_MULTI_KB_END"
        prefix_pad = b"\x00" * (chunk_sz - 1500)
        boundary_bin.write_bytes(prefix_pad + multi_kb_secret + (b"\x00" * 4096))
        regex_hits = scan_binary_for_secret(
            boundary_bin,
            [re.compile(rb"MULTI_KB_BEGIN_X{2000,4000}_MULTI_KB_END")],
            chunk_size=chunk_sz,
        )
        assert len(regex_hits) == 1 and regex_hits[0].offset == len(prefix_pad), regex_hits

        rel_dir = iso.work / "mock_release"
        rel_dir.mkdir(parents=True)
        for fname in ("aether-host.exe", "Launch_AetherStudio.bat", "COMMERCIAL_EULA.txt", "README_INSTALL.txt"):
            (rel_dir / fname).write_bytes(f"mock {fname}".encode("utf-8"))
        manifest_files = []
        for fname in ("aether-host.exe", "Launch_AetherStudio.bat", "COMMERCIAL_EULA.txt", "README_INSTALL.txt"):
            b = (rel_dir / fname).read_bytes()
            manifest_files.append({"file": fname, "bytes": len(b), "sha256": hashlib.sha256(b).hexdigest()})
        valid_manifest_obj = {
            "product": "Aether Studio",
            "version": "1.0.0-e2e",
            "built_at_utc": "2026-12-03T00:00:00Z",
            "license_enforce": False,
            "files": manifest_files,
        }
        (rel_dir / "RELEASE_MANIFEST.json").write_text(json.dumps(valid_manifest_obj), encoding="utf-8")
        clean_ok, clean_findings = audit_release_dir_no_leaks(rel_dir)
        assert clean_ok and not clean_findings, clean_findings

        # Path traversal in manifest (../outside.txt) must be rejected even if outside file exists
        outside_file = iso.work / "outside.txt"
        outside_bytes = b"outside payload"
        outside_file.write_bytes(outside_bytes)
        trav_manifest = dict(valid_manifest_obj)
        trav_manifest["files"] = [
            *manifest_files,
            {"file": "../outside.txt", "bytes": len(outside_bytes), "sha256": hashlib.sha256(outside_bytes).hexdigest()},
        ]
        (rel_dir / "RELEASE_MANIFEST.json").write_text(json.dumps(trav_manifest), encoding="utf-8")
        trav_ok, trav_findings = audit_release_dir_no_leaks(rel_dir)
        assert not trav_ok and trav_findings, "Expected path traversal rejection in manifest"

        # Incomplete manifest (omitting an allowlisted payload file) must be rejected
        incomplete_manifest = dict(valid_manifest_obj)
        incomplete_manifest["files"] = manifest_files[:-1]
        (rel_dir / "RELEASE_MANIFEST.json").write_text(json.dumps(incomplete_manifest), encoding="utf-8")
        inc_ok, inc_findings = audit_release_dir_no_leaks(rel_dir)
        assert not inc_ok and inc_findings, "Expected incomplete manifest rejection"

        # Duplicate manifest entries must be rejected
        dup_manifest = dict(valid_manifest_obj)
        dup_manifest["files"] = [*manifest_files, manifest_files[0]]
        (rel_dir / "RELEASE_MANIFEST.json").write_text(json.dumps(dup_manifest), encoding="utf-8")
        dup_ok, dup_findings = audit_release_dir_no_leaks(rel_dir)
        assert not dup_ok and dup_findings, "Expected duplicate manifest entry rejection"

        # Unlisted manifest entry (including RELEASE_MANIFEST.json itself) must be rejected
        unlisted_manifest = dict(valid_manifest_obj)
        rm_bytes = b"{}"
        unlisted_manifest["files"] = [
            *manifest_files,
            {"file": "RELEASE_MANIFEST.json", "bytes": len(rm_bytes), "sha256": hashlib.sha256(rm_bytes).hexdigest()},
        ]
        (rel_dir / "RELEASE_MANIFEST.json").write_text(json.dumps(unlisted_manifest), encoding="utf-8")
        unl_ok, unl_findings = audit_release_dir_no_leaks(rel_dir)
        assert not unl_ok and unl_findings, "Expected unlisted manifest entry rejection"

        # Restore valid manifest, then verify source/directory leak rules
        (rel_dir / "RELEASE_MANIFEST.json").write_text(json.dumps(valid_manifest_obj), encoding="utf-8")
        (rel_dir / "leak.rs").write_text("fn main() {}\n", encoding="utf-8")
        (rel_dir / "src").mkdir()
        bad_ok, bad_findings = audit_release_dir_no_leaks(rel_dir)
        assert not bad_ok and len(bad_findings) >= 2

        pub = existing_public_paths(engine_root)
        assert pub["scenes_index"].is_file() and pub["lantern_glb"].is_file()
        evals = existing_eval_paths(engine_root)
        assert len(evals) >= 1

    # Verify zero side-effects on real host/user directories
    assert _snapshot_dir(real_localappdata_aether) == snap_local_before, "%LOCALAPPDATA%\\AetherEngine was modified!"
    assert _snapshot_dir(real_saas_data) == snap_saas_before, "saas/.data was modified!"
    assert _snapshot_dir(real_packaged) == snap_pkg_before, "evidence/packaged-game was modified!"


def _run_loopback_ws_server(ready_q: list[int], stop_evt: threading.Event) -> None:
    """Minimal pure-stdlib RFC 6455 loopback server for WebSocketClient self-checks."""
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", 0))
    srv.listen(4)
    srv.settimeout(0.2)
    ready_q.append(int(srv.getsockname()[1]))

    def _send_unmasked(conn: socket.socket, opcode: int, payload: bytes, *, fin: bool = True) -> None:
        b1 = (0x80 if fin else 0x00) | (opcode & 0x0F)
        n = len(payload)
        if n < 126:
            hdr = struct.pack("!BB", b1, n)
        elif n <= 0xFFFF:
            hdr = struct.pack("!BBH", b1, 126, n)
        else:
            hdr = struct.pack("!BBQ", b1, 127, n)
        conn.sendall(hdr + payload)

    def _recv_exact(conn: socket.socket, buf: bytearray, n: int) -> bytes:
        while len(buf) < n:
            chunk = conn.recv(4096)
            if not chunk:
                raise EOFError("client closed")
            buf.extend(chunk)
        out = bytes(buf[:n])
        del buf[:n]
        return out

    try:
        while not stop_evt.is_set():
            try:
                conn, _ = srv.accept()
            except socket.timeout:
                continue
            with conn:
                conn.settimeout(3.0)
                raw = bytearray()
                while b"\r\n\r\n" not in raw:
                    c = conn.recv(4096)
                    if not c:
                        break
                    raw.extend(c)
                if b"\r\n\r\n" not in raw:
                    continue
                head_b, rest = bytes(raw).split(b"\r\n\r\n", 1)
                rx = bytearray(rest)
                key = ""
                for line in head_b.decode("latin-1").split("\r\n")[1:]:
                    if line.lower().startswith("sec-websocket-key:"):
                        key = line.split(":", 1)[1].strip()
                accept = base64.b64encode(
                    hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode("ascii")).digest()
                ).decode("ascii")
                conn.sendall(
                    (
                        "HTTP/1.1 101 Switching Protocols\r\n"
                        "Upgrade: websocket\r\n"
                        "Connection: Upgrade\r\n"
                        f"Sec-WebSocket-Accept: {accept}\r\n\r\n"
                    ).encode("ascii")
                )
                while not stop_evt.is_set():
                    try:
                        b1, b2 = _recv_exact(conn, rx, 2)
                    except (EOFError, OSError):
                        break
                    opcode = b1 & 0x0F
                    masked = bool(b2 & 0x80)
                    ln = b2 & 0x7F
                    if ln == 126:
                        (ln,) = struct.unpack("!H", _recv_exact(conn, rx, 2))
                    elif ln == 127:
                        (ln,) = struct.unpack("!Q", _recv_exact(conn, rx, 8))
                    mkey = _recv_exact(conn, rx, 4) if masked else b""
                    pl = _recv_exact(conn, rx, ln) if ln else b""
                    if masked and ln:
                        pl = bytes(b ^ mkey[i & 3] for i, b in enumerate(pl))
                    if opcode == 0x8:
                        _send_unmasked(conn, 0x8, struct.pack("!H", 1000))
                        break
                    if opcode == 0x9:
                        _send_unmasked(conn, 0xA, pl)
                    elif opcode == 0x1:
                        # Send fragmented text back to test reassembly
                        mid = len(pl) // 2
                        _send_unmasked(conn, 0x1, pl[:mid], fin=False)
                        _send_unmasked(conn, 0x9, b"hb")  # interleaved ping mid-fragment
                        _send_unmasked(conn, 0x0, pl[mid:], fin=True)
                    elif opcode == 0x2:
                        _send_unmasked(conn, 0x2, b"BIN:" + pl)
    finally:
        srv.close()


def check_pipeline_harness_extensions() -> None:
    """Verify P01..P17 registry/suite filtering, IsolatedEnv, WebSocketClient, CookProcess, ComfyUI/Forge3D mocks, and new inspectors/generators."""
    engine_root = find_engine_root(E2E_ROOT)

    # 1) Feature constants & shorthand normalization
    assert LEGACY_FEATURES == tuple(f"F{i}" for i in range(1, 24))
    assert PIPELINE_FEATURES == tuple(f"P{i:02d}" for i in range(1, 18))
    assert ALL_FEATURES == LEGACY_FEATURES + PIPELINE_FEATURES
    assert len(ALL_FEATURES) == 40
    assert normalize_features("p1,P09,p17,f3") == ("P01", "P09", "P17", "F3")
    for bad_feat in ("P0", "P18", "F0", "F24", "Q01"):
        try:
            normalize_features(bad_feat)
            raise AssertionError(f"Expected ValueError for invalid feature {bad_feat!r}")
        except ValueError:
            pass

    # 2) --suite filtering on synthetic root & real tests/e2e
    with IsolatedEnv(prefix="aether_sc_pipe_") as iso:
        suite_e2e = iso.work / "suite_e2e"
        (suite_e2e / "tier1").mkdir(parents=True)
        (suite_e2e / "tier1" / "test_mixed.py").write_text(
            "from lib.registry import e2e_test\n\n"
            "@e2e_test('T1_LEG', tier=1, features=['F1'], title='Legacy F1')\n"
            "def t_leg(ctx):\n"
            "    pass\n\n"
            "@e2e_test('T1_PIP', tier=1, features=['P1'], title='Pipeline P01')\n"
            "def t_pip(ctx):\n"
            "    assert t_pip._e2e_test_case.features == ('P01',)\n",
            encoding="utf-8",
        )
        all_t = discover_tests(suite_e2e, suite="all", reset_registry=True)
        assert [t.id for t in all_t] == ["T1_LEG", "T1_PIP"]
        leg_t = filter_tests(all_t, suite="legacy")
        assert [t.id for t in leg_t] == ["T1_LEG"]
        pip_t = filter_tests(all_t, suite="pipeline")
        assert [t.id for t in pip_t] == ["T1_PIP"]
        assert pip_t[0].features == ("P01",)
        assert filter_tests(all_t, suite="pipeline", features=["F1"]) == []

        for suite_arg, expected_id in (("legacy", "T1_LEG"), ("pipeline", "T1_PIP")):
            proc = subprocess.run(
                [sys.executable, str(E2E_ROOT / "run_e2e.py"), "--tests-root", str(suite_e2e), "--suite", suite_arg, "--list"],
                cwd=str(engine_root),
                capture_output=True,
                text=True,
                timeout=45.0,
                check=False,
            )
            assert proc.returncode == 0, proc.stderr
            assert expected_id in proc.stdout, proc.stdout

        # Real suite --list --suite legacy / pipeline
        real_leg = subprocess.run(
            [sys.executable, str(E2E_ROOT / "run_e2e.py"), "--suite", "legacy", "--list"],
            cwd=str(engine_root),
            capture_output=True,
            text=True,
            timeout=45.0,
            check=False,
        )
        assert real_leg.returncode == 0 and "Discovered 285 E2E test(s)" in real_leg.stdout, real_leg.stdout
        real_pip = subprocess.run(
            [sys.executable, str(E2E_ROOT / "run_e2e.py"), "--suite", "pipeline", "--list"],
            cwd=str(engine_root),
            capture_output=True,
            text=True,
            timeout=45.0,
            check=False,
        )
        assert real_pip.returncode == 0 and "[suite=pipeline" in real_pip.stdout, real_pip.stdout

        # 3) Env scrubbing & overrides + BinaryPaths + CookProcess + HostHttpClient helpers
        bins = discover_binaries(engine_root)
        assert hasattr(bins, "aether_cook") and hasattr(bins, "blender") and hasattr(bins, "npm_cmd")
        old_vals = {
            k: os.environ.get(k)
            for k in ("BLENDER_BIN", "AETHER_BLENDER", "COMFYUI_URL", "OLLAMA_HOST", "FORGE3D_API_URL")
        }
        try:
            os.environ["BLENDER_BIN"] = "C:\\fake\\blender.exe"
            os.environ["AETHER_BLENDER"] = "1"
            os.environ["COMFYUI_URL"] = "http://127.0.0.1:8189"
            os.environ["OLLAMA_HOST"] = "http://127.0.0.1:11434"
            os.environ["FORGE3D_API_URL"] = "http://127.0.0.1:8000"

            scrubbed = iso.build_env()
            for k in ("BLENDER_BIN", "AETHER_BLENDER", "COMFYUI_URL", "OLLAMA_HOST", "FORGE3D_API_URL"):
                assert k not in scrubbed, f"{k} leaked into scrubbed env"

            overridden = iso.build_env(
                blender_bin="C:\\Blender52\\blender.exe",
                aether_blender=True,
                comfyui_url="http://127.0.0.1:9991",
                ollama_host="http://127.0.0.1:9992",
                forge3d_api_url="http://127.0.0.1:9993",
            )
            assert overridden["BLENDER_BIN"] == "C:\\Blender52\\blender.exe"
            assert overridden["AETHER_BLENDER"] == "1"
            assert overridden["COMFYUI_URL"] == "http://127.0.0.1:9991"
            assert overridden["OLLAMA_HOST"] == "http://127.0.0.1:9992"
            assert overridden["FORGE3D_API_URL"] == "http://127.0.0.1:9993"
        finally:
            for k, v in old_vals.items():
                if v is None:
                    os.environ.pop(k, None)
                else:
                    os.environ[k] = v

        default_caps = Capabilities()
        assert default_caps.has("has_profiler_frame") is False
        assert default_caps.has("has_ws_viewport") is False
        assert default_caps.has("has_comfyui_provider") is False

        # CookProcess skips cleanly when aether-cook.exe is absent
        try:
            CookProcess(None, iso)
            raise AssertionError("Expected SkipPendingImpl for missing aether-cook.exe")
        except SkipPendingImpl:
            pass

        # HostHttpClient ws_viewport_url conversion
        hc = HostHttpClient("http://127.0.0.1:7878")
        assert hc.ws_viewport_url() == "ws://127.0.0.1:7878/ws/viewport"

        # 4) WebSocketClient RFC 6455 loopback test (text fragments, binary frame, ping/pong, close)
        ws_ports: list[int] = []
        ws_stop = threading.Event()
        ws_thread = threading.Thread(target=_run_loopback_ws_server, args=(ws_ports, ws_stop), daemon=True)
        ws_thread.start()
        try:
            deadline = time.monotonic() + 3.0
            while not ws_ports and time.monotonic() < deadline:
                time.sleep(0.01)
            assert ws_ports, "Loopback WS server failed to bind"
            with WebSocketClient(f"ws://127.0.0.1:{ws_ports[0]}/ws/viewport", timeout=3.0) as ws:
                ws.send_text("hello-aether-ws")
                assert ws.recv_text() == "hello-aether-ws"
                ws.send_binary(b"\x01\x02\x03FRAME")
                assert ws.recv_bytes() == b"BIN:\x01\x02\x03FRAME"
                ws.ping(b"ping1")
                op, pong_pl = ws.recv_frame()
                assert op == 0xA and pong_pl == b"ping1"
        finally:
            ws_stop.set()
            ws_thread.join(timeout=2.0)

        # WebSocketClient RFC 6455 negative protocol compliance regressions
        def _run_malformed_ws_once(raw_frames: bytes) -> int:
            srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
            srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            srv.bind(("127.0.0.1", 0))
            srv.listen(1)
            srv.settimeout(3.0)
            port = int(srv.getsockname()[1])

            def _serve() -> None:
                try:
                    conn, _ = srv.accept()
                    with conn:
                        conn.settimeout(2.0)
                        raw = bytearray()
                        while b"\r\n\r\n" not in raw:
                            c = conn.recv(4096)
                            if not c:
                                return
                            raw.extend(c)
                        head_b = bytes(raw).split(b"\r\n\r\n", 1)[0]
                        key = ""
                        for line in head_b.decode("latin-1").split("\r\n")[1:]:
                            if line.lower().startswith("sec-websocket-key:"):
                                key = line.split(":", 1)[1].strip()
                        accept = base64.b64encode(
                            hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode("ascii")).digest()
                        ).decode("ascii")
                        conn.sendall(
                            (
                                "HTTP/1.1 101 Switching Protocols\r\n"
                                "Upgrade: websocket\r\n"
                                "Connection: Upgrade\r\n"
                                f"Sec-WebSocket-Accept: {accept}\r\n\r\n"
                            ).encode("ascii")
                        )
                        conn.sendall(raw_frames + struct.pack("!BB", 0x81, 2) + b"ok")
                except OSError:
                    pass
                finally:
                    srv.close()

            t = threading.Thread(target=_serve, daemon=True)
            t.start()
            return port

        malformed_ws_cases = (
            ("reserved_opcode_0x3", struct.pack("!BB", 0x83, 3) + b"bad"),
            ("reserved_ctrl_opcode_0xB", struct.pack("!BB", 0x8B, 2) + b"hi"),
            ("fragmented_ping_0x9", struct.pack("!BB", 0x09, 2) + b"hi"),
            ("oversized_ping_126B", struct.pack("!BBH", 0x89, 126, 126) + (b"p" * 126)),
            ("invalid_utf8_text", struct.pack("!BB", 0x81, 3) + b"\xff\xfe\xfd"),
        )
        for label, bad_wire in malformed_ws_cases:
            bad_port = _run_malformed_ws_once(bad_wire)
            try:
                with WebSocketClient(f"ws://127.0.0.1:{bad_port}/ws/viewport", timeout=2.0) as bad_ws:
                    got = bad_ws.recv()
                    raise AssertionError(f"Expected WebSocketError for {label}, instead received {got!r}")
            except WebSocketError:
                pass

        # 5) MockComfyUiServer, MockForge3dServer & MockByokServer /comfyui + /forge3d routes
        with MockComfyUiServer() as comfy, MockForge3dServer() as forge, MockByokServer() as byok:
            for base_comfy in (comfy.base_url, byok.endpoint_for("comfyui_local")):
                st, raw = _direct_http("GET", f"{base_comfy}/system_stats")
                assert st == 200 and "devices" in json.loads(raw)
                st, raw = _direct_http("POST", f"{base_comfy}/prompt", body={"prompt": {"3": {}}})
                pid = json.loads(raw)["prompt_id"]
                assert st == 200 and pid.startswith("comfy_prompt_")
                st, raw = _direct_http("GET", f"{base_comfy}/history/{pid}")
                assert st == 200 and pid in json.loads(raw)
                st, png = _direct_http("GET", f"{base_comfy}/view?filename=out.png")
                assert st == 200 and png[:8] == b"\x89PNG\r\n\x1a\n"

            for base_forge in (forge.base_url, byok.endpoint_for("forge3d_local")):
                st, raw = _direct_http("GET", f"{base_forge}/api/health")
                assert st == 200 and json.loads(raw)["ok"] is True
                st, raw = _direct_http("GET", f"{base_forge}/api/presets")
                assert st == 200 and json.loads(raw)["default"] == "game"
                st, raw = _direct_http("POST", f"{base_forge}/api/jobs", body={"name": "crate", "preset": "game"})
                job = json.loads(raw)
                assert st == 201 and len(job["id"]) == 12
                st, raw = _direct_http("GET", f"{base_forge}/api/jobs/{job['id']}")
                assert st == 200 and json.loads(raw)["status"] == "done"
                st, glb_b = _direct_http("GET", f"{base_forge}/api/jobs/{job['id']}/files/crate.glb")
                assert st == 200 and glb_b[:4] == b"glTF"

            comfy.set_fault(status=503, body={"error": "comfy_busy"})
            st, _ = _direct_http("GET", f"{comfy.base_url}/system_stats")
            assert st == 503
            forge.set_fault(invalid_json=True)
            st, raw = _direct_http("GET", f"{forge.base_url}/api/health")
            assert st == 200 and raw == b"{not-valid-json"

        # 6) New generators & inspectors round-trips + negative checks
        bad_gltf = write_invalid_gltf(iso.work / "bad.gltf")
        bad_gltf_obj = json.loads(bad_gltf.read_text(encoding="utf-8"))
        assert bad_gltf_obj["scene"] == 99

        flac_p = write_minimal_flac(iso.work / "tone.flac")
        assert flac_p.read_bytes()[:4] == b"fLaC"
        ogg_p = write_minimal_ogg(iso.work / "tone.ogg")
        assert ogg_p.read_bytes()[:4] == b"OggS"
        opus_p = write_minimal_opus(iso.work / "tone.opus")
        assert b"OpusHead" in opus_p.read_bytes()

        wav_p = write_minimal_wav(iso.work / "tone.wav", sample_rate=44100, channels=2, frames=441)
        wav_info = parse_wav(wav_p)
        assert wav_info.channels == 2 and wav_info.sample_rate == 44100 and wav_info.frame_count == 441

        ink_p = write_ink_json(iso.work / "story.ink.json")
        assert json.loads(ink_p.read_text(encoding="utf-8"))["inkVersion"] == 21
        yarn_p = write_yarn_script(iso.work / "story.yarn")
        assert "title: Start" in yarn_p.read_text(encoding="utf-8")
        map_p = write_trenchbroom_map(iso.work / "arena.map")
        assert '"classname" "worldspawn"' in map_p.read_text(encoding="utf-8")
        ldtk_p = write_ldtk_json(iso.work / "world.ldtk")
        assert json.loads(ldtk_p.read_text(encoding="utf-8"))["levels"][0]["identifier"] == "Level_0"
        tmj_p = write_tiled_tmj(iso.work / "map.tmj")
        assert json.loads(tmj_p.read_text(encoding="utf-8"))["type"] == "map"

        hf_p = write_heightfield_png16(iso.work / "height.png", width=8, height=8)
        hf_bytes = hf_p.read_bytes()
        assert hf_bytes[:8] == b"\x89PNG\r\n\x1a\n"
        w, h, bd, ct = struct.unpack(">IIBB", hf_bytes[16:26])
        assert (w, h, bd, ct) == (8, 8, 16, 0)

        splat_p = write_splatmap_rgba_png(iso.work / "splat.png", width=8, height=8)
        sp_bytes = splat_p.read_bytes()
        assert sp_bytes[:8] == b"\x89PNG\r\n\x1a\n"
        sw, sh, sbd, sct = struct.unpack(">IIBB", sp_bytes[16:26])
        assert (sw, sh, sbd, sct) == (8, 8, 8, 6)

        glb_p = write_minimal_glb(iso.work / "tri.glb")
        glb_info = parse_glb(glb_p)
        assert glb_info.version == 2 and glb_info.bin_size == 104
        ok_glb, errs_glb = validate_glb(glb_p)
        assert ok_glb and not errs_glb, errs_glb
        ok_bad_glb, _ = validate_glb(b"NOPE" + glb_p.read_bytes()[4:])
        assert not ok_bad_glb

        meta_p = write_ai_provenance_fixture(iso.work / "wall.png.aether.meta")
        meta_doc = parse_aether_meta(meta_p)
        assert is_valid_uuid128(meta_doc["asset_id"], require_v4=True)
        ok_meta, errs_meta = validate_aether_meta(meta_p, require_uuid_v4=True, require_ai_provenance=True)
        assert ok_meta and not errs_meta, errs_meta
        ok_bad_meta, _ = validate_aether_meta({"asset_id": "not-a-uuid", "kind": "mesh", "source_hash": "zzzz"})
        assert not ok_bad_meta

        prov_manifest = {
            "assets": [
                {
                    "asset_id": meta_doc["asset_id"],
                    "path": "textures/wall.png",
                    "ai_provenance": build_ai_provenance_dict(),
                }
            ],
            "steam_disclosure": {"uses_generative_ai": True, "summary": "Pre-generated textures"},
            "usco_audit": {"human_authored_ratio": 0.65, "human_edits": ["uv_layout"]},
        }
        ok_pm, errs_pm = validate_provenance_manifest(prov_manifest)
        assert ok_pm and not errs_pm, errs_pm
        bad_pm = dict(prov_manifest)
        bad_pm["steam_disclosure"] = {"uses_generative_ai": False}
        ok_bad_pm, _ = validate_provenance_manifest(bad_pm)
        assert not ok_bad_pm

        vo_doc = {
            "integrated_lufs": -20.2,
            "words": [{"word": "Hello", "start": 0.0, "end": 0.35}],
            "facs_frames": [{"time": 0.1, "weights": [0.0] * 52}],
        }
        ok_vo, errs_vo = validate_vo_facs_json(vo_doc)
        assert ok_vo and not errs_vo, errs_vo
        ok_bad_vo, _ = validate_vo_facs_json({"integrated_lufs": -5.0, "words": [], "facs_frames": []})
        assert not ok_bad_vo

        scene_p = write_aether_scene_text(iso.work / "scene.aether")
        parsed_scene = parse_aether_scene_text(scene_p)
        assert parsed_scene["scene_name"] == "E2EDeterministicScene" and len(parsed_scene["entities"]) == 2
        ok_sc, errs_sc = validate_aether_scene_text(scene_p)
        assert ok_sc and not errs_sc, errs_sc
        v1_uid = str(uuid.uuid4())
        v1_txt = (
            'aether_scene v1 "TestV1" next_entity_id=2 next_material_id=1 active_camera=none\n'
            f'entity 1 "Hero" {{\n  asset_id = "{v1_uid}"\n  t = [0.0, 0.0, 0.0]\n}}\n'
        )
        parsed_v1_sc = parse_aether_scene_text(v1_txt)
        assert parsed_v1_sc["format"] == "aether_scene_v1" and parsed_v1_sc["asset_ids"] == [v1_uid]
        ok_v1_sc, errs_v1_sc = validate_aether_scene_text(v1_txt)
        assert ok_v1_sc and not errs_v1_sc, errs_v1_sc
        ok_nan_sc, _ = validate_aether_scene_text(v1_txt + 'entity 2 "Bad" { t = [NaN, 0, 0] }\n')
        assert not ok_nan_sc

        # Edge bypass regressions for inspectors.py (Challenger-reproduced mutations)
        # 1) Empty ai_provenance={} rejected when require_ai_provenance=True
        ok_empty_prov, _ = validate_aether_meta(
            {
                "asset_id": "11111111-2222-4333-8444-555566667777",
                "kind": "mesh",
                "source_hash": "deadbeef",
                "ai_provenance": {},
            },
            require_ai_provenance=True,
        )
        assert not ok_empty_prov, "Expected empty ai_provenance={} to be rejected"

        # 2) Empty primary asset_id="" must not fall back to uuid
        ok_empty_aid, _ = validate_aether_meta(
            {
                "asset_id": "",
                "uuid": "11111111-2222-4333-8444-555566667777",
                "kind": "mesh",
                "source_hash": "deadbeef",
            }
        )
        assert not ok_empty_aid, "Expected empty primary asset_id='' to be rejected"

        # 3) Boolean human_authored_ratio=True must be rejected
        ok_bool_ratio, _ = validate_aether_meta(
            {
                "asset_id": "11111111-2222-4333-8444-555566667777",
                "kind": "mesh",
                "source_hash": "deadbeef",
                "ai_provenance": {"origin": "ai_assisted", "human_authored_ratio": True},
            },
            require_ai_provenance=True,
        )
        assert not ok_bool_ratio, "Expected boolean human_authored_ratio=True to be rejected"

        # 4) Empty assets=[] in provenance manifest rejected by default
        ok_empty_assets, _ = validate_provenance_manifest(
            {"assets": [], "steam_disclosure": {}, "usco_audit": {}}
        )
        assert not ok_empty_assets, "Expected empty assets=[] in provenance manifest to be rejected"

        # 5) Non-dict ai_provenance in provenance manifest asset entry rejected
        ok_nondict_prov, _ = validate_provenance_manifest(
            {
                "assets": [{"asset_id": "11111111-2222-4333-8444-555566667777", "ai_provenance": "not_a_dict"}],
                "steam_disclosure": {},
                "usco_audit": {},
            }
        )
        assert not ok_nondict_prov, "Expected non-dict ai_provenance in manifest to be rejected"

        # 6) Empty steam_disclosure={} rejected when AI asset is present
        ok_empty_steam, _ = validate_provenance_manifest(
            {
                "assets": [
                    {
                        "asset_id": "11111111-2222-4333-8444-555566667777",
                        "ai_provenance": build_ai_provenance_dict(origin="ai_generated"),
                    }
                ],
                "steam_disclosure": {},
                "usco_audit": {},
            }
        )
        assert not ok_empty_steam, "Expected empty steam_disclosure={} with AI asset to be rejected"

        # 7) parse_wav rejects zero data_size and inflated/mismatched riff_size
        zero_data_wav = struct.pack(
            "<4sI4s4sIHHIIHH4sI",
            b"RIFF", 36, b"WAVE", b"fmt ", 16, 1, 2, 44100, 176400, 4, 16, b"data", 0,
        )
        try:
            parse_wav(zero_data_wav)
            raise AssertionError("Expected ValueError for WAV with data_size=0")
        except ValueError as exc:
            assert "empty" in str(exc).lower(), exc

        inflated_riff_wav = struct.pack(
            "<4sI4s4sIHHIIHH4sI",
            b"RIFF", 99999, b"WAVE", b"fmt ", 16, 1, 2, 44100, 176400, 4, 16, b"data", 4,
        ) + b"\x00\x00\x00\x00"
        try:
            parse_wav(inflated_riff_wav)
            raise AssertionError("Expected ValueError for WAV with inflated riff_size=99999")
        except ValueError:
            pass

        shrunk_riff_wav = struct.pack(
            "<4sI4s4sIHHIIHH4sI",
            b"RIFF", 12, b"WAVE", b"fmt ", 16, 1, 2, 44100, 176400, 4, 16, b"data", 4,
        ) + b"\x00\x00\x00\x00"
        try:
            parse_wav(shrunk_riff_wav)
            raise AssertionError("Expected ValueError for WAV with shrunk/mismatched riff_size=12")
        except ValueError:
            pass

        # 8) validate_aether_scene_text rejects case-insensitive nan/inf and invalid statements, while accepting world_doc.rs syntax
        for bad_scene_txt in (
            'scene "S" {\n  entity "E" {\n    transform = [nan, 0.0, 0.0]\n  }\n}\n',
            'scene "S" {\n  entity "E" {\n    transform = [0.0, -INF, 0.0]\n  }\n}\n',
            'scene "S" {\n  arbitrary invalid syntax here\n}\n',
            'scene "S" {\n  entity "E" {\n    unrecognized_statement_without_eq\n  }\n}\n',
            'aether_scene v1 "S"\nbogus_top_level_stmt\n',
        ):
            ok_bad_sc, _ = validate_aether_scene_text(bad_scene_txt)
            assert not ok_bad_sc, f"Expected validate_aether_scene_text to reject: {bad_scene_txt!r}"

        full_v1_scene = (
            'aether_scene v1 "FullWorld" next_entity_id=2 next_material_id=2 active_camera=none\n'
            'weather {\n  preset = "Clear"\n  fog_color = [0.5, 0.6, 0.7]\n}\n'
            'material 1 "Mat" {\n  shader_model = StandardPbr\n  texture "albedo" = "tex.png"\n'
            '  node 0 "Noise" {\n    param "scale" = 1.5\n  }\n  edge 0 "out" -> 1 "in"\n}\n'
            'prefab "Crate" {\n  node 0 "Root" {\n    t = [0, 0, 0]\n    mesh {\n      asset_path = "crate.glb"\n    }\n  }\n}\n'
            'entity 1 "Hero" {\n  parent = none\n  tags = ["player"]\n'
            '  skeleton_pose {\n    bone[0] = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]\n  }\n'
            '  script {\n    script_id = "hero"\n    var "hp" = 100\n  }\n}\n'
        )
        ok_full_v1, errs_full_v1 = validate_aether_scene_text(full_v1_scene)
        assert ok_full_v1 and not errs_full_v1, errs_full_v1


def run_selfcheck(*, verbose: bool = False) -> int:
    checks: list[tuple[str, Callable[[], None]]] = [
        ("registry_and_cli", check_registry_and_cli),
        ("isolated_env_and_capabilities", check_isolated_env_and_capabilities),
        ("mock_byok_and_host_integration", check_mock_byok_and_host_integration),
        ("saas_host_apak_port_inspectors", check_saas_and_host_and_inspectors),
        ("pipeline_harness_extensions", check_pipeline_harness_extensions),
    ]
    failed = 0
    t_all = time.perf_counter()
    for name, fn in checks:
        t0 = time.perf_counter()
        try:
            fn()
            dt = (time.perf_counter() - t0) * 1000.0
            print(f"[PASS] selfcheck::{name} ({dt:.1f}ms)")
        except Exception as exc:
            dt = (time.perf_counter() - t0) * 1000.0
            failed += 1
            print(f"[FAIL] selfcheck::{name} ({dt:.1f}ms): {type(exc).__name__}: {exc}")
            if verbose:
                import traceback

                traceback.print_exc()
    total_ms = (time.perf_counter() - t_all) * 1000.0
    print(f"Self-check complete: {len(checks) - failed}/{len(checks)} passed ({total_ms:.1f}ms)")
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    import urllib.parse  # noqa: E402,F401

    raise SystemExit(run_selfcheck(verbose="-v" in sys.argv or "--verbose" in sys.argv))
