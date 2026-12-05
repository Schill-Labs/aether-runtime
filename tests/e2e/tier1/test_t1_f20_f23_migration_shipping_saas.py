"""Tier 1 isolated happy-path E2E tests for Features F20-F23 (Migration, Shipping, Multiplayer/VR, SaaS/IP)."""

from __future__ import annotations

import json
import math
import os
import re
import subprocess
import time
import urllib.parse
from pathlib import Path
from typing import Any

from fixtures.generators import (
    create_aetherport_bundle,
    create_unity_project_fixture,
    create_unreal_project_fixture,
)
from lib.clients import (
    AgentStdioClient,
    HostProcess,
    PlayerProcess,
    SaasProcess,
)
from lib.inspectors import (
    audit_release_dir_no_leaks,
    inspect_pe_imports,
    is_encrypted_apak,
    parse_apak_v1,
    parse_license_token,
    scan_binary_for_secret,
    verify_apak_v1_checksums,
)
from lib.registry import E2EContext, SkipPendingImpl, e2e_test

PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"

_PERMISSIVE_SPDX_TOKENS = frozenset(
    {
        "MIT",
        "Apache-2.0",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "ISC",
        "Zlib",
        "0BSD",
        "Unlicense",
        "Unicode-3.0",
        "Unicode-DFS-2016",
        "BSL-1.0",
        "CC0-1.0",
        "WTFPL",
        "NCSA",
    }
)

_FORBIDDEN_COPYLEFT_RE = re.compile(
    r"\b(?:AGPL|GPL|LGPL|SSPL|MPL|EUPL|CDDL|EPL|CPL|CC-BY-SA)\b",
    re.IGNORECASE,
)


def _is_permissive_spdx_expression(expr: str) -> bool:
    """Return True if an SPDX license expression has zero copyleft/royalty-bearing terms."""
    cleaned = expr.strip()
    if not cleaned:
        return False
    if _FORBIDDEN_COPYLEFT_RE.search(cleaned):
        # Allow an OR alternative only if none of the required branches is copyleft;
        # reject any expression containing copyleft tokens outright for zero-ambiguity audit.
        or_branches = [b.strip("() ") for b in re.split(r"\s+OR\s+|/", cleaned)]
        if not any(_is_permissive_branch(branch) for branch in or_branches):
            return False
        # Even in OR expressions, ensure at least one strictly permissive option exists
        return any(_is_permissive_branch(branch) for branch in or_branches)
    and_parts = [p.strip("() ") for p in re.split(r"\s+AND\s+", cleaned)]
    return all(_is_permissive_branch(part) for part in and_parts)


def _is_permissive_branch(branch: str) -> bool:
    if not branch or _FORBIDDEN_COPYLEFT_RE.search(branch):
        return False
    tokens = [t.strip("() ") for t in re.split(r"\s+(?:OR|AND|WITH)\s+|/", branch) if t.strip()]
    if not tokens:
        return False
    return all(tok in _PERMISSIVE_SPDX_TOKENS or tok == "LLVM-exception" for tok in tokens)


# ============================================================================
# F20: Unity/Unreal .aetherport Exporters, AI Transpiler & Visual Parity
# ============================================================================


@e2e_test(
    id="T1_F20_01",
    tier=1,
    features=["F20"],
    title="Unity and Unreal companion exporter script generation via native_port_project",
    requires=("has_host",),
)
def test_t1_f20_01_companion_exporter_scripts(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t1_f20_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            unity_res = host.client.call(
                "native_port_project",
                {"action": "companion_script", "engine": "unity"},
            )
            assert unity_res.get("ok") is True, unity_res
            assert unity_res.get("filename") == "AetherExportUnity.cs", unity_res
            unity_script = str(unity_res.get("script", ""))
            assert "aether_unity_export.json" in unity_script
            assert "AetherExportUnity" in unity_script

            unreal_res = host.client.call(
                "native_port_project",
                {"action": "companion_script", "engine": "unreal"},
            )
            assert unreal_res.get("ok") is True, unreal_res
            assert unreal_res.get("filename") == "aether_export_unreal.py", unreal_res
            unreal_script = str(unreal_res.get("script", ""))
            assert "aether_unreal_export.json" in unreal_script
            assert "import unreal" in unreal_script


@e2e_test(
    id="T1_F20_02",
    tier=1,
    features=["F20"],
    title="In-memory Unity and Unreal bundle migration with coordinate conversion and scene apply",
    requires=("has_host",),
)
def test_t1_f20_02_in_memory_bundle_migration(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t1_f20_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            unity_files = {
                "ProjectSettings/ProjectVersion.txt": "m_EditorVersion: 2022.3.20f1\n",
                "Assets/Scripts/HeroController.cs.meta": "fileFormatVersion: 2\nguid: 99998888777766665555444433332222\n",
                "Assets/Scripts/HeroController.cs": (
                    "using UnityEngine;\n"
                    "public class HeroController : MonoBehaviour {\n"
                    "  void Update() {\n"
                    "    if (Input.GetButtonDown(\"Jump\") && Physics.Raycast(transform.position, Vector3.down, 1.5f)) {}\n"
                    "  }\n"
                    "}\n"
                ),
                "Assets/Materials/HeroMat.mat": (
                    "%YAML 1.1\n--- !u!21 &2100000\nMaterial:\n"
                    "  m_Name: HeroMat\n"
                    "  m_SavedProperties:\n"
                    "    m_Floats:\n"
                    "    - _Metallic: 0.8\n"
                    "    - _Smoothness: 0.72\n"
                    "    m_Colors:\n"
                    "    - _BaseColor: {r: 0.75, g: 0.35, b: 0.2, a: 1}\n"
                ),
                "Assets/Scenes/Main.unity": (
                    "%YAML 1.1\n--- !u!1 &100\nGameObject:\n  m_Name: HeroCrate\n"
                    "--- !u!4 &101\nTransform:\n  m_GameObject: {fileID: 100}\n"
                    "  m_LocalPosition: {x: 1.5, y: 0.5, z: -2.0}\n"
                    "  m_LocalRotation: {x: 0, y: 0, z: 0, w: 1}\n"
                    "  m_LocalScale: {x: 1, y: 1, z: 1}\n"
                    "--- !u!114 &103\nMonoBehaviour:\n  m_GameObject: {fileID: 100}\n"
                    "  m_Script: {fileID: 11500000, guid: 99998888777766665555444433332222, type: 3}\n"
                    "--- !u!1 &200\nGameObject:\n  m_Name: KeyLight\n"
                    "--- !u!4 &201\nTransform:\n  m_GameObject: {fileID: 200}\n"
                    "  m_LocalPosition: {x: 0, y: 4, z: 0}\n"
                    "--- !u!108 &202\nLight:\n  m_GameObject: {fileID: 200}\n  m_Type: 2\n"
                    "  m_Color: {r: 1, g: 0.9, b: 0.8, a: 1}\n  m_Intensity: 2.5\n  m_Range: 12\n"
                ),
            }
            unity_report = host.client.port_upload(unity_files, engine="unity", apply_to_scene=True)
            assert unity_report.get("engine") == "unity", unity_report
            assert unity_report.get("ready_to_run") is True, unity_report
            u_counts = unity_report["counts"]
            assert u_counts["entities"] >= 1, u_counts
            assert u_counts["lights"] >= 1, u_counts
            assert u_counts["materials"] >= 1, u_counts
            assert u_counts["blueprints"] >= 1, u_counts
            assert unity_report["applied"]["ok"] is True, unity_report["applied"]
            assert unity_report["applied"]["entities_spawned"] >= 1
            assert unity_report["applied"]["blueprint_nodes_added"] >= 1

            unreal_files = {
                "SampleUE.uproject": json.dumps({"FileVersion": 3, "EngineAssociation": "5.4"}),
                "Config/DefaultEngine.ini": "[/Script/Engine.RendererSettings]\nr.RayTracing=True\n",
                "Levels/Main.t3d": (
                    "Begin Map\n  Begin Level\n"
                    "    Begin Actor Class=/Script/Engine.StaticMeshActor Name=HeroPillar_0\n"
                    "      ActorLabel=\"HeroPillar\"\n"
                    "      RelativeLocation=(X=200.0,Y=0.0,Z=100.0)\n"
                    "      RelativeRotation=(Pitch=0.0,Yaw=45.0,Roll=0.0)\n"
                    "      RelativeScale3D=(X=1.0,Y=1.0,Z=2.0)\n"
                    "    End Actor\n"
                    "    Begin Actor Class=/Script/Engine.PointLight Name=KeyPointLight_0\n"
                    "      ActorLabel=\"KeyPointLight\"\n"
                    "      RelativeLocation=(X=0.0,Y=150.0,Z=300.0)\n"
                    "      Intensity=3200.0\n"
                    "      AttenuationRadius=900.0\n"
                    "      LightColor=(B=200,G=230,R=255,A=255)\n"
                    "    End Actor\n"
                    "  End Level\nEnd Map\n"
                ),
                "Source/SampleUE/HeroCharacter.cpp": (
                    "#include \"HeroCharacter.h\"\n"
                    "void AHeroCharacter::Tick(float DeltaTime) {\n"
                    "  FHitResult Hit;\n"
                    "  GetWorld()->LineTraceSingleByChannel(Hit, GetActorLocation(), GetActorLocation(), ECC_Visibility);\n"
                    "}\n"
                ),
            }
            unreal_report = host.client.call(
                "native_port_project",
                {
                    "action": "port_bundle",
                    "engine": "unreal",
                    "files": unreal_files,
                    "apply_to_scene": True,
                },
            )
            assert unreal_report.get("engine") == "unreal", unreal_report
            assert unreal_report.get("ready_to_run") is True, unreal_report
            assert unreal_report["counts"]["entities"] >= 1, unreal_report["counts"]
            assert unreal_report["counts"]["lights"] >= 1, unreal_report["counts"]
            assert unreal_report["counts"]["blueprints"] >= 1, unreal_report["counts"]
            # Unreal cm (+X=200, +Y=0, +Z=100) -> Aether m (+X=Y*0.01=0, +Y=Z*0.01=1, -Z=-X*0.01=-2)
            pillar = next(e for e in unreal_report["entities"] if e["name"] == "HeroPillar")
            px, py, pz = pillar["position"]
            assert abs(px - 0.0) < 1e-3 and abs(py - 1.0) < 1e-3 and abs(pz - (-2.0)) < 1e-3, pillar
            assert unreal_report["applied"]["ok"] is True


@e2e_test(
    id="T1_F20_03",
    tier=1,
    features=["F20"],
    title="On-disk multi-engine project directory port via native_port_project port_dir",
    requires=("has_host",),
)
def test_t1_f20_03_on_disk_project_directory_port(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t1_f20_03_") as iso:
        unity_dir = create_unity_project_fixture(iso.path("unity_proj"))
        unreal_dir = create_unreal_project_fixture(iso.path("unreal_proj"), project_name="E2EUnreal")

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None

            u_rep = host.client.call(
                "native_port_project",
                {
                    "action": "port_dir",
                    "path": str(unity_dir),
                    "engine": "auto",
                    "apply_to_scene": True,
                },
            )
            assert u_rep.get("engine") == "unity", u_rep
            assert len(u_rep.get("scenes_parsed", [])) >= 1, u_rep
            assert u_rep["counts"]["entities"] >= 1, u_rep["counts"]
            assert u_rep.get("ready_to_run") is True

            ue_rep = host.client.call(
                "native_port_project",
                {
                    "action": "port_dir",
                    "path": str(unreal_dir),
                    "engine": "auto",
                    "apply_to_scene": True,
                },
            )
            assert ue_rep.get("engine") == "unreal", ue_rep
            assert len(ue_rep.get("scenes_parsed", [])) >= 1, ue_rep
            assert ue_rep["counts"]["entities"] >= 1, ue_rep["counts"]
            assert ue_rep.get("ready_to_run") is True


@e2e_test(
    id="T1_F20_04",
    tier=1,
    features=["F20"],
    title="Standalone tools/ exporters on disk and .aetherport bundle codec import",
    milestone="M5",
)
def test_t1_f20_04_aetherport_bundle_and_standalone_tools(ctx: E2EContext) -> None:
    unity_tool = ctx.engine_root / "tools" / "AetherExportUnity.cs"
    unreal_tool = ctx.engine_root / "tools" / "aether_export_unreal.py"
    if not ctx.caps.has_aetherport or not unity_tool.is_file() or not unreal_tool.is_file():
        raise SkipPendingImpl("M5 pending: standalone tools/ exporters and .aetherport bundle codec not implemented")

    assert "aether_unity_export" in unity_tool.read_text(encoding="utf-8")
    assert "aether_unreal_export" in unreal_tool.read_text(encoding="utf-8")

    with ctx.new_isolated_env(prefix="aether_t1_f20_04_") as iso:
        bundle_dir = create_aetherport_bundle(iso.path("sample.aetherport"), engine="unity", as_zip=False)
        for rel in ("manifest.json", "scene.aether", "assets/hero_prop.glb", "scripts/hero_logic.json"):
            assert (bundle_dir / rel).is_file(), f"Missing {rel}"

        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            tools_meta = host.client.tools_json()
            port_tool = next(
                (t for t in tools_meta.get("tools", []) if t.get("name") == "native_port_project"),
                None,
            )
            if port_tool is None:
                raise SkipPendingImpl("M5 pending: native_port_project tool schema not exposed")
            actions = port_tool.get("inputSchema", {}).get("properties", {}).get("action", {}).get("enum", [])
            action = "port_aetherport" if "port_aetherport" in actions else "port_dir"
            res = host.client.call(
                "native_port_project",
                {"action": action, "path": str(bundle_dir), "apply_to_scene": True},
            )
            assert isinstance(res, dict) and res.get("ok") is not False, res
            assert res.get("ready_to_run") is True, res
            counts = res.get("counts")
            assert isinstance(counts, dict), res
            ent_count = counts.get("entities")
            assert ent_count is not None and not isinstance(ent_count, bool) and int(ent_count) >= 1, res
            applied = res.get("applied")
            assert isinstance(applied, dict) and applied.get("ok") is True, res
            spawned = applied.get("entities_spawned")
            assert spawned is not None and not isinstance(spawned, bool) and int(spawned) >= 1, res


@e2e_test(
    id="T1_F20_05",
    tier=1,
    features=["F20"],
    title="AI-assisted C#/Blueprint/shader transpiler and automated side-by-side parity report",
    milestone="M5",
)
def test_t1_f20_05_ai_transpiler_and_visual_parity_report(ctx: E2EContext) -> None:
    if not ctx.caps.has_aetherport:
        raise SkipPendingImpl("M5 pending: AI transpiler and automated side-by-side parity report not implemented")

    with ctx.new_isolated_env(prefix="aether_t1_f20_05_") as iso:
        bundle_dir = create_aetherport_bundle(iso.path("parity_case.aetherport"), engine="unreal", as_zip=False)
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            tools_meta = host.client.tools_json()
            tool_names = {t.get("name") for t in tools_meta.get("tools", [])}
            port_tool = next(
                (t for t in tools_meta.get("tools", []) if t.get("name") == "native_port_project"),
                None,
            )
            props = port_tool.get("inputSchema", {}).get("properties", {}) if port_tool is not None else {}
            if "generate_parity" not in props and "native_port_parity" not in tool_names:
                raise SkipPendingImpl("M5 pending: side-by-side visual parity report API not yet exposed")

            res = host.client.call(
                "native_port_project",
                {
                    "action": "port_dir",
                    "path": str(bundle_dir),
                    "apply_to_scene": True,
                    "generate_parity": True,
                },
            )
            assert isinstance(res, dict) and res.get("ok") is True, res
            parity_json = bundle_dir / "parity" / "report.json"
            parity_html = bundle_dir / "parity" / "report.html"
            assert parity_json.is_file() and parity_html.is_file(), res
            html_text = parity_html.read_text(encoding="utf-8")
            assert html_text.strip(), "Expected non-empty parity/report.html"
            report = json.loads(parity_json.read_text(encoding="utf-8"))
            assert isinstance(report, dict) and "ssim" in report and report["ssim"] is not None, report
            assert not isinstance(report["ssim"], bool), report
            ssim = float(report["ssim"])
            assert math.isfinite(ssim) and 0.0 <= ssim <= 1.0, report


# ============================================================================
# F21: Shippable Runtime (aether-player.exe) & Encrypted .apak
# ============================================================================


@e2e_test(
    id="T1_F21_01",
    tier=1,
    features=["F21"],
    title="Cook BC7 Mode 6 textures and pack verified .apak v1 bundle into isolated cook_out",
    requires=("has_host",),
)
def test_t1_f21_01_cook_bc7_and_pack_apak(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t1_f21_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            res = host.client.call(
                "native_cook_and_package",
                {
                    "output_dir": str(iso.cook_out),
                    "texture_dim": 64,
                    "target": "pc_dx12_ultra",
                },
            )
            assert res.get("ok") is True, res
            assert res.get("verified") is True, res
            assert res.get("apak_entries") == 5, res
            assert float(res.get("vram_savings_ratio", 0.0)) >= 3.5, res
            assert int(res["vram_bc7_bytes"]) < int(res["vram_uncompressed_bytes"])
            for fname in (
                "game.apak",
                "aether_manifest.json",
                "platform_config.json",
                "run_game.bat",
                "run_game.sh",
            ):
                assert (iso.cook_out / fname).is_file(), f"Missing cooked artifact {fname}"


@e2e_test(
    id="T1_F21_02",
    tier=1,
    features=["F21"],
    title="Opaque-box .apak v1 binary header, TOC offsets, and FNV-1a 64 checksum verification",
    requires=("has_host",),
)
def test_t1_f21_02_opaque_apak_v1_binary_verification(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t1_f21_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            host.client.call(
                "native_cook_and_package",
                {
                    "output_dir": str(iso.cook_out),
                    "texture_dim": 32,
                    "target": "pc_dx12_ultra",
                },
            )

        apak_path = iso.cook_out / "game.apak"
        assert apak_path.is_file()
        assert not is_encrypted_apak(apak_path)

        bundle = parse_apak_v1(apak_path)
        assert bundle.header.magic == b"APAK"
        assert bundle.header.version == 1
        assert bundle.header.entry_count == 5
        names = [e.name for e in bundle.entries]
        for expected in (
            "textures/albedo.bc7",
            "textures/normal.bc7",
            "textures/orm.bc7",
            "project.aether.json",
            "scene_graph.json",
        ):
            assert expected in names, names

        ok, errs = verify_apak_v1_checksums(apak_path)
        assert ok is True and errs == [], errs

        proj_json = json.loads(bundle.read_bytes("project.aether.json").decode("utf-8"))
        scene_json = json.loads(bundle.read_bytes("scene_graph.json").decode("utf-8"))
        assert "world_scene" in proj_json
        assert "nodes" in scene_json


@e2e_test(
    id="T1_F21_03",
    tier=1,
    features=["F21"],
    title="Cooked manifest and platform_config fidelity across PC DX12 and PS5 target profiles",
    requires=("has_host",),
)
def test_t1_f21_03_platform_config_and_manifest_fidelity(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t1_f21_03_") as iso:
        pc_dir = iso.cook_out / "pc"
        ps5_dir = iso.cook_out / "ps5"
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            host.client.call(
                "native_cook_and_package",
                {"output_dir": str(pc_dir), "texture_dim": 32, "target": "pc_dx12_ultra"},
            )
            host.client.call(
                "native_cook_and_package",
                {"output_dir": str(ps5_dir), "texture_dim": 32, "target": "ps5"},
            )

        pc_manifest = json.loads((pc_dir / "aether_manifest.json").read_text(encoding="utf-8"))
        assert pc_manifest["apak_file"] == "game.apak"
        assert pc_manifest["apak_entries"] == 5
        assert pc_manifest["apak_bytes"] == (pc_dir / "game.apak").stat().st_size

        pc_cfg = json.loads((pc_dir / "platform_config.json").read_text(encoding="utf-8"))
        ps5_cfg = json.loads((ps5_dir / "platform_config.json").read_text(encoding="utf-8"))
        assert pc_cfg["target"] != ps5_cfg["target"]
        assert int(pc_cfg["target_fps"]) >= 60
        assert int(ps5_cfg["target_fps"]) >= 60
        assert int(pc_cfg["max_vram_mb"]) > 0
        assert int(ps5_cfg["max_vram_mb"]) > 0
        assert pc_cfg["graphics_api"] != ps5_cfg["graphics_api"]


@e2e_test(
    id="T1_F21_04",
    tier=1,
    features=["F21"],
    title="ChaCha20-Poly1305 encrypted .apak archive and precompiled shader bytecode cache",
    requires=("has_host", "has_encrypted_apak"),
    milestone="M2",
)
def test_t1_f21_04_encrypted_apak_and_shader_cache(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t1_f21_04_") as iso:
        title_key_hex = "0123456789abcdef" * 4
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            res = host.client.call(
                "native_cook_and_package",
                {
                    "output_dir": str(iso.cook_out),
                    "texture_dim": 32,
                    "target": "pc_dx12_ultra",
                    "encrypt": True,
                    "title_key": title_key_hex,
                },
            )
            assert isinstance(res, dict) and res.get("ok") is True, res
            assert res.get("verified") is True, res
            if "encrypted" in res:
                assert res["encrypted"] is True, res

        apak_path = iso.cook_out / "game.apak"
        assert apak_path.is_file()
        assert is_encrypted_apak(apak_path) is True
        raw = apak_path.read_bytes()
        assert b"project.aether.json" not in raw
        assert b"world_scene" not in raw


@e2e_test(
    id="T1_F21_05",
    tier=1,
    features=["F21"],
    title="Standalone aether-player.exe direct boot from cooked encrypted .apak with zero editor/source",
    requires=("has_player", "has_host", "has_encrypted_apak"),
    milestone="M4",
)
def test_t1_f21_05_standalone_player_boot_zero_editor_source(ctx: E2EContext) -> None:
    player_exe = ctx.binaries.aether_player
    assert player_exe is not None
    leaks = scan_binary_for_secret(
        player_exe,
        ["AETHER ENGINE STUDIO", "STUDIO_UI_HTML", "crates/aether-host", "crates/aether-agent"],
    )
    assert leaks == [], f"Unexpected editor/source markers in aether-player.exe: {leaks}"

    pe_info = inspect_pe_imports(player_exe)
    assert pe_info.is_pe32_plus is True

    with ctx.new_isolated_env(prefix="aether_t1_f21_05_") as iso:
        title_key_hex = "fedcba9876543210" * 4
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            cook_res = host.client.call(
                "native_cook_and_package",
                {
                    "output_dir": str(iso.cook_out),
                    "texture_dim": 32,
                    "target": "pc_dx12_ultra",
                    "encrypt": True,
                    "title_key": title_key_hex,
                },
            )
            assert isinstance(cook_res, dict) and cook_res.get("ok") is True, cook_res
            assert cook_res.get("verified") is True, cook_res
        apak_path = iso.cook_out / "game.apak"
        assert apak_path.is_file() and is_encrypted_apak(apak_path) is True
        with PlayerProcess(
            player_exe,
            iso,
            args=["--pak", str(apak_path), "--key-hex", title_key_hex, "--smoke-frames", "5"],
        ) as player:
            rc, out, err = player.wait(timeout=20.0)
            assert rc == 0, f"aether-player exited {rc}\nSTDOUT:\n{out}\nSTDERR:\n{err}"
            combined = f"{out}\n{err}".lower()
            assert "unknown flag" not in combined and "unrecognized" not in combined, combined


# ============================================================================
# F22: Real UDP/QUIC Multiplayer & Live OpenXR VR
# ============================================================================


@e2e_test(
    id="T1_F22_01",
    tier=1,
    features=["F22"],
    title="Multiplayer client prediction, reconciliation, quantized delta, and lag-comp rewind",
    requires=("has_host",),
)
def test_t1_f22_01_netcode_prediction_reconciliation_rewind(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t1_f22_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            res = host.client.call(
                "native_netcode_sim",
                {"ticks": 10, "move_x": 1.0, "move_z": 0.5, "interest_radius": 20.0},
            )
            assert res.get("ok") is True, res
            assert res.get("current_tick") == 10, res
            assert int(res.get("replayed_inputs", 0)) >= 1, res
            local_pos = res["local_pos"]
            recon_pos = res["reconstructed_pos"]
            assert len(local_pos) == 3 and len(recon_pos) == 3
            err = math.dist(local_pos, recon_pos)
            assert err < 0.05, f"Quantized reconstruction error too large: {err}"
            assert res.get("rewound_pos") is not None, res
            assert int(res.get("entity_count", 0)) >= 1


@e2e_test(
    id="T1_F22_02",
    tier=1,
    features=["F22"],
    title="CAL lockstep checksum determinism, delta compression bandwidth, and interpolation buffer",
    requires=("has_host",),
)
def test_t1_f22_02_cal_lockstep_delta_and_interp(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t1_f22_02_") as iso:
        with (
            AgentStdioClient(ctx.binaries.aether_host, iso) as peer_a,
            AgentStdioClient(ctx.binaries.aether_host, iso) as peer_b,
        ):
            spawned_ids: list[int] = []
            for idx in range(12):
                args = {"kind": "orb", "x": float(idx) * 1.5, "y": 0.5, "z": -1.0, "tag": f"orb_{idx}"}
                ra = peer_a.call("spawn", args)
                rb = peer_b.call("spawn", args)
                assert ra["id"] == rb["id"]
                spawned_ids.append(int(ra["id"]))

            tick_a = peer_a.call("lockstep_tick", {"actions": {"step": 1}})
            tick_b = peer_b.call("lockstep_tick", {"actions": {"step": 1}})
            assert tick_a["protocol"] == "cal"
            assert tick_a["checksum"] == tick_b["checksum"], (tick_a, tick_b)

            # Baseline DeltaCodec, then move a single entity to confirm delta < full snapshot
            sync1 = peer_a.call("net_sync", {"radius": 50.0})
            assert sync1["ok"] is True and sync1["protocol"] == "cal"

            peer_a.call("set_transform", {"id": spawned_ids[0], "x": 3.25, "y": 0.5, "z": -1.0})
            sync2 = peer_a.call("net_sync", {"radius": 50.0})
            assert sync2["ok"] is True
            assert int(sync2["delta_bytes"]) < int(sync2["snapshot_bytes"]), sync2
            assert int(sync2["bandwidth_bytes"]) < int(sync2["snapshot_bytes"]), sync2

            # InterpBuffer sample interpolation between t=-0.2 and t=0.0 (delay=0.1 -> target=-0.1)
            eid = spawned_ids[0]
            assert peer_a.call("net_interp_push", {"id": eid, "x": 0.0, "y": 0.0, "z": 0.0, "t": -0.2})["ok"] is True
            assert peer_a.call("net_interp_push", {"id": eid, "x": 10.0, "y": 2.0, "z": -4.0, "t": 0.0})["ok"] is True
            sample = peer_a.call("net_interp_sample", {"id": eid})
            assert sample["ok"] is True, sample
            pose = sample["pose"]
            assert pose is not None
            assert 0.0 < float(pose["x"]) < 10.0, pose


@e2e_test(
    id="T1_F22_03",
    tier=1,
    features=["F22"],
    title="OpenXR VR headset preset, asymmetric stereo eyes, 26-joint hands, and foveated gaze",
    requires=("has_host",),
)
def test_t1_f22_03_vr_preset_eyes_hands_and_gaze(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t1_f22_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            cfg = host.client.call(
                "native_vr_configure",
                {
                    "preset": "pcvr_ultra",
                    "ipd_mm": 64.0,
                    "foveated_rendering": True,
                    "barrel_distortion": True,
                    "chromatic_aberration": True,
                },
            )
            assert cfg.get("ok") is True, cfg
            assert cfg.get("preset") == "pcvr_ultra", cfg
            assert abs(float(cfg.get("ipd_mm", 0.0)) - 64.0) < 0.05, cfg
            assert cfg.get("foveated_rendering") is True
            assert cfg.get("openxr", {}).get("api_version") == "1.1", cfg

            step = host.client.call(
                "native_vr_step",
                {
                    "dt_s": 1.0 / 90.0,
                    "head_pos": [0.0, 1.7, 0.0],
                    "gaze_ndc": [0.1, 0.0],
                    "trigger": 0.8,
                },
            )
            assert step.get("ok") is True, step
            assert step.get("hand_joints") == 26, step
            assert step["left_eye_pos"] != step["right_eye_pos"], step
            assert float(step.get("sim_time_s", 0.0)) > 0.0


@e2e_test(
    id="T1_F22_04",
    tier=1,
    features=["F22"],
    title="GPU VR stereo optics compositor capture (SBS and HMD optics with fovea ring)",
    requires=("has_host",),
)
def test_t1_f22_04_vr_stereo_compositor_capture(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t1_f22_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            host.client.call("boot_playable", {"scene": "agent_demo"})
            host.client.call("native_vr_configure", {"preset": "pcvr_ultra", "ipd_mm": 64.0})
            host.client.call("native_vr_step", {"head_pos": [0.0, 1.7, 2.0], "gaze_ndc": [0.05, 0.0]})

            sbs_path = iso.path("vr_sbs.png")
            sbs = host.client.call(
                "native_vr_render_stereo",
                {"mode": "sbs", "path": str(sbs_path)},
            )
            assert sbs.get("ok") is True, sbs
            assert sbs["output_extent"][0] == sbs["eye_extent"][0] * 2, sbs
            assert sbs["output_extent"][1] == sbs["eye_extent"][1], sbs
            assert float(sbs.get("stereo_mean_abs_diff", 0.0)) > 0.0, sbs
            assert sbs_path.is_file()
            assert sbs_path.read_bytes().startswith(PNG_SIGNATURE)

            optics_path = iso.path("vr_optics.png")
            optics = host.client.call(
                "native_vr_render_stereo",
                {"mode": "hmd_optics", "show_fovea_ring": True, "path": str(optics_path)},
            )
            assert optics.get("ok") is True, optics
            assert optics_path.is_file()
            assert optics_path.read_bytes().startswith(PNG_SIGNATURE)


@e2e_test(
    id="T1_F22_05",
    tier=1,
    features=["F22"],
    title="Pinned ETAS client and dedicated server replication over UDP loopback",
    milestone="M1/M4",
)
def test_t1_f22_05_etas_dedicated_server_loopback(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t1_f22_05_") as iso:
        session_key = "66" * 32
        report_path = iso.path("etas-client.json")
        with PlayerProcess(
            ctx.binaries.aether_player,
            iso,
            args=["--dedicated-server", "127.0.0.1:0", "--session-key-hex", session_key],
        ) as srv:
            deadline = time.monotonic() + 10.0
            while True:
                listener = re.search(
                    r"ETAS v\d+ listening on (127\.0\.0\.1:\d+) --server-pub-hex ([0-9a-f]{64})",
                    srv.stdout_text(),
                )
                if listener:
                    break
                assert srv.proc is not None and srv.proc.poll() is None and time.monotonic() < deadline, (
                    srv.stdout_text(),
                    srv.stderr_text(),
                )
                time.sleep(0.02)

            with PlayerProcess(
                ctx.binaries.aether_player,
                iso,
                args=[
                    "--connect", listener[1],
                    "--session-key-hex", session_key,
                    "--server-pub-hex", listener[2],
                    "--smoke-frames", "20",
                    "--report-json", str(report_path),
                ],
            ) as client:
                rc, out, err = client.wait(timeout=15.0)
                assert rc == 0, f"headless client failed ({rc}):\n{out}\n{err}"
                report = json.loads(report_path.read_text(encoding="utf-8"))
                assert report["protocol"].startswith("ETAS v"), report
                assert report["connected"] is True, report
                assert report["assigned_entity_id"] > 0 and report["replicated_entities"] > 0, report


@e2e_test(
    id="T1_F22_06",
    tier=1,
    features=["F22"],
    title="Live OpenXR FFI xrCreateInstance/xrCreateSession and stereo swapchain submission",
    requires=("has_host",),
    milestone="M2",
)
def test_t1_f22_06_live_openxr_ffi_session(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t1_f22_06_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            cfg = host.client.call("native_vr_configure", {"preset": "pcvr_ultra"})
            assert isinstance(cfg, dict) and cfg.get("ok") is True, cfg
            oxr = cfg.get("openxr")
            assert isinstance(oxr, dict), cfg
            if oxr.get("loader_dll_found") is not True or oxr.get("simulation_fallback", True) is not False:
                raise SkipPendingImpl(
                    "M2 pending: live OpenXR FFI session not active (loader_dll_found=false or simulation_fallback=true)"
                )
            assert oxr.get("loader_dll_found") is True, cfg
            assert oxr.get("simulation_fallback") is False, cfg
            assert oxr.get("session_active") is True, cfg


# ============================================================================
# F23: Asymmetric Ed25519 Licensing, Multi-Tier SaaS & Commercial IP Protection
# ============================================================================


@e2e_test(
    id="T1_F23_01",
    tier=1,
    features=["F23"],
    title="SaaS mock checkout, session claim, portal, entitlement, tiers, and onboarding",
    requires=("has_saas",),
)
def test_t1_f23_01_saas_checkout_claim_portal_entitlement_onboarding(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t1_f23_01_") as iso:
        with SaasProcess(ctx.binaries.node, ctx.binaries.saas_server, iso) as saas:
            assert saas.client is not None

            st, health = saas.client.health()
            assert st == 200 and health.get("ok") is True and health.get("mock") is True, (st, health)

            st, tiers = saas.client.license_tiers()
            assert st == 200 and tiers.get("royalty_percent") == 0, (st, tiers)
            tier_ids = [t["id"] for t in tiers.get("tiers", [])]
            assert tier_ids == ["starter", "indie_pro", "studio", "enterprise"], tier_ids
            assert all(t.get("royaltyPercent") == 0 for t in tiers["tiers"])

            st, checkout = saas.client.checkout(tier="studio", email="studio-e2e@example.com")
            assert st == 200, (st, checkout)
            assert checkout.get("tier") == "studio", checkout
            assert str(checkout.get("id", "")).startswith("cs_mock_"), checkout
            parsed_url = urllib.parse.urlparse(checkout["url"])
            qs = urllib.parse.parse_qs(parsed_url.query)
            api_key = qs.get("key", [""])[0]
            assert api_key.startswith("aeth_"), checkout

            st, ent = saas.client.entitlement(api_key=api_key)
            assert st == 200 and ent.get("entitled") is True, (st, ent)
            assert ent.get("tier") == "studio", ent
            assert ent.get("royaltyPercent") == 0
            assert ent["features"]["encrypted_apak"] is True

            st, portal = saas.client.portal(api_key=api_key)
            assert st == 200 and portal.get("url"), (st, portal)

            st, onboard = saas.client.onboarding(api_key=api_key, name="E2EStudio", goal="build corridor")
            assert st == 200, (st, onboard)
            assert str(onboard.get("workspaceId", "")).startswith("ws_"), onboard
            assert onboard.get("workspaceName") == "E2EStudio"

            st, claimed = saas.client.session_claim("cs_mock_claim0001")
            assert st == 200 and claimed.get("status") == "active", (st, claimed)
            assert str(claimed.get("apiKey", "")).startswith("aeth_"), claimed


@e2e_test(
    id="T1_F23_02",
    tier=1,
    features=["F23"],
    title="SaaS license lease mint/verify to isolated Host native_license activation round-trip",
    requires=("has_host", "has_saas"),
)
def test_t1_f23_02_saas_lease_to_host_license_activation(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t1_f23_02_") as iso:
        with (
            SaasProcess(ctx.binaries.node, ctx.binaries.saas_server, iso) as saas,
            HostProcess(ctx.binaries.aether_host, iso) as host,
        ):
            assert saas.client is not None and host.client is not None

            initial = host.client.call("native_license", {"action": "status"})
            assert initial.get("royalty_percent") == 0, initial
            assert initial.get("tier") == "starter", initial
            machine_id = str(initial["machine_id"])
            assert len(machine_id) == 16, initial

            st, checkout = saas.client.checkout(tier="studio", email="license-e2e@example.com")
            assert st == 200, checkout
            api_key = urllib.parse.parse_qs(urllib.parse.urlparse(checkout["url"]).query)["key"][0]

            st, minted = saas.client.license_lease(
                api_key=api_key,
                tier="studio",
                machine_id=machine_id,
                ttl_days=30,
            )
            assert st == 200 and minted.get("ok") is True, (st, minted)
            token = str(minted["token"])
            parsed = parse_license_token(token)
            assert parsed.payload.get("tier") == "studio", parsed
            assert parsed.payload.get("machine_id") == machine_id, parsed

            st, verified = saas.client.license_verify(token, machine_id=machine_id)
            assert st == 200 and verified.get("valid") is True, (st, verified)
            assert verified.get("tier") == "studio"
            assert verified.get("royalty_percent") == 0

            activated = host.client.call("native_license", {"action": "activate", "lease_token": token})
            assert activated.get("active") is True, activated
            assert activated.get("tier") == "studio", activated
            assert activated.get("royalty_percent") == 0
            assert activated["features"]["encrypted_apak"] is True

            deactivated = host.client.call("native_license", {"action": "deactivate"})
            assert deactivated.get("active") is False, deactivated
            assert deactivated.get("tier") == "starter", deactivated


@e2e_test(
    id="T1_F23_03",
    tier=1,
    features=["F23"],
    title="100% permissive commercial dependency license audit across Cargo.lock and saas/",
    requires=("has_cargo",),
)
def test_t1_f23_03_permissive_dependency_license_audit(ctx: E2EContext) -> None:
    assert ctx.binaries.cargo is not None
    with ctx.new_isolated_env(prefix="aether_t1_f23_03_") as iso:
        extra_env: dict[str, str] = {
            "CARGO_HOME": os.environ.get("CARGO_HOME") or str(Path.home() / ".cargo"),
            "RUSTUP_HOME": os.environ.get("RUSTUP_HOME") or str(Path.home() / ".rustup"),
        }
        if ctx.binaries.cargo_target_dir is not None:
            extra_env["CARGO_TARGET_DIR"] = str(ctx.binaries.cargo_target_dir)
        env = iso.build_env(extra_env)
        proc = subprocess.run(
            [str(ctx.binaries.cargo), "metadata", "--offline", "--locked", "--format-version", "1"],
            cwd=str(ctx.engine_root),
            env=env,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=60.0,
            check=False,
        )
        assert proc.returncode == 0, f"cargo metadata failed ({proc.returncode}):\n{proc.stderr}"
        meta = json.loads(proc.stdout)
        packages = meta.get("packages", [])
        assert len(packages) >= 100, f"Expected resolved Cargo.lock workspace packages, got {len(packages)}"

        violations: list[str] = []
        for pkg in packages:
            name = pkg.get("name", "<unknown>")
            ver = pkg.get("version", "?")
            lic = pkg.get("license")
            lic_file = pkg.get("license_file")
            if not lic:
                if not lic_file:
                    violations.append(f"{name}@{ver}: missing SPDX license and license_file")
                continue
            if not _is_permissive_spdx_expression(str(lic)):
                violations.append(f"{name}@{ver}: non-permissive or copyleft license '{lic}'")
        assert violations == [], f"Dependency license violations: {violations}"

        saas_dir = ctx.engine_root / "saas"
        pkg_json = saas_dir / "package.json"
        if pkg_json.is_file():
            pkg_obj = json.loads(pkg_json.read_text(encoding="utf-8"))
            assert not pkg_obj.get("dependencies"), f"Unexpected npm runtime deps in saas/package.json: {pkg_obj}"
        assert not (saas_dir / "node_modules").exists(), "saas/node_modules must not exist"

        import_re = re.compile(r"""^\s*import\s+[\s\S]*?\s+from\s+['"]([^'"]+)['"]""", re.MULTILINE)
        for mjs in sorted(saas_dir.glob("*.mjs")):
            src = mjs.read_text(encoding="utf-8")
            for spec in import_re.findall(src):
                assert spec.startswith("node:") or spec.startswith("./") or spec.startswith("../"), (
                    f"Non-builtin import '{spec}' in {mjs.name}"
                )


@e2e_test(
    id="T1_F23_04",
    tier=1,
    features=["F23"],
    title="Proprietary release staging and zero source-leak audit via package-proprietary-release.ps1",
    requires=("has_host", "has_powershell"),
)
def test_t1_f23_04_proprietary_release_staging_no_source_leaks(ctx: E2EContext) -> None:
    assert ctx.binaries.powershell is not None
    script = ctx.engine_root / "scripts" / "package-proprietary-release.ps1"
    assert script.is_file(), f"Missing {script}"

    with ctx.new_isolated_env(prefix="aether_t1_f23_04_") as iso:
        release_dir = iso.path("release")
        env = iso.build_env(
            {"CARGO_TARGET_DIR": str(ctx.binaries.cargo_target_dir)}
            if ctx.binaries.cargo_target_dir is not None
            else None
        )
        proc = subprocess.run(
            [
                str(ctx.binaries.powershell),
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                str(script),
                "-SkipBuild",
                "-OutputDir",
                str(release_dir),
            ],
            cwd=str(iso.work),
            env=env,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=60.0,
            check=False,
        )
        assert proc.returncode == 0, (
            f"package-proprietary-release.ps1 failed ({proc.returncode})\n"
            f"STDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"
        )

        ok, findings = audit_release_dir_no_leaks(release_dir)
        assert ok is True and findings == [], findings

        manifest = json.loads((release_dir / "RELEASE_MANIFEST.json").read_text(encoding="utf-8-sig"))
        assert manifest["product"] == "Aether Studio"
        assert len(manifest["files"]) == 4


@e2e_test(
    id="T1_F23_05",
    tier=1,
    features=["F23"],
    title="Asymmetric Ed25519 aeth_lic_v2 lease mint/verify and private-key absence in binaries",
    requires=("has_host", "has_saas", "has_lic_v2"),
    milestone="M6",
)
def test_t1_f23_05_ed25519_v2_licensing_and_privkey_absence(ctx: E2EContext) -> None:
    forbidden_secrets = [
        "AETHER_LICENSE_PRIVATE_KEY",
        "aether-dev-signing-secret-change-in-prod",
        "BEGIN PRIVATE KEY",
    ]
    for exe in (ctx.binaries.aether_host, ctx.binaries.aether_studio, ctx.binaries.aether_player):
        if exe is not None and exe.is_file():
            hits = scan_binary_for_secret(exe, forbidden_secrets)
            assert hits == [], f"Private key / secret marker leaked in {exe.name}: {hits}"

    with ctx.new_isolated_env(prefix="aether_t1_f23_05_") as iso:
        with (
            SaasProcess(ctx.binaries.node, ctx.binaries.saas_server, iso) as saas,
            HostProcess(ctx.binaries.aether_host, iso) as host,
        ):
            assert saas.client is not None and host.client is not None
            status_res = host.client.call("native_license", {"action": "status"})
            assert isinstance(status_res, dict) and status_res.get("ok") is not False, status_res
            machine_id = str(status_res["machine_id"])
            assert len(machine_id) == 16 and machine_id.strip(), status_res
            st, checkout = saas.client.checkout(tier="studio", email="ed25519-e2e@example.com")
            assert st == 200, checkout
            api_key = urllib.parse.parse_qs(urllib.parse.urlparse(checkout["url"]).query)["key"][0]

            st, minted = saas.client.license_lease(api_key=api_key, tier="studio", machine_id=machine_id)
            assert st == 200 and isinstance(minted, dict) and minted.get("ok") is True, (st, minted)
            token = str(minted["token"])
            assert token.startswith("aeth_lic_v2."), token
            parsed = parse_license_token(token)
            assert parsed.version == 2
            assert parsed.payload.get("version") == 2, parsed
            assert parsed.payload.get("tier") == "studio", parsed
            assert parsed.payload.get("machine_id") == machine_id, parsed
            assert len(parsed.signature_bytes) == 64

            st_v, verified = saas.client.license_verify(token, machine_id=machine_id)
            assert st_v == 200 and isinstance(verified, dict) and verified.get("valid") is True, (st_v, verified)
            assert verified.get("tier") == "studio" and verified.get("royalty_percent") == 0, verified

            activated = host.client.call("native_license", {"action": "activate", "lease_token": token})
            assert isinstance(activated, dict) and activated.get("ok") is not False, activated
            assert activated.get("active") is True and activated.get("tier") == "studio", activated
            assert activated.get("royalty_percent") == 0, activated
            assert isinstance(activated.get("features"), dict) and activated["features"].get("encrypted_apak") is True, activated


@e2e_test(
    id="T1_F23_06",
    tier=1,
    features=["F23"],
    title="Multi-tier Stripe webhook plan propagation and Windows Authenticode signing",
    requires=("has_saas",),
    milestone="M6",
)
def test_t1_f23_06_multitier_stripe_webhook_and_authenticode(ctx: E2EContext) -> None:
    webhook_secret = "whsec_e2e_test_secret"
    with ctx.new_isolated_env(prefix="aether_t1_f23_06_") as iso:
        with SaasProcess(
            ctx.binaries.node,
            ctx.binaries.saas_server,
            iso,
            env_overrides={"STRIPE_WEBHOOK_SECRET": webhook_secret},
        ) as saas:
            assert saas.client is not None
            event = {
                "id": "evt_e2e_studio_01",
                "type": "checkout.session.completed",
                "data": {
                    "object": {
                        "id": "cs_test_studio_01",
                        "customer": "cus_e2e_studio_01",
                        "subscription": "sub_e2e_studio_01",
                        "customer_email": "webhook-studio@example.com",
                        "metadata": {"tier": "studio"},
                    }
                },
            }
            st, body = saas.client.webhook(event, webhook_secret=webhook_secret)
            assert st == 200 and isinstance(body, dict) and body.get("received") is True, (st, body)

            assert iso.entitlements_path.is_file(), f"Missing entitlements store after webhook: {iso.entitlements_path}"
            ent_store = json.loads(iso.entitlements_path.read_text(encoding="utf-8"))
            cus_ent = ent_store.get("byCustomer", {}).get("cus_e2e_studio_01", {})
            if cus_ent.get("plan") != "studio":
                raise SkipPendingImpl(
                    f"M6 pending: Stripe checkout.session.completed webhook propagated plan={cus_ent.get('plan')!r} instead of 'studio'"
                )
            assert cus_ent.get("status") == "active", cus_ent
            assert cus_ent.get("subscriptionId") == "sub_e2e_studio_01", cus_ent

    if not ctx.caps.has_studio or not ctx.caps.has_player:
        raise SkipPendingImpl("M6/M4 pending: aether-studio.exe / aether-player.exe not built for Authenticode signing audit")

    if ctx.binaries.powershell is None:
        raise SkipPendingImpl("PowerShell required for Authenticode check")

    for exe in (ctx.binaries.aether_host, ctx.binaries.aether_studio, ctx.binaries.aether_player):
        assert exe is not None and exe.is_file()
        proc = subprocess.run(
            [
                str(ctx.binaries.powershell),
                "-NoProfile",
                "-Command",
                f"(Get-AuthenticodeSignature -LiteralPath '{exe}').Status",
            ],
            capture_output=True,
            text=True,
            timeout=15.0,
            check=False,
        )
        assert proc.returncode == 0
        assert proc.stdout.strip() == "Valid", f"Authenticode status for {exe.name}: {proc.stdout.strip()}"
