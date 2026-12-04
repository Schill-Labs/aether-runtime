"""Tier 2 boundary, edge, and negative E2E tests for Features P09-P17 (Authoring, QA, Profiling & Commercial Readiness)."""

from __future__ import annotations

import http.client
import json
import math
import socket
import struct
import subprocess
import sys
import urllib.error
from pathlib import Path
from typing import Any

from fixtures.generators import (
    build_ai_provenance_dict,
    build_minimal_wav_bytes,
    build_png_bytes,
    write_aether_meta,
    write_ai_provenance_fixture,
    write_heightfield_png16,
    write_ink_json,
    write_ldtk_json,
    write_minimal_glb,
    write_splatmap_rgba_png,
    write_tiled_tmj,
    write_trenchbroom_map,
    write_yarn_script,
)
from lib.clients import (
    CookProcess,
    HostApiError,
    HostHttpClient,
    HostProcess,
    HostRpcError,
    WebSocketClosedError,
    WebSocketError,
)
from lib.inspectors import (
    validate_aether_meta,
    validate_provenance_manifest,
    validate_vo_facs_json,
)
from lib.mock_servers import MockByokServer, MockComfyUiServer
from lib.registry import E2EContext, SkipPendingImpl, e2e_test


def _tool_map(client: HostHttpClient) -> dict[str, dict[str, Any]]:
    payload = client.tools_json()
    out: dict[str, dict[str, Any]] = {}
    for item in payload.get("tools", []):
        if isinstance(item, dict) and isinstance(item.get("name"), str):
            out[item["name"]] = item
    return out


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


def _assert_real_rpc_error(exc: HostRpcError, *expected_tokens: str) -> str:
    low = exc.message.lower()
    assert low.strip() != "", exc.message
    assert "not implemented" not in low, f"Unexpected unimplemented tool error: {exc.message}"
    assert "unknown tool" not in low, f"Unexpected unknown tool error: {exc.message}"
    if expected_tokens:
        assert any(tok in low for tok in expected_tokens), (
            f"Expected one of {expected_tokens!r} in error, got: {exc.message!r}"
        )
    return low


def _call_expect_error_or_flag(
    client: HostHttpClient,
    tool: str,
    args: dict[str, Any],
    *,
    false_flag_keys: tuple[str, ...] = ("ok",),
) -> tuple[bool, dict[str, Any] | str]:
    try:
        res = client.call(tool, args)
    except HostRpcError as exc:
        _assert_real_rpc_error(exc)
        return True, exc.message
    if isinstance(res, dict):
        for key in false_flag_keys:
            if key in res and res[key] is False:
                return False, res
        if res.get("error") or res.get("issues"):
            return False, res
    raise AssertionError(f"Expected error or failure diagnostic from {tool}({args!r}), got {res!r}")


def _invoke_narrative(
    client: HostHttpClient,
    tools: dict[str, dict[str, Any]],
    specific_candidates: tuple[str, ...],
    specific_args: dict[str, Any],
    generic_action: str,
    generic_args: dict[str, Any],
) -> Any:
    for name in specific_candidates:
        if name in tools:
            return client.call(name, specific_args)
    for gname in ("native_narrative", "native_dialogue", "native_quest", "native_locale"):
        if gname in tools:
            payload = dict(generic_args)
            payload.setdefault("action", generic_action)
            return client.call(gname, payload)
    raise SkipPendingImpl("M3 pending: narrative/dialogue/quest MCP tools not yet exposed")


def _call_narrative_expect_error(
    client: HostHttpClient,
    tools: dict[str, dict[str, Any]],
    specific_candidates: tuple[str, ...],
    specific_args: dict[str, Any],
    generic_action: str,
    generic_args: dict[str, Any],
) -> None:
    try:
        res = _invoke_narrative(client, tools, specific_candidates, specific_args, generic_action, generic_args)
    except HostRpcError as exc:
        _assert_real_rpc_error(exc)
        return
    if isinstance(res, dict) and (res.get("ok") is False or res.get("error") or res.get("warnings")):
        return
    raise AssertionError(f"Expected narrative error/rejection for {generic_action}, got {res!r}")


# ============================================================================
# P09: Narrative DialogueTree, Ink/Yarn, QuestGraph & LocaleTable (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P09_01",
    tier=2,
    features=("P09",),
    title="P09: Malformed .ink.json (corrupt JSON & missing root/inkVersion) rejected cleanly",
    requires=("has_host", "has_narrative_tools"),
    milestone="M3",
)
def test_t2_p09_01_malformed_ink_json_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p09_01_") as iso:
        corrupt_ink = iso.path("corrupt.ink.json")
        corrupt_ink.write_text("{not valid ink json!!!", encoding="utf-8")

        missing_root_ink = iso.path("missing_root.ink.json")
        missing_root_ink.write_text(json.dumps({"inkVersion": 21}), encoding="utf-8")

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_map(host.client)
            for bad_path in (corrupt_ink, missing_root_ink):
                _call_narrative_expect_error(
                    host.client,
                    tools,
                    ("narrative_load_story",),
                    {"path": str(bad_path), "format": "ink"},
                    "load_ink",
                    {"path": str(bad_path)},
                )
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P09_02",
    tier=2,
    features=("P09",),
    title="P09: Broken knot/node reference in .yarn script rejected cleanly",
    requires=("has_host", "has_narrative_tools"),
    milestone="M3",
)
def test_t2_p09_02_broken_yarn_knot_reference(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p09_02_") as iso:
        bad_yarn = iso.path("broken_jump.yarn")
        bad_yarn.write_text(
            "title: Start\n"
            "---\n"
            "Quartermaster: Check the missing sector.\n"
            "-> Go there\n"
            "    <<jump NonExistentKnot_999>>\n"
            "===\n",
            encoding="utf-8",
        )
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_map(host.client)
            try:
                res = _invoke_narrative(
                    host.client,
                    tools,
                    ("narrative_load_story",),
                    {"path": str(bad_yarn), "format": "yarn", "node": "Start"},
                    "load_yarn",
                    {"path": str(bad_yarn), "node": "Start"},
                )
                if not (isinstance(res, dict) and (res.get("ok") is False or res.get("error") or res.get("warnings"))):
                    _call_narrative_expect_error(
                        host.client,
                        tools,
                        ("narrative_choose",),
                        {"choice_index": 0, "index": 0},
                        "choose",
                        {"choice_index": 0, "index": 0},
                    )
            except HostRpcError as exc:
                _assert_real_rpc_error(exc)
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P09_03",
    tier=2,
    features=("P09",),
    title="P09: Cyclic or invalid QuestGraph transition rejected cleanly",
    requires=("has_host", "has_narrative_tools"),
    milestone="M3",
)
def test_t2_p09_03_invalid_or_cyclic_quest_transition(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p09_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_map(host.client)
            _call_narrative_expect_error(
                host.client,
                tools,
                ("native_quest",),
                {"action": "advance", "quest_id": "nonexistent_quest_999", "status": "completed"},
                "quest_advance",
                {"quest_id": "nonexistent_quest_999", "status": "completed"},
            )
            _call_narrative_expect_error(
                host.client,
                tools,
                ("native_quest",),
                {"action": "add_edge", "from": "q_cycle", "to": "q_cycle"},
                "quest_add_edge",
                {"from": "q_cycle", "to": "q_cycle"},
            )


@e2e_test(
    id="T2_P09_04",
    tier=2,
    features=("P09",),
    title="P09: Out-of-range and negative choice index rejected without mutating WorldHash",
    requires=("has_host", "has_narrative_tools"),
    milestone="M3",
)
def test_t2_p09_04_invalid_choice_index_rejection(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p09_04_") as iso:
        ink_path = write_ink_json(iso.path("choice_bounds.ink.json"))
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_map(host.client)
            _invoke_narrative(
                host.client,
                tools,
                ("narrative_load_story",),
                {"path": str(ink_path), "format": "ink", "knot": "start"},
                "load_ink",
                {"path": str(ink_path), "knot": "start"},
            )
            h_before = host.client.call("world_hash", {})["hash"]
            for bad_idx in (-1, 999):
                _call_narrative_expect_error(
                    host.client,
                    tools,
                    ("narrative_choose",),
                    {"choice_index": bad_idx, "index": bad_idx},
                    "choose",
                    {"choice_index": bad_idx, "index": bad_idx},
                )
            h_after = host.client.call("world_hash", {})["hash"]
            assert h_after == h_before, (h_before, h_after)


@e2e_test(
    id="T2_P09_05",
    tier=2,
    features=("P09",),
    title="P09: Missing locale fallback and empty narrative table handled cleanly",
    requires=("has_host", "has_narrative_tools"),
    milestone="M3",
)
def test_t2_p09_05_missing_locale_fallback_and_empty_table(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p09_05_") as iso:
        empty_csv = iso.path("empty_locale.csv")
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_map(host.client)
            try:
                res = _invoke_narrative(
                    host.client,
                    tools,
                    ("native_locale",),
                    {"action": "export", "locale": "xx-MISSING", "format": "csv", "path": str(empty_csv)},
                    "export_locale",
                    {"locale": "xx-MISSING", "format": "csv", "path": str(empty_csv)},
                )
                assert isinstance(res, dict), res
            except HostRpcError as exc:
                _assert_real_rpc_error(exc)
            assert host.client.health().get("protocol") == "aether.agent.v1"


# ============================================================================
# P10: Local Kokoro-82M + faster-whisper + ffmpeg VO & 52-FACS Lip-Sync (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P10_01",
    tier=2,
    features=("P10",),
    title="P10: Empty or whitespace-only dialogue line rejected cleanly by vo_facs_worker.py",
    requires=("has_vo_facs_worker",),
    milestone="M3",
)
def test_t2_p10_01_empty_whitespace_dialogue_line_rejected(ctx: E2EContext) -> None:
    assert ctx.binaries.vo_facs_worker is not None
    with ctx.new_isolated_env("t2_p10_01_") as iso:
        for idx, bad_text in enumerate(("", "   \t\n  ")):
            out_wav = iso.path(f"empty_{idx}.wav")
            out_json = iso.path(f"empty_{idx}.json")
            proc = subprocess.run(
                [
                    sys.executable,
                    str(ctx.binaries.vo_facs_worker),
                    "--text",
                    bad_text,
                    "--output-wav",
                    str(out_wav),
                    "--output-json",
                    str(out_json),
                ],
                cwd=str(iso.work),
                env=iso.build_env(),
                capture_output=True,
                text=True,
                timeout=ctx.timeout,
                check=False,
            )
            assert proc.returncode != 0, f"Expected non-zero exit for empty text {bad_text!r}"
            assert not out_wav.exists(), "Must not emit WAV for empty dialogue line"


@e2e_test(
    id="T2_P10_02",
    tier=2,
    features=("P10",),
    title="P10: Corrupt audio input to faster-whisper fails cleanly without unhandled traceback",
    requires=("has_vo_facs_worker",),
    milestone="M3",
)
def test_t2_p10_02_corrupt_audio_input_rejected(ctx: E2EContext) -> None:
    assert ctx.binaries.vo_facs_worker is not None
    with ctx.new_isolated_env("t2_p10_02_") as iso:
        corrupt_wav = iso.path("corrupt.wav")
        corrupt_wav.write_bytes(b"NOT_A_VALID_RIFF_WAV_PAYLOAD" * 8)
        out_json = iso.path("corrupt_out.json")
        proc = subprocess.run(
            [
                sys.executable,
                str(ctx.binaries.vo_facs_worker),
                "--input-audio",
                str(corrupt_wav),
                "--output-json",
                str(out_json),
            ],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert proc.returncode != 0, "Expected non-zero exit for corrupt audio input"
        combined = f"{proc.stdout}\n{proc.stderr}".lower()
        assert "error" in combined or "invalid" in combined or "failed" in combined, combined


@e2e_test(
    id="T2_P10_03",
    tier=2,
    features=("P10",),
    title="P10: Extreme loudness clipping and digital silence boundaries normalized or rejected cleanly",
    requires=("has_vo_facs_worker", "has_ffmpeg"),
    milestone="M3",
)
def test_t2_p10_03_extreme_loudness_and_silence_boundary(ctx: E2EContext) -> None:
    assert ctx.binaries.vo_facs_worker is not None
    with ctx.new_isolated_env("t2_p10_03_") as iso:
        # Digital silence WAV (all zero samples)
        silence_wav = iso.path("silence.wav")
        raw = bytearray(build_minimal_wav_bytes(sample_rate=16000, channels=1, frames=4000))
        raw[44:] = b"\x00" * (len(raw) - 44)
        silence_wav.write_bytes(bytes(raw))
        out_json = iso.path("silence_out.json")
        proc = subprocess.run(
            [
                sys.executable,
                str(ctx.binaries.vo_facs_worker),
                "--input-audio",
                str(silence_wav),
                "--target-lufs",
                "-20.0",
                "--output-json",
                str(out_json),
            ],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=max(ctx.timeout, 120.0),
            check=False,
        )
        if proc.returncode == 0 and out_json.is_file():
            doc = json.loads(out_json.read_text(encoding="utf-8"))
            assert _all_numbers_finite(doc), doc
        else:
            assert proc.stderr.strip() or proc.stdout.strip()


@e2e_test(
    id="T2_P10_04",
    tier=2,
    features=("P10",),
    title="P10: Unknown speaker/voice preset handled cleanly by vo_facs_worker.py",
    requires=("has_vo_facs_worker",),
    milestone="M3",
)
def test_t2_p10_04_unknown_speaker_voice_preset(ctx: E2EContext) -> None:
    assert ctx.binaries.vo_facs_worker is not None
    with ctx.new_isolated_env("t2_p10_04_") as iso:
        out_wav = iso.path("unknown_voice.wav")
        out_json = iso.path("unknown_voice.json")
        proc = subprocess.run(
            [
                sys.executable,
                str(ctx.binaries.vo_facs_worker),
                "--text",
                "Testing unknown voice preset.",
                "--voice",
                "nonexistent_voice_preset_999",
                "--output-wav",
                str(out_wav),
                "--output-json",
                str(out_json),
            ],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        combined = f"{proc.stdout}\n{proc.stderr}".lower()
        if proc.returncode == 0:
            assert "fallback" in combined or "warning" in combined or "default" in combined, combined
        else:
            assert "voice" in combined or "unknown" in combined or "preset" in combined, combined


@e2e_test(
    id="T2_P10_05",
    tier=2,
    features=("P10",),
    title="P10: Malformed FACS curve count (!= 52) and out-of-range weights rejected cleanly",
    requires=("has_host", "has_vo_facs_worker"),
    milestone="M3",
)
def test_t2_p10_05_malformed_facs_curve_count_rejection(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p10_05_") as iso:
        bad_51 = {
            "integrated_lufs": -20.0,
            "words": [{"word": "Hello", "start": 0.0, "end": 0.25}],
            "facs_frames": [{"time": 0.05, "weights": [0.1] * 51}],
        }
        ok51, errs51 = validate_vo_facs_json(bad_51)
        assert not ok51 and any("52" in e for e in errs51), errs51

        bad_range = {
            "integrated_lufs": -20.0,
            "words": [{"word": "Hello", "start": 0.0, "end": 0.25}],
            "facs_frames": [{"time": 0.05, "weights": [1.5] + [0.0] * 51}],
        }
        ok_rng, errs_rng = validate_vo_facs_json(bad_range)
        assert not ok_rng and errs_rng

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            ev = host.client.call("native_anim_editor", {"action": "set_facs", "weights": {"jawOpen": 2.5}})
            assert ev.get("ok") is True
            assert _all_numbers_finite(ev)
            jaw = next((item["weight"] for item in ev["active_facs"] if item["channel"] == "jawOpen"), None)
            assert jaw is not None and 0.0 <= float(jaw) <= 1.0, ev


# ============================================================================
# P11: comfyui_local & forge3d HTTP + Level/Terrain Importers (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P11_01",
    tier=2,
    features=("P11",),
    title="P11: ComfyUI HTTP 500 and timeout faults handled gracefully without crashing host",
    requires=("has_host", "has_comfyui_provider"),
    milestone="M3",
)
def test_t2_p11_01_comfyui_http_500_and_timeout_fault(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p11_01_") as iso, MockComfyUiServer() as comfy:
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            env_overrides={"COMFYUI_URL": comfy.base_url},
            request_timeout=ctx.timeout,
        ) as host:
            assert host.client is not None
            host.client.call(
                "native_ai_accounts",
                {"action": "sign_in", "provider": "comfyui_local", "api_key": "", "endpoint": comfy.base_url},
            )
            comfy.set_fault(status=500, body={"error": "oom_vram"})
            _call_expect_error_or_flag(
                host.client,
                "native_ai_generate_asset",
                {"provider": "comfyui_local", "mode": "text_to_texture", "prompt": "stone wall"},
            )
            comfy.set_fault(invalid_json=True)
            _call_expect_error_or_flag(
                host.client,
                "native_ai_generate_asset",
                {"provider": "comfyui_local", "mode": "text_to_texture", "prompt": "brick wall"},
            )
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P11_02",
    tier=2,
    features=("P11",),
    title="P11: Malformed TrenchBroom .map brush syntax rejected cleanly without crash",
    requires=("has_host",),
    milestone="M3",
)
def test_t2_p11_02_malformed_trenchbroom_map_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p11_02_") as iso:
        probe_valid = write_trenchbroom_map(iso.path("valid_probe.map"))
        bad_map = iso.path("malformed.map")
        bad_map.write_text(
            '{\n"classname" "worldspawn"\n{\n( 0 0 0 ) ( 1 0 0 ) BROKEN_PLANE_SYNTAX\n',
            encoding="utf-8",
        )
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                host.client.call("native_import_asset", {"path": str(probe_valid)})
            except HostRpcError as exc:
                if any(tok in exc.message.lower() for tok in ("unsupported", "unknown", "extension", "format")):
                    raise SkipPendingImpl(f"M3 pending: TrenchBroom .map importer not yet wired ({exc.message})") from exc
                raise

            _call_expect_error_or_flag(host.client, "native_import_asset", {"path": str(bad_map)})
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P11_03",
    tier=2,
    features=("P11",),
    title="P11: Invalid LDtk .ldtk and Tiled .tmj JSON schemas rejected cleanly",
    requires=("has_host",),
    milestone="M3",
)
def test_t2_p11_03_invalid_ldtk_and_tiled_schemas_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p11_03_") as iso:
        probe_ldtk = write_ldtk_json(iso.path("probe.ldtk"))
        bad_ldtk = iso.path("bad.ldtk")
        bad_ldtk.write_text(json.dumps({"jsonVersion": "1.5.3"}), encoding="utf-8")
        bad_tmj = iso.path("bad.tmj")
        bad_tmj.write_text("{corrupt tiled json", encoding="utf-8")

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                host.client.call("native_import_asset", {"path": str(probe_ldtk)})
            except HostRpcError as exc:
                if any(tok in exc.message.lower() for tok in ("unsupported", "unknown", "extension", "format")):
                    raise SkipPendingImpl(f"M3 pending: LDtk/Tiled importer not yet wired ({exc.message})") from exc
                raise

            for bad_path in (bad_ldtk, bad_tmj):
                _call_expect_error_or_flag(host.client, "native_import_asset", {"path": str(bad_path)})
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P11_04",
    tier=2,
    features=("P11",),
    title="P11: Mismatched heightfield/splatmap dimensions and 8-bit vs 16-bit boundary handled cleanly",
    requires=("has_host",),
    milestone="M3",
)
def test_t2_p11_04_mismatched_heightfield_splatmap_dimensions(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p11_04_") as iso:
        hf_16 = write_heightfield_png16(iso.path("hf16.png"), width=16, height=16)
        splat_8 = write_splatmap_rgba_png(iso.path("splat8.png"), width=8, height=8)
        hf_8bit = iso.path("hf_8bit.png")
        hf_8bit.write_bytes(build_png_bytes(16, 16, color_type=0, bit_depth=8, rows=[bytes(16)] * 16))

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_map(host.client)
            terrain_props = tools.get("native_terrain_foliage", {}).get("inputSchema", {}).get("properties", {})
            actions = set(terrain_props.get("action", {}).get("enum", []) or [])
            if "import_heightfield" not in actions and "heightfield_path" not in terrain_props:
                raise SkipPendingImpl(
                    "M3 pending: 16-bit heightfield + RGBA splatmap import not yet exposed in native_terrain_foliage"
                )
            act = "import_heightfield" if "import_heightfield" in actions else "generate"
            _call_expect_error_or_flag(
                host.client,
                "native_terrain_foliage",
                {"action": act, "heightfield_path": str(hf_16), "splatmap_path": str(splat_8)},
            )
            # 8-bit grayscale heightfield either rejected or safely quantized to finite heights
            try:
                r8 = host.client.call("native_terrain_foliage", {"action": act, "heightfield_path": str(hf_8bit)})
                assert _all_numbers_finite(r8), r8
            except HostRpcError as exc:
                _assert_real_rpc_error(exc)


@e2e_test(
    id="T2_P11_05",
    tier=2,
    features=("P11",),
    title="P11: Non-normalized splatmap weights (all-zero & saturated) handled without NaN",
    requires=("has_host",),
    milestone="M3",
)
def test_t2_p11_05_non_normalized_splatmap_weights(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p11_05_") as iso:
        hf_16 = write_heightfield_png16(iso.path("hf16.png"), width=16, height=16)
        zero_splat = iso.path("zero_splat.png")
        zero_splat.write_bytes(build_png_bytes(16, 16, color_type=6, bit_depth=8, rows=[bytes(16 * 4)] * 16))
        sat_splat = iso.path("sat_splat.png")
        sat_splat.write_bytes(build_png_bytes(16, 16, color_type=6, bit_depth=8, rows=[bytes([255] * 16 * 4)] * 16))

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_map(host.client)
            terrain_props = tools.get("native_terrain_foliage", {}).get("inputSchema", {}).get("properties", {})
            actions = set(terrain_props.get("action", {}).get("enum", []) or [])
            if "import_heightfield" not in actions and "heightfield_path" not in terrain_props:
                raise SkipPendingImpl(
                    "M3 pending: 16-bit heightfield + RGBA splatmap import not yet exposed in native_terrain_foliage"
                )
            act = "import_heightfield" if "import_heightfield" in actions else "generate"
            for bad_splat in (zero_splat, sat_splat):
                try:
                    res = host.client.call(
                        "native_terrain_foliage",
                        {"action": act, "heightfield_path": str(hf_16), "splatmap_path": str(bad_splat)},
                    )
                    assert _all_numbers_finite(res), res
                except HostRpcError as exc:
                    _assert_real_rpc_error(exc)


# ============================================================================
# P12: tracy-client & puffin Profiling + Studio Flamegraph (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P12_01",
    tier=2,
    features=("P12",),
    title="P12: /api/profiler/frame rejects wrong HTTP method and handles bad query params safely",
    requires=("has_host", "has_profiler_frame"),
    milestone="M4",
)
def test_t2_p12_01_profiler_frame_wrong_method_and_bad_query(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p12_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            st_post, _, _ = host.client.raw_post("/api/profiler/frame", json_body={"invalid": True})
            assert st_post in (400, 404, 405), f"Expected 4xx for POST /api/profiler/frame, got {st_post}"

            st_q, _, body_q = host.client.raw_get("/api/profiler/frame?frame=not_an_int&depth=-5")
            assert st_q in (200, 400), f"Unexpected status for bad query params: {st_q}"
            if st_q == 200:
                parsed = json.loads(body_q.decode("utf-8"))
                assert _all_numbers_finite(parsed), parsed
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P12_02",
    tier=2,
    features=("P12",),
    title="P12: Profiler disabled/feature-off path responds gracefully without crashing host",
    requires=("has_host",),
    milestone="M4",
)
def test_t2_p12_02_profiler_disabled_graceful_response(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p12_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            st, _, body = host.client.raw_get("/api/profiler/frame")
            if st == 404 and not ctx.caps.has_profiler_frame:
                raise SkipPendingImpl("M4 pending: /api/profiler/frame route not yet wired in aether-host")
            assert st in (200, 204, 404, 501, 503), (st, body[:200])
            if body.strip():
                doc = json.loads(body.decode("utf-8"))
                assert isinstance(doc, dict) and _all_numbers_finite(doc), doc
            live = host.client.call("native_live_profiler", {})
            assert live.get("ok") is True and _all_numbers_finite(live), live


@e2e_test(
    id="T2_P12_03",
    tier=2,
    features=("P12",),
    title="P12: native_profile_gpu clamps zero/negative warmup and frame counts cleanly",
    requires=("has_host",),
)
def test_t2_p12_03_profile_gpu_zero_negative_warmup_and_frames(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p12_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            for args in (
                {"warmup": 0, "frames": 0},
                {"warmup": -3, "frames": -5},
                {"warmup": 0, "frames": 1},
            ):
                try:
                    res = host.client.call("native_profile_gpu", args)
                    assert isinstance(res, dict) and _all_numbers_finite(res), (args, res)
                    assert int(res["measured_frames"]) >= 1, (args, res)
                    assert float(res["total_median_ms"]) >= 0.0, (args, res)
                except HostRpcError as exc:
                    _assert_real_rpc_error(exc)
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P12_04",
    tier=2,
    features=("P12",),
    title="P12: High-frame-count profiler boundary stays finite without buffer overflow",
    requires=("has_host", "has_profiler_frame"),
    milestone="M4",
)
def test_t2_p12_04_high_frame_count_profiler_boundary(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p12_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=128, height=72, request_timeout=max(ctx.timeout, 45.0)) as host:
            assert host.client is not None
            rf = host.client.call("native_render_frame", {"frames": 256}, timeout=max(ctx.timeout, 45.0))
            assert rf.get("frames") == 256, rf
            prof = host.client.get_profiler_frame()
            assert isinstance(prof, dict) and _all_numbers_finite(prof), prof


@e2e_test(
    id="T2_P12_05",
    tier=2,
    features=("P12",),
    title="P12: Unknown profiler routes and traversal paths return 404 without leaking host internals",
    requires=("has_host",),
)
def test_t2_p12_05_unknown_profiler_route_404(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p12_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            for path in ("/api/profiler/nonexistent", "/api/profiler/frame/../../etc/passwd"):
                st, _, body = host.client.raw_get(path)
                assert st == 404, f"Expected 404 for {path}, got {st} ({body[:120]!r})"
                assert b"not found" in body.lower() or b"error" in body.lower(), body
            assert host.client.health().get("protocol") == "aether.agent.v1"


# ============================================================================
# P13: proptest Invariants & VLM PlaytestCritic (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P13_01",
    tier=2,
    features=("P13",),
    title="P13: VLM PlaytestCritic rejects missing/corrupt/oversized image cleanly",
    requires=("has_host", "has_playtest_critic"),
    milestone="M4",
)
def test_t2_p13_01_vlm_playtest_critic_invalid_and_oversized_image(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p13_01_") as iso:
        corrupt_png = iso.path("corrupt.png")
        corrupt_png.write_bytes(b"NOT_A_PNG_FILE_PAYLOAD")
        missing_png = iso.path("missing_frame.png")

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_map(host.client)
            props = tools.get("playtest_critic", {}).get("inputSchema", {}).get("properties", {})
            if not any(k in props for k in ("image_path", "screenshot_path", "vlm", "check_visual", "provider")):
                raise SkipPendingImpl("M4 pending: VLM visual inspection arguments not yet exposed in playtest_critic")

            img_key = "image_path" if "image_path" in props else "screenshot_path"
            for bad_path in (missing_png, corrupt_png):
                args: dict[str, Any] = {img_key: str(bad_path)}
                if "check_visual" in props:
                    args["check_visual"] = True
                _call_expect_error_or_flag(host.client, "playtest_critic", args)
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P13_02",
    tier=2,
    features=("P13",),
    title="P13: MockByokServer invalid JSON and 503 fault handled gracefully by VLM PlaytestCritic",
    requires=("has_host", "has_playtest_critic"),
    milestone="M4",
)
def test_t2_p13_02_vlm_mock_server_invalid_json_and_503_fault(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p13_02_") as iso, MockByokServer() as mock_srv:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_map(host.client)
            props = tools.get("playtest_critic", {}).get("inputSchema", {}).get("properties", {})
            if not any(k in props for k in ("image_path", "screenshot_path", "vlm", "check_visual", "provider")):
                raise SkipPendingImpl("M4 pending: VLM visual inspection arguments not yet exposed in playtest_critic")

            host.client.call(
                "native_ai_accounts",
                {"action": "sign_in", "provider": "local_ollama", "api_key": "", "endpoint": mock_srv.endpoint_for("local_ollama")},
            )
            png_path = iso.path("fault_frame.png")
            host.client.call("native_capture_png", {"frames": 1, "path": str(png_path)})
            img_key = "image_path" if "image_path" in props else "screenshot_path"

            for fault_kwargs in ({"invalid_json": True}, {"status": 503, "body": {"error": "vlm_unavailable"}}):
                mock_srv.set_fault("local_ollama", **fault_kwargs)
                args: dict[str, Any] = {"provider": "local_ollama", img_key: str(png_path)}
                if "check_visual" in props:
                    args["check_visual"] = True
                try:
                    res = host.client.call("playtest_critic", args)
                    assert isinstance(res, dict) and _all_numbers_finite(res), res
                except HostRpcError as exc:
                    _assert_real_rpc_error(exc)
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P13_03",
    tier=2,
    features=("P13",),
    title="P13: playtest_critic rejects invalid mode and handles missing required audit arguments cleanly",
    requires=("has_host", "has_playtest_critic"),
    milestone="M3",
)
def test_t2_p13_03_playtest_critic_invalid_mode_and_missing_args(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p13_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                res = host.client.call("playtest_critic", {"mode": "invalid_critic_mode_999"})
                assert isinstance(res, dict) and _all_numbers_finite(res), res
                assert res.get("ok") is False or "error" in res or res.get("passed") is False, res
            except HostRpcError as exc:
                _assert_real_rpc_error(exc)
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P13_04",
    tier=2,
    features=("P13",),
    title="P13: Degenerate empty scene audit returns finite diagnostic without panic",
    requires=("has_host", "has_playtest_critic"),
    milestone="M3",
)
def test_t2_p13_04_degenerate_empty_scene_audit(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p13_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("clear", {})
            try:
                res = host.client.call("playtest_critic", {"check_navmesh": True, "check_physics": True, "failures": []})
                assert isinstance(res, dict) and _all_numbers_finite(res), res
                assert (
                    res.get("reachable") is False
                    or res.get("passed") is False
                    or res.get("ok") is False
                    or len(res.get("issues", [])) >= 1
                ), res
            except HostRpcError as exc:
                _assert_real_rpc_error(exc)


@e2e_test(
    id="T2_P13_05",
    tier=2,
    features=("P13",),
    title="P13: Unwalkable unreachable goal across chasm detected by playtest_critic",
    requires=("has_host", "has_playtest_critic"),
    milestone="M3",
)
def test_t2_p13_05_unwalkable_unreachable_goal_detection(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p13_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("clear", {})
            host.client.call("native_scene_graph", {"action": "spawn", "name": "IslandA", "pos": [0.0, 0.0, 0.0], "scale": [4.0, 1.0, 4.0]})
            host.client.call("native_scene_graph", {"action": "spawn", "name": "IslandB", "pos": [25.0, 0.0, 0.0], "scale": [4.0, 1.0, 4.0]})
            res = host.client.call(
                "playtest_critic",
                {"check_navmesh": True, "spawn": [0.0, 1.0, 0.0], "goal": [25.0, 1.0, 0.0]},
            )
            assert isinstance(res, dict) and _all_numbers_finite(res), res
            assert (
                res.get("reachable") is False
                or res.get("path_reachable") is False
                or res.get("passed") is False
                or len(res.get("issues", [])) >= 1
            ), res


# ============================================================================
# P14: WebSocket Viewport Streaming & Studio/DCC Parity (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P14_01",
    tier=2,
    features=("P14",),
    title="P14: /ws/viewport rejects plain HTTP GET without WebSocket Upgrade header",
    requires=("has_host", "has_ws_viewport"),
    milestone="M4",
)
def test_t2_p14_01_ws_bad_upgrade_header_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p14_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            st, _, _ = host.client.raw_get("/ws/viewport")
            assert st != 101 and st in (400, 404, 426), f"Expected non-101 rejection for plain GET /ws/viewport, got {st}"


@e2e_test(
    id="T2_P14_02",
    tier=2,
    features=("P14",),
    title="P14: WebSocket close handshake (code=1000) terminates cleanly without hanging host",
    requires=("has_host", "has_ws_viewport"),
    milestone="M4",
)
def test_t2_p14_02_ws_close_handshake_clean(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p14_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            ws = host.client.connect_ws_viewport(timeout=5.0)
            _ = ws.recv_bytes(timeout=5.0)
            ws.close(code=1000, reason="normal_e2e_close")
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P14_03",
    tier=2,
    features=("P14",),
    title="P14: WebSocket malformed text and invalid binary frames do not crash host",
    requires=("has_host", "has_ws_viewport"),
    milestone="M4",
)
def test_t2_p14_03_ws_malformed_and_oversized_frame_resilience(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p14_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                with host.client.connect_ws_viewport(timeout=5.0) as ws:
                    ws.send_text("{not-valid-ws-json!!!")
                    ws.send_binary(b"\x00" * 65536)
            except (WebSocketError, WebSocketClosedError, OSError):
                pass
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P14_04",
    tier=2,
    features=("P14",),
    title="P14: Sequential WebSocket reconnects succeed cleanly without socket leak",
    requires=("has_host", "has_ws_viewport"),
    milestone="M4",
)
def test_t2_p14_04_ws_sequential_reconnects(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p14_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=160, height=90, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            for attempt in range(3):
                with host.client.connect_ws_viewport(timeout=5.0) as ws:
                    frame = ws.recv_bytes(timeout=5.0)
                    assert len(frame) > 64, (attempt, len(frame))
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P14_05",
    tier=2,
    features=("P14",),
    title="P14: DCC connectors reject invalid ops and missing file:// paths cleanly without crash",
    requires=("has_host",),
)
def test_t2_p14_05_dcc_connector_invalid_op_and_missing_path(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p14_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            for tool in ("maya_connect", "fbx_connect", "usd_connect", "blender_connect"):
                _call_expect_error_or_flag(host.client, tool, {"op": "bogus_dcc_op_999"})
                # Missing file:// path must either return structured error or honest fixture fallback, never panic
                try:
                    res = host.client.call(tool, {"op": "export", "source": "file:///nonexistent_dcc_asset_999.fbx"})
                    assert isinstance(res, dict), (tool, res)
                except HostRpcError as exc:
                    _assert_real_rpc_error(exc)
            assert host.client.health().get("protocol") == "aether.agent.v1"


# ============================================================================
# P15: rerecast + polyanya Navmesh & parry3d Collision Upgrade (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P15_01",
    tier=2,
    features=("P15",),
    title="P15: Disconnected navmesh islands return unreachable/empty path gracefully",
    requires=("has_host", "has_rerecast_nav"),
    milestone="M5",
)
def test_t2_p15_01_disconnected_navmesh_islands(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p15_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("clear", {})
            host.client.call("native_scene_graph", {"action": "spawn", "name": "Isl1", "pos": [-20.0, 0.0, 0.0], "scale": [4.0, 0.5, 4.0]})
            host.client.call("native_scene_graph", {"action": "spawn", "name": "Isl2", "pos": [20.0, 0.0, 0.0], "scale": [4.0, 0.5, 4.0]})
            host.client.call("rebuild_nav", {"backend": "rerecast"})
            try:
                res = host.client.call("navmesh_path", {"fx": -20.0, "fy": 0.5, "fz": 0.0, "tx": 20.0, "ty": 0.5, "tz": 0.0})
                assert res.get("reachable") is False or len(res.get("path", [])) == 0 or res.get("ok") is False, res
            except HostRpcError as exc:
                _assert_real_rpc_error(exc)


@e2e_test(
    id="T2_P15_02",
    tier=2,
    features=("P15",),
    title="P15: Zero/negative agent radius and invalid slope (>90 deg) rejected or clamped safely",
    requires=("has_host", "has_rerecast_nav"),
    milestone="M5",
)
def test_t2_p15_02_invalid_agent_radius_and_slope_bounds(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p15_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            for bad_args in (
                {"backend": "rerecast", "agent_radius": -1.0},
                {"backend": "rerecast", "agent_radius": 0.0},
                {"backend": "rerecast", "max_slope_deg": 120.0},
            ):
                try:
                    res = host.client.call("rebuild_nav", bad_args)
                    assert _all_numbers_finite(res), (bad_args, res)
                except HostRpcError as exc:
                    _assert_real_rpc_error(exc)
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P15_03",
    tier=2,
    features=("P15",),
    title="P15: Degenerate coplanar mesh convex decomposition handled by parry3d without NaN",
    requires=("has_host", "has_parry3d_physics"),
    milestone="M5",
)
def test_t2_p15_03_degenerate_coplanar_mesh_parry3d(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p15_03_") as iso:
        degen_obj = iso.path("coplanar.obj")
        degen_obj.write_text("v 0 0 0\nv 1 0 0\nv 2 0 0\nf 1 2 3\n", encoding="utf-8")
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                imp = host.client.call("native_import_asset", {"path": str(degen_obj)})
                assert _all_numbers_finite(imp), imp
            except HostRpcError as exc:
                _assert_real_rpc_error(exc)
            step = host.client.call("native_physics_step", {"backend": "parry3d", "steps": 5})
            assert _all_numbers_finite(step), step


@e2e_test(
    id="T2_P15_04",
    tier=2,
    features=("P15",),
    title="P15: Extreme and non-finite coordinates in nav/physics queries rejected without corrupting state",
    requires=("has_host", "has_rerecast_nav", "has_parry3d_physics"),
    milestone="M5",
)
def test_t2_p15_04_extreme_coordinate_rejection(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p15_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                res = host.client.call("native_raycast", {"origin": [1e30, 1e30, 1e30], "direction": [0.0, -1.0, 0.0], "max_dist": 1e30})
                assert _all_numbers_finite(res), res
            except HostRpcError as exc:
                _assert_real_rpc_error(exc)
            assert host.client.health().get("protocol") == "aether.agent.v1"


@e2e_test(
    id="T2_P15_05",
    tier=2,
    features=("P15",),
    title="P15: Blocked crouch clearance ceiling detected by nav/playtest audit",
    requires=("has_host", "has_rerecast_nav", "has_parry3d_physics"),
    milestone="M5",
)
def test_t2_p15_05_blocked_crouch_clearance_detection(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p15_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("clear", {})
            host.client.call("native_scene_graph", {"action": "spawn", "name": "Floor", "pos": [0.0, -0.5, 0.0], "scale": [10.0, 1.0, 10.0]})
            # Low overhang 0.4m above floor blocks even crouching agent
            host.client.call("native_scene_graph", {"action": "spawn", "name": "LowCeiling", "pos": [0.0, 0.65, -2.0], "scale": [6.0, 0.5, 2.0]})
            res = host.client.call(
                "playtest_critic",
                {"check_navmesh": True, "check_physics": True, "crouch_height": 1.1, "spawn": [0.0, 0.5, 0.0], "goal": [0.0, 0.5, -4.0]},
            )
            assert isinstance(res, dict), res
            assert res.get("reachable") is False or res.get("passed") is False or len(res.get("issues", [])) >= 1, res


# ============================================================================
# P16: sentry-minidump Crash Capture & Steam/USCO AI Provenance (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P16_01",
    tier=2,
    features=("P16",),
    title="P16: Missing or corrupt ai_provenance block rejected by validator and aether-cook",
    requires=("has_aether_cook", "has_provenance_manifest"),
    milestone="M5",
)
def test_t2_p16_01_missing_or_corrupt_ai_provenance_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p16_01_") as iso:
        no_prov_meta = write_aether_meta(iso.path("no_prov.glb.aether.meta"), kind="mesh", ai_provenance=None)
        ok_np, errs_np = validate_aether_meta(no_prov_meta, require_ai_provenance=True)
        assert not ok_np and any("ai_provenance" in e for e in errs_np), errs_np

        bad_ratio_meta = write_aether_meta(
            iso.path("bad_ratio.glb.aether.meta"),
            kind="mesh",
            ai_provenance={"origin": "ai_assisted", "human_authored_ratio": 2.5},
        )
        ok_br, errs_br = validate_aether_meta(bad_ratio_meta, require_ai_provenance=True)
        assert not ok_br and errs_br

        in_dir = iso.path("bad_prov_in")
        in_dir.mkdir(parents=True, exist_ok=True)
        write_minimal_glb(in_dir / "bad_asset.glb")
        (in_dir / "bad_asset.glb.aether.meta").write_text("{corrupt meta json", encoding="utf-8")
        cook = CookProcess(ctx.binaries.aether_cook, iso, timeout=ctx.timeout)
        res = cook.run(["--input", str(in_dir), "--output", str(iso.cook_out), "--provenance"])
        assert res.returncode != 0, f"Expected cook failure on corrupt .aether.meta: {res.stdout}\n{res.stderr}"


@e2e_test(
    id="T2_P16_02",
    tier=2,
    features=("P16",),
    title="P16: Unrecognized provenance classification and contradictory Steam disclosure rejected",
    requires=("has_aether_cook", "has_provenance_manifest"),
    milestone="M5",
)
def test_t2_p16_02_unrecognized_or_contradictory_provenance_rejected(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p16_02_") as iso:
        contradictory = {
            "assets": [
                {
                    "asset_id": "11111111-2222-4333-8444-555566667777",
                    "path": "meshes/ai.glb",
                    "ai_provenance": build_ai_provenance_dict(origin="ai_generated"),
                }
            ],
            "steam_disclosure": {"uses_generative_ai": False},
            "usco_audit": {"human_authored_ratio": 0.1},
        }
        ok_c, errs_c = validate_provenance_manifest(contradictory)
        assert not ok_c and any("steam" in e.lower() or "uses_generative_ai" in e for e in errs_c), errs_c

        in_dir = iso.path("bad_origin_in")
        in_dir.mkdir(parents=True, exist_ok=True)
        write_minimal_glb(in_dir / "mystery.glb")
        write_aether_meta(
            in_dir / "mystery.glb.aether.meta",
            kind="mesh",
            ai_provenance={"origin": "alien_unknown_origin_999", "human_authored_ratio": 0.5},
        )
        cook = CookProcess(ctx.binaries.aether_cook, iso, timeout=ctx.timeout)
        res = cook.run(["--input", str(in_dir), "--output", str(iso.cook_out), "--provenance"])
        assert res.returncode != 0, f"Expected cook rejection for unrecognized origin: {res.stdout}\n{res.stderr}"


@e2e_test(
    id="T2_P16_03",
    tier=2,
    features=("P16",),
    title="P16: Empty input directory to aether-cook returns graceful non-zero diagnostic",
    requires=("has_aether_cook",),
    milestone="M5",
)
def test_t2_p16_03_aether_cook_empty_input_dir(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p16_03_") as iso:
        empty_in = iso.path("empty_assets")
        empty_in.mkdir(parents=True, exist_ok=True)
        cook = CookProcess(ctx.binaries.aether_cook, iso, timeout=ctx.timeout)
        res = cook.run(["--input", str(empty_in), "--output", str(iso.cook_out)])
        assert res.returncode != 0, f"Expected non-zero exit for empty input dir: {res.stdout}"
        assert res.stderr.strip() or res.stdout.strip()


@e2e_test(
    id="T2_P16_04",
    tier=2,
    features=("P16",),
    title="P16: Unwritable output path (existing file) to aether-cook fails cleanly with diagnostic",
    requires=("has_aether_cook",),
    milestone="M5",
)
def test_t2_p16_04_aether_cook_unwritable_output_dir(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t2_p16_04_") as iso:
        in_dir = iso.path("valid_in")
        in_dir.mkdir(parents=True, exist_ok=True)
        write_minimal_glb(in_dir / "tri.glb")
        write_ai_provenance_fixture(in_dir / "tri.glb.aether.meta", kind="mesh")

        blocking_file = iso.path("not_a_directory")
        blocking_file.write_text("file blocking output directory", encoding="utf-8")
        cook = CookProcess(ctx.binaries.aether_cook, iso, timeout=ctx.timeout)
        res = cook.run(["--input", str(in_dir), "--output", str(blocking_file)])
        assert res.returncode != 0, f"Expected non-zero exit when output path is a regular file: {res.stdout}"
        assert res.stderr.strip() or res.stdout.strip()


@e2e_test(
    id="T2_P16_05",
    tier=2,
    features=("P16",),
    title="P16: Unwritable crash dump directory boundary handled without secondary crash or hang",
    requires=("has_host", "has_crash_minidump"),
    milestone="M5",
)
def test_t2_p16_05_unwritable_crash_dump_dir_boundary(ctx: E2EContext) -> None:
    if not ctx.caps.has_crash_minidump:
        raise SkipPendingImpl("M5 pending: crash minidump capture not yet wired")
    assert ctx.binaries.aether_host is not None
    with ctx.new_isolated_env("t2_p16_05_") as iso:
        blocking_file = iso.path("blocked_crash_dir")
        sentinel_text = "cannot create directory here"
        blocking_file.write_text(sentinel_text, encoding="utf-8")
        used_tool = False
        host_survived = False
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            env_overrides={"AETHER_CRASH_DIR": str(blocking_file)},
            request_timeout=ctx.timeout,
        ) as host:
            assert host.client is not None
            assert host.client.health().get("protocol") == "aether.agent.v1"
            tools = _tool_map(host.client)
            if "native_crash_test" in tools:
                used_tool = True
                props = tools["native_crash_test"].get("inputSchema", {}).get("properties", {})
                crash_args: dict[str, Any] = {}
                if "dump_dir" in props:
                    crash_args["dump_dir"] = str(blocking_file)
                elif "dir" in props:
                    crash_args["dir"] = str(blocking_file)
                if "dry_run" in props:
                    crash_args["dry_run"] = False
                try:
                    res = host.client.call("native_crash_test", crash_args, timeout=min(ctx.timeout, 10.0))
                    assert isinstance(res, dict), res
                    host_survived = True
                except HostRpcError as exc:
                    _assert_real_rpc_error(exc)
                    host_survived = True
                except (OSError, urllib.error.URLError, http.client.HTTPException, HostApiError, EOFError):
                    if host.proc is not None:
                        host.proc.wait(timeout=min(ctx.timeout, 10.0))
                if host_survived:
                    assert host.client.health().get("protocol") == "aether.agent.v1"

        if not used_tool:
            proc = subprocess.run(
                [str(ctx.binaries.aether_host), "--trigger-crash-test"],
                cwd=str(iso.work),
                env=iso.build_env({"AETHER_CRASH_DIR": str(blocking_file)}),
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                timeout=min(ctx.timeout, 15.0),
                check=False,
            )
            combined = f"{proc.stdout}\n{proc.stderr}".lower()
            assert "unknown flag" not in combined, (
                f"has_crash_minidump is enabled, but neither native_crash_test nor --trigger-crash-test exists: {combined}"
            )

        assert blocking_file.is_file() and blocking_file.read_text(encoding="utf-8") == sentinel_text, (
            "Unwritable crash dir sentinel file was overwritten or deleted"
        )


# ============================================================================
# P17: Completeness, E2E Suite & Reproducible Benchmarks (5 tests)
# ============================================================================


@e2e_test(
    id="T2_P17_01",
    tier=2,
    features=("P17",),
    title="P17: aether-bench compare rejects mismatched PNG dimensions and .exr under --linear-rec709",
    requires=("has_bench",),
)
def test_t2_p17_01_aether_bench_compare_dimension_mismatch_and_exr(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_bench is not None
    with ctx.new_isolated_env("t2_p17_01_") as iso:
        p32 = iso.path("img32.png")
        p24 = iso.path("img24.png")
        p32.write_bytes(build_png_bytes(32, 32, color_type=6, bit_depth=8, rows=[bytes([100, 100, 100, 255] * 32)] * 32))
        p24.write_bytes(build_png_bytes(24, 24, color_type=6, bit_depth=8, rows=[bytes([100, 100, 100, 255] * 24)] * 24))

        proc_dim = subprocess.run(
            [str(ctx.binaries.aether_bench), "compare", str(p32), str(p24)],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert proc_dim.returncode != 0, proc_dim.stdout
        assert "dimensions differ" in proc_dim.stderr.lower(), proc_dim.stderr

        exr_a = iso.path("a.exr")
        exr_b = iso.path("b.exr")
        exr_a.write_bytes(b"\x76\x2f\x31\x01")
        exr_b.write_bytes(b"\x76\x2f\x31\x01")
        proc_exr = subprocess.run(
            [str(ctx.binaries.aether_bench), "compare", str(exr_a), str(exr_b), "--linear-rec709"],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert proc_exr.returncode != 0, proc_exr.stdout
        assert "exr" in proc_exr.stderr.lower(), proc_exr.stderr


@e2e_test(
    id="T2_P17_02",
    tier=2,
    features=("P17",),
    title="P17: aether-bench preflight rejects invalid contract JSON, duplicate keys, and missing receipts",
    requires=("has_bench",),
)
def test_t2_p17_02_aether_bench_preflight_rejects_invalid_contract(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_bench is not None
    with ctx.new_isolated_env("t2_p17_02_") as iso:
        bad_contract = iso.path("bad_contract.json")
        bad_contract.write_text('{"schema": "wrong.schema/9", "facts": {}}', encoding="utf-8")
        dup_contract = iso.path("dup_contract.json")
        dup_contract.write_text('{"schema": "aether.render-match/1", "schema": "aether.render-match/1"}', encoding="utf-8")
        missing_run = iso.path("missing_run.json")

        for cpath in (bad_contract, dup_contract):
            proc = subprocess.run(
                [str(ctx.binaries.aether_bench), "preflight", str(cpath), str(missing_run), str(missing_run)],
                cwd=str(iso.work),
                env=iso.build_env(),
                capture_output=True,
                text=True,
                timeout=ctx.timeout,
                check=False,
            )
            assert proc.returncode == 1, f"Expected rc=1 for {cpath.name}, got {proc.returncode}"
            rep = json.loads(proc.stdout)
            assert rep["eligible"] is False and len(rep["errors"]) >= 1, rep


@e2e_test(
    id="T2_P17_03",
    tier=2,
    features=("P17",),
    title="P17: aether-bench audit-retained rejects missing and empty evidence directories",
    requires=("has_bench",),
)
def test_t2_p17_03_aether_bench_audit_retained_missing_dir(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_bench is not None
    with ctx.new_isolated_env("t2_p17_03_") as iso:
        missing_dir = iso.path("missing_evidence")
        empty_dir = iso.path("empty_evidence")
        empty_dir.mkdir(parents=True, exist_ok=True)
        for target in (missing_dir, empty_dir):
            proc = subprocess.run(
                [str(ctx.binaries.aether_bench), "audit-retained", str(target)],
                cwd=str(iso.work),
                env=iso.build_env(),
                capture_output=True,
                text=True,
                timeout=ctx.timeout,
                check=False,
            )
            assert proc.returncode != 0, (target, proc.stdout)
            assert proc.stderr.strip(), (target, proc.stdout)


@e2e_test(
    id="T2_P17_04",
    tier=2,
    features=("P17",),
    title="P17: aether-bench rejects unknown subcommand and invalid CLI arg counts non-zero",
    requires=("has_bench",),
)
def test_t2_p17_04_aether_bench_unknown_subcommand(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_bench is not None
    with ctx.new_isolated_env("t2_p17_04_") as iso:
        for args, expected_codes in (
            (["unknown_subcmd_xyz"], (2,)),
            (["compare"], (1, 2)),
            (["preflight", "only_one_arg"], (2,)),
        ):
            proc = subprocess.run(
                [str(ctx.binaries.aether_bench), *args],
                cwd=str(iso.work),
                env=iso.build_env(),
                capture_output=True,
                text=True,
                timeout=ctx.timeout,
                check=False,
            )
            assert proc.returncode in expected_codes, (args, proc.returncode, proc.stderr)
            assert proc.stderr.strip(), args


@e2e_test(
    id="T2_P17_05",
    tier=2,
    features=("P17",),
    title="P17: run_e2e.py --mode strict exits non-zero on simulated SKIP_PENDING_IMPL and FAIL",
)
def test_t2_p17_05_run_e2e_strict_mode_gates_skip_and_fail(ctx: E2EContext) -> None:
    run_e2e_py = ctx.e2e_root / "run_e2e.py"
    assert run_e2e_py.is_file(), f"Missing {run_e2e_py}"
    with ctx.new_isolated_env("t2_p17_05_") as iso:
        synth_root = iso.path("synth_e2e")
        (synth_root / "tier1").mkdir(parents=True)
        (synth_root / "tier1" / "test_sim.py").write_text(
            "from lib.registry import SkipPendingImpl, e2e_test\n\n"
            "@e2e_test('T1_SIM_SKIP', tier=1, features=['P17'], title='Simulated pending skip')\n"
            "def t_skip(ctx):\n"
            "    raise SkipPendingImpl('simulated pending')\n",
            encoding="utf-8",
        )
        p_prog = subprocess.run(
            [sys.executable, str(run_e2e_py), "--tests-root", str(synth_root), "--mode", "progressive"],
            cwd=str(ctx.engine_root),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert p_prog.returncode == 0, f"Expected rc=0 in progressive mode: {p_prog.stdout}\n{p_prog.stderr}"

        p_strict = subprocess.run(
            [sys.executable, str(run_e2e_py), "--tests-root", str(synth_root), "--mode", "strict"],
            cwd=str(ctx.engine_root),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert p_strict.returncode == 1, f"Expected rc=1 in strict mode on SKIP_PENDING_IMPL: {p_strict.stdout}\n{p_strict.stderr}"

        (synth_root / "tier1" / "test_sim.py").write_text(
            "from lib.registry import e2e_test\n\n"
            "@e2e_test('T1_SIM_FAIL', tier=1, features=['P17'], title='Simulated failure')\n"
            "def t_fail(ctx):\n"
            "    raise AssertionError('simulated failure')\n",
            encoding="utf-8",
        )
        p_fail_prog = subprocess.run(
            [sys.executable, str(run_e2e_py), "--tests-root", str(synth_root), "--mode", "progressive"],
            cwd=str(ctx.engine_root),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert p_fail_prog.returncode == 1, f"Expected rc=1 on FAIL even in progressive mode: {p_fail_prog.stdout}"
