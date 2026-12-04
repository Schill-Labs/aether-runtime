"""Tier 1 opaque-box E2E tests for Features P09-P17 (Authoring, QA, Profiling & Commercial Readiness)."""

from __future__ import annotations

import hashlib
import http.client
import json
import math
import os
import re
import struct
import subprocess
import sys
import time
import tomllib
import urllib.error
from pathlib import Path
from typing import Any

from fixtures.generators import (
    build_ai_provenance_dict,
    build_minimal_glb_bytes,
    build_minimal_rgba_png_bytes,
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
    McpStdioClient,
)
from lib.inspectors import (
    is_valid_uuid128,
    parse_aether_meta,
    parse_wav,
    validate_aether_meta,
    validate_provenance_manifest,
    validate_vo_facs_json,
)
from lib.mock_servers import MockByokServer, MockComfyUiServer, MockForge3dServer
from lib.registry import E2EContext, SkipPendingImpl, e2e_test

PNG_MAGIC = b"\x89PNG\r\n\x1a\n"


def _tool_map(client: HostHttpClient) -> dict[str, dict[str, Any]]:
    payload = client.tools_json()
    out: dict[str, dict[str, Any]] = {}
    for item in payload.get("tools", []):
        if isinstance(item, dict) and isinstance(item.get("name"), str):
            out[item["name"]] = item
    return out


def _cargo_tool_env(ctx: E2EContext, iso: Any) -> dict[str, str]:
    real_home = Path(os.environ.get("USERPROFILE") or os.environ.get("HOME") or str(Path.home()))
    overrides: dict[str, str | None] = {
        "CARGO_HOME": os.environ.get("CARGO_HOME") or str(real_home / ".cargo"),
        "RUSTUP_HOME": os.environ.get("RUSTUP_HOME") or str(real_home / ".rustup"),
        "RUSTUP_AUTO_INSTALL": "0",
    }
    if ctx.binaries.cargo_target_dir is not None:
        overrides["CARGO_TARGET_DIR"] = str(ctx.binaries.cargo_target_dir)
    return iso.build_env(overrides)


def _find_narrative_tool(tools: dict[str, dict[str, Any]], candidates: tuple[str, ...]) -> str | None:
    for name in candidates:
        if name in tools:
            return name
    return None


def _invoke_narrative(
    client: HostHttpClient,
    tools: dict[str, dict[str, Any]],
    specific_candidates: tuple[str, ...],
    specific_args: dict[str, Any],
    generic_action: str,
    generic_args: dict[str, Any],
) -> Any:
    specific = _find_narrative_tool(tools, specific_candidates)
    if specific is not None:
        return client.call(specific, specific_args)
    generic = _find_narrative_tool(
        tools,
        ("native_narrative", "native_dialogue", "native_quest", "native_locale"),
    )
    if generic is not None:
        payload = dict(generic_args)
        payload.setdefault("action", generic_action)
        return client.call(generic, payload)
    raise SkipPendingImpl("M3 pending: narrative/dialogue/quest MCP tools not yet exposed")


def _f32_to_f16_le(val: float) -> bytes:
    if val == 0.0:
        return b"\x00\x00"
    bits = struct.unpack("<I", struct.pack("<f", float(val)))[0]
    sign = (bits >> 16) & 0x8000
    exp = ((bits >> 23) & 0xFF) - 112
    exp = max(1, min(30, exp))
    frac = (bits >> 13) & 0x03FF
    return struct.pack("<H", sign | (exp << 10) | frac)


def _sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _canonical_json_bytes(obj: Any) -> bytes:
    return json.dumps(obj, sort_keys=True, separators=(",", ":")).encode("utf-8")


# ============================================================================
# P09: Narrative DialogueTree, Ink/Yarn, QuestGraph & LocaleTable (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P09_01",
    tier=1,
    features=("P09",),
    title="P09: Ingest compiled .ink.json story and traverse branching choices deterministically",
    requires=("has_host", "has_narrative_tools"),
    milestone="M3",
)
def test_t1_p09_01_ink_json_ingest_and_branching(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p09_01_") as iso:
        ink_path = write_ink_json(iso.path("story.ink.json"), title="VaultGate")
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_map(host.client)
            loaded = _invoke_narrative(
                host.client,
                tools,
                ("narrative_load_story", "dialogue_start", "narrative_run"),
                {"path": str(ink_path), "format": "ink", "knot": "start"},
                "load_ink",
                {"path": str(ink_path), "knot": "start"},
            )
            assert isinstance(loaded, dict) and loaded.get("ok") is not False, loaded
            dump_loaded = json.dumps(loaded).lower()
            assert "vault gate" in dump_loaded or "inspect relay" in dump_loaded, loaded

            chosen = _invoke_narrative(
                host.client,
                tools,
                ("narrative_choose",),
                {"choice_index": 0, "index": 0},
                "choose",
                {"choice_index": 0, "index": 0},
            )
            assert isinstance(chosen, dict) and chosen.get("ok") is not False, chosen
            state = _invoke_narrative(
                host.client,
                tools,
                ("narrative_get_state",),
                {},
                "get_state",
                {},
            )
            assert isinstance(state, dict) and state.get("ok") is not False, state
            state_blob = json.dumps(state).lower()
            assert "relay" in state_blob or "completed" in state_blob, state


@e2e_test(
    id="T1_P09_02",
    tier=1,
    features=("P09",),
    title="P09: Ingest .yarn script and execute DialogueRunner knot jumps and variables",
    requires=("has_host", "has_narrative_tools"),
    milestone="M3",
)
def test_t1_p09_02_yarn_ingest_and_runner_state(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p09_02_") as iso:
        yarn_path = write_yarn_script(iso.path("outpost.yarn"), title="Start")
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_map(host.client)
            loaded = _invoke_narrative(
                host.client,
                tools,
                ("narrative_load_story", "dialogue_start", "narrative_run"),
                {"path": str(yarn_path), "format": "yarn", "node": "Start"},
                "load_yarn",
                {"path": str(yarn_path), "node": "Start"},
            )
            assert isinstance(loaded, dict) and loaded.get("ok") is not False, loaded
            assert "shields" in json.dumps(loaded).lower() or "relay" in json.dumps(loaded).lower(), loaded

            stepped = _invoke_narrative(
                host.client,
                tools,
                ("narrative_choose",),
                {"choice_index": 0, "index": 0},
                "choose",
                {"choice_index": 0, "index": 0},
            )
            assert isinstance(stepped, dict) and stepped.get("ok") is not False, stepped
            state = _invoke_narrative(
                host.client,
                tools,
                ("narrative_get_state",),
                {},
                "get_state",
                {},
            )
            assert isinstance(state, dict), state
            blob = json.dumps(state).lower()
            assert "relayonline" in blob or "unlocked" in blob or "reputation" in blob, state


@e2e_test(
    id="T1_P09_03",
    tier=1,
    features=("P09",),
    title="P09: QuestGraph objective progression updates WorldHash deterministically across runs",
    requires=("has_host", "has_narrative_tools"),
    milestone="M3",
)
def test_t1_p09_03_quest_graph_deterministic_world_hash(ctx: E2EContext) -> None:
    hashes: list[str] = []
    for run_idx in range(2):
        with ctx.new_isolated_env(f"t1_p09_03_{run_idx}_") as iso:
            ink_path = write_ink_json(iso.path("quest_story.ink.json"), title="QuestRun")
            with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
                assert host.client is not None
                tools = _tool_map(host.client)
                h0 = host.client.call("world_hash", {})["hash"]
                _invoke_narrative(
                    host.client,
                    tools,
                    ("narrative_load_story",),
                    {"path": str(ink_path), "format": "ink", "knot": "start"},
                    "load_ink",
                    {"path": str(ink_path), "knot": "start"},
                )
                _invoke_narrative(
                    host.client,
                    tools,
                    ("narrative_choose",),
                    {"choice_index": 0, "index": 0},
                    "choose",
                    {"choice_index": 0, "index": 0},
                )
                q_res = _invoke_narrative(
                    host.client,
                    tools,
                    ("native_quest",),
                    {"action": "advance", "quest_id": "q_intro", "status": "completed"},
                    "quest_advance",
                    {"quest_id": "q_intro", "status": "completed"},
                )
                assert isinstance(q_res, dict) and q_res.get("ok") is not False, q_res
                h1 = host.client.call("world_hash", {})["hash"]
                assert h1 != h0, "QuestGraph progression must mutate WorldHash"
                hashes.append(str(h1))
    assert hashes[0] == hashes[1], f"QuestGraph WorldHash not deterministic: {hashes}"


@e2e_test(
    id="T1_P09_04",
    tier=1,
    features=("P09",),
    title="P09: LocaleTable CSV and JSON export produces valid localization files",
    requires=("has_host", "has_narrative_tools"),
    milestone="M3",
)
def test_t1_p09_04_locale_table_csv_json_export(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p09_04_") as iso:
        ink_path = write_ink_json(iso.path("locale_story.ink.json"), title="LocaleStory")
        csv_out = iso.path("locale_export.csv")
        json_out = iso.path("locale_export.json")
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
            csv_res = _invoke_narrative(
                host.client,
                tools,
                ("native_locale",),
                {"action": "export", "format": "csv", "path": str(csv_out)},
                "export_locale",
                {"format": "csv", "path": str(csv_out)},
            )
            assert isinstance(csv_res, dict) and csv_res.get("ok") is not False, csv_res
            assert csv_out.is_file() and len(csv_out.read_text(encoding="utf-8").splitlines()) >= 2

            json_res = _invoke_narrative(
                host.client,
                tools,
                ("native_locale",),
                {"action": "export", "format": "json", "path": str(json_out)},
                "export_locale",
                {"format": "json", "path": str(json_out)},
            )
            assert isinstance(json_res, dict) and json_res.get("ok") is not False, json_res
            assert json_out.is_file()
            loc_obj = json.loads(json_out.read_text(encoding="utf-8"))
            assert isinstance(loc_obj, (dict, list)) and len(loc_obj) >= 1, loc_obj


@e2e_test(
    id="T1_P09_05",
    tier=1,
    features=("P09",),
    title="P09: UnifiedScene narrative state save/reload round-trip and Studio UI panel presence",
    requires=("has_host", "has_narrative_tools"),
    milestone="M3",
)
def test_t1_p09_05_unified_scene_narrative_save_reload_and_studio_ui(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p09_05_") as iso:
        ink_path = write_ink_json(iso.path("save_story.ink.json"), title="SavedNarrative")
        save_path = iso.path("narrative_scene.aether.json")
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
            _invoke_narrative(
                host.client,
                tools,
                ("narrative_choose",),
                {"choice_index": 0, "index": 0},
                "choose",
                {"choice_index": 0, "index": 0},
            )
            saved = host.client.call("native_save_project", {"path": str(save_path)})
            assert saved.get("ok") is True and save_path.is_file(), saved
            saved_hash = saved["world_hash"]

            host.client.call("clear", {})
            reloaded = host.client.call("native_load_project", {"path": str(save_path)})
            assert reloaded.get("world_hash") == saved_hash, (saved_hash, reloaded)

            st, _, body = host.client.raw_get("/")
            assert st == 200
            html = body.decode("utf-8", errors="replace").lower()
            assert "dialogue" in html or "narrative" in html or "quest" in html, (
                "studio_ui.html missing Narrative/Dialogue/Quest panel"
            )


# ============================================================================
# P10: Local Kokoro-82M + faster-whisper + ffmpeg VO & 52-FACS Lip-Sync (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P10_01",
    tier=1,
    features=("P10",),
    title="P10: vo_facs_worker.py synthesizes valid PCM RIFF/WAV VO audio for dialogue line",
    requires=("has_vo_facs_worker", "has_ffmpeg"),
    milestone="M3",
)
def test_t1_p10_01_vo_worker_emits_valid_wav(ctx: E2EContext) -> None:
    assert ctx.binaries.vo_facs_worker is not None
    with ctx.new_isolated_env("t1_p10_01_") as iso:
        out_wav = iso.path("vo_line.wav")
        out_json = iso.path("vo_line.json")
        proc = subprocess.run(
            [
                sys.executable,
                str(ctx.binaries.vo_facs_worker),
                "--text",
                "The vault gate is sealed.",
                "--output-wav",
                str(out_wav),
                "--output-json",
                str(out_json),
            ],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=max(ctx.timeout, 120.0),
            check=False,
        )
        assert proc.returncode == 0, f"vo_facs_worker failed: {proc.stderr}\n{proc.stdout}"
        assert out_wav.is_file() and out_wav.stat().st_size > 44
        wav = parse_wav(out_wav)
        assert wav.sample_rate >= 16000 and wav.duration_s > 0.1 and wav.peak_amplitude > 0.0, wav


@e2e_test(
    id="T1_P10_02",
    tier=1,
    features=("P10",),
    title="P10: ffmpeg -20 LUFS loudness normalization validated via validate_vo_facs_json",
    requires=("has_vo_facs_worker", "has_ffmpeg"),
    milestone="M3",
)
def test_t1_p10_02_vo_lufs_normalization(ctx: E2EContext) -> None:
    assert ctx.binaries.vo_facs_worker is not None
    with ctx.new_isolated_env("t1_p10_02_") as iso:
        out_wav = iso.path("vo_norm.wav")
        out_json = iso.path("vo_norm.json")
        proc = subprocess.run(
            [
                sys.executable,
                str(ctx.binaries.vo_facs_worker),
                "--text",
                "Restore power at the relay.",
                "--target-lufs",
                "-20.0",
                "--output-wav",
                str(out_wav),
                "--output-json",
                str(out_json),
            ],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=max(ctx.timeout, 120.0),
            check=False,
        )
        assert proc.returncode == 0, f"vo_facs_worker failed: {proc.stderr}\n{proc.stdout}"
        assert out_json.is_file()
        ok, errs = validate_vo_facs_json(out_json, target_lufs=-20.0, lufs_tolerance=3.0)
        assert ok, errs


@e2e_test(
    id="T1_P10_03",
    tier=1,
    features=("P10",),
    title="P10: faster-whisper emits monotonic word-timestamp JSON aligned with spoken line",
    requires=("has_vo_facs_worker", "has_ffmpeg"),
    milestone="M3",
)
def test_t1_p10_03_faster_whisper_word_timestamps(ctx: E2EContext) -> None:
    assert ctx.binaries.vo_facs_worker is not None
    with ctx.new_isolated_env("t1_p10_03_") as iso:
        out_wav = iso.path("vo_words.wav")
        out_json = iso.path("vo_words.json")
        proc = subprocess.run(
            [
                sys.executable,
                str(ctx.binaries.vo_facs_worker),
                "--text",
                "Relay power is back online.",
                "--output-wav",
                str(out_wav),
                "--output-json",
                str(out_json),
            ],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=max(ctx.timeout, 120.0),
            check=False,
        )
        assert proc.returncode == 0, f"vo_facs_worker failed: {proc.stderr}\n{proc.stdout}"
        doc = json.loads(out_json.read_text(encoding="utf-8"))
        words = doc.get("words") or doc.get("word_timestamps") or []
        assert isinstance(words, list) and len(words) >= 2, doc
        prev_start = -1.0
        for item in words:
            st = float(item.get("start", item.get("start_s", -1.0)))
            en = float(item.get("end", item.get("end_s", -1.0)))
            assert 0.0 <= st <= en and st >= prev_start, (prev_start, item)
            prev_start = st


@e2e_test(
    id="T1_P10_04",
    tier=1,
    features=("P10",),
    title="P10: 52-FACS morph curve output drives native_anim_editor and native_character_ai",
    requires=("has_host", "has_vo_facs_worker"),
    milestone="M3",
)
def test_t1_p10_04_facs_curves_compatible_with_anim_editor(ctx: E2EContext) -> None:
    assert ctx.binaries.vo_facs_worker is not None
    with ctx.new_isolated_env("t1_p10_04_") as iso:
        out_wav = iso.path("vo_facs.wav")
        out_json = iso.path("vo_facs.json")
        proc = subprocess.run(
            [
                sys.executable,
                str(ctx.binaries.vo_facs_worker),
                "--text",
                "Open the gate now.",
                "--output-wav",
                str(out_wav),
                "--output-json",
                str(out_json),
            ],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=max(ctx.timeout, 120.0),
            check=False,
        )
        assert proc.returncode == 0, f"vo_facs_worker failed: {proc.stderr}\n{proc.stdout}"
        ok, errs = validate_vo_facs_json(out_json)
        assert ok, errs
        doc = json.loads(out_json.read_text(encoding="utf-8"))
        frames = doc.get("facs_frames") or doc.get("frames") or doc.get("keyframes") or []
        first_weights = frames[0].get("weights") or frames[0].get("morphs")

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            if isinstance(first_weights, dict):
                facs_payload = first_weights
            else:
                facs_payload = {"jawOpen": float(first_weights[0]), "mouthSmileLeft": float(first_weights[1])}
            anim_res = host.client.call("native_anim_editor", {"action": "set_facs", "weights": facs_payload})
            assert anim_res.get("ok") is True, anim_res

            words = doc.get("words") or doc.get("word_timestamps") or []
            phonemes = [
                {"time": float(w.get("start", w.get("start_s", 0.0))), "phoneme": str(w.get("word", w.get("text", "a")))[:1].lower() or "a"}
                for w in words[:4]
            ]
            cai_res = host.client.call(
                "native_character_ai",
                {"dt": 0.016, "facs": facs_payload, "phonemes": phonemes, "lip_sync_time": 0.05},
            )
            assert cai_res.get("ok") is True, cai_res


@e2e_test(
    id="T1_P10_05",
    tier=1,
    features=("P10",),
    title="P10: Batch .ink.json dialogue VO emission produces audio and FACS curves for all knots",
    requires=("has_vo_facs_worker", "has_ffmpeg"),
    milestone="M3",
)
def test_t1_p10_05_batch_ink_dialogue_vo_emission(ctx: E2EContext) -> None:
    assert ctx.binaries.vo_facs_worker is not None
    with ctx.new_isolated_env("t1_p10_05_") as iso:
        ink_path = write_ink_json(iso.path("batch_story.ink.json"), title="BatchVO")
        out_dir = iso.path("vo_batch_out")
        out_dir.mkdir(parents=True, exist_ok=True)
        proc = subprocess.run(
            [
                sys.executable,
                str(ctx.binaries.vo_facs_worker),
                "--ink",
                str(ink_path),
                "--output-dir",
                str(out_dir),
            ],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=max(ctx.timeout, 90.0),
            check=False,
        )
        assert proc.returncode == 0, f"batch vo_facs_worker failed: {proc.stderr}\n{proc.stdout}"
        jsons = sorted(out_dir.glob("*.json"))
        wavs = sorted(out_dir.glob("*.wav")) + sorted(out_dir.glob("*.ogg"))
        assert len(jsons) >= 2 and len(wavs) >= 2, (jsons, wavs)
        for jf in jsons:
            ok, errs = validate_vo_facs_json(jf)
            assert ok, (jf.name, errs)


# ============================================================================
# P11: comfyui_local & forge3d HTTP + Level/Terrain Importers (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P11_01",
    tier=1,
    features=("P11",),
    title="P11: AiHub comfyui_local workflow submits /prompt and fetches /view output via MockComfyUiServer",
    requires=("has_host", "has_comfyui_provider"),
    milestone="M3",
)
def test_t1_p11_01_comfyui_local_aihub_workflow(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p11_01_") as iso, MockComfyUiServer() as comfy:
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            env_overrides={"COMFYUI_URL": comfy.base_url},
            request_timeout=ctx.timeout,
        ) as host:
            assert host.client is not None
            sign_res = host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "comfyui_local",
                    "api_key": "",
                    "endpoint": comfy.base_url,
                },
            )
            assert sign_res.get("ok") is True, sign_res

            gen_res = host.client.call(
                "native_ai_generate_asset",
                {
                    "provider": "comfyui_local",
                    "mode": "text_to_texture",
                    "prompt": "seamless weathered cobblestone PBR albedo",
                    "auto_spawn": False,
                },
            )
            assert isinstance(gen_res, dict) and gen_res.get("ok") is True, gen_res
            reqs = comfy.requests_for("comfyui_local")
            assert any(r.method == "POST" and r.path == "/prompt" for r in reqs), reqs


@e2e_test(
    id="T1_P11_02",
    tier=1,
    features=("P11",),
    title="P11: AiHub forge3d_local HTTP /api/jobs workflow completes via MockForge3dServer",
    requires=("has_host",),
    milestone="M3",
)
def test_t1_p11_02_forge3d_local_http_jobs_workflow(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p11_02_") as iso, MockForge3dServer() as forge:
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            env_overrides={"FORGE3D_API_URL": forge.base_url},
            request_timeout=ctx.timeout,
        ) as host:
            assert host.client is not None
            accounts = host.client.call("native_ai_accounts", {"action": "list"})
            forge_acc = next((p for p in accounts.get("providers", []) if p.get("id") == "forge3d_local"), {})
            # Attempt HTTP sign_in / generation; if host still expects FORGE3D_HOME only, gate cleanly.
            try:
                host.client.call(
                    "native_ai_accounts",
                    {"action": "sign_in", "provider": "forge3d_local", "api_key": "", "endpoint": forge.base_url},
                )
            except HostRpcError:
                pass

            gen_res = host.client.call(
                "native_ai_generate_asset",
                {
                    "provider": "forge3d_local",
                    "mode": "text_to_3d",
                    "prompt": "modular sci-fi generator crate",
                    "auto_spawn": False,
                },
            )
            forge_reqs = forge.requests_for("forge3d_local")
            if not any(r.method == "POST" and r.path == "/api/jobs" for r in forge_reqs):
                raise SkipPendingImpl(
                    f"M3 pending: forge3d_local HTTP /api/jobs integration not yet wired (forge3d_acc={forge_acc}, res={gen_res})"
                )
            assert isinstance(gen_res, dict) and gen_res.get("ok") is True, gen_res


@e2e_test(
    id="T1_P11_03",
    tier=1,
    features=("P11",),
    title="P11: TrenchBroom .map brush and entity level ingest via native_import_asset",
    requires=("has_host",),
    milestone="M3",
)
def test_t1_p11_03_trenchbroom_map_ingest(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p11_03_") as iso:
        map_path = write_trenchbroom_map(iso.path("greybox_arena.map"))
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            try:
                res = host.client.call("native_import_asset", {"path": str(map_path)})
            except HostRpcError as exc:
                msg = exc.message.lower()
                if any(tok in msg for tok in ("unsupported", "unknown", "extension", "format")):
                    raise SkipPendingImpl(f"M3 pending: TrenchBroom .map importer not yet wired ({exc.message})") from exc
                raise
            assert isinstance(res, dict) and res.get("ok") is not False, res
            assert "imported" in res or "entities" in res or "triangles" in res, res


@e2e_test(
    id="T1_P11_04",
    tier=1,
    features=("P11",),
    title="P11: LDtk .ldtk and Tiled .tmj 2D tile/entity level ingest",
    requires=("has_host",),
    milestone="M3",
)
def test_t1_p11_04_ldtk_and_tiled_tmj_ingest(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p11_04_") as iso:
        ldtk_path = write_ldtk_json(iso.path("world.ldtk"))
        tmj_path = write_tiled_tmj(iso.path("arena.tmj"))
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            for level_path, fmt in ((ldtk_path, "LDtk"), (tmj_path, "Tiled")):
                try:
                    res = host.client.call("native_import_asset", {"path": str(level_path)})
                except HostRpcError as exc:
                    msg = exc.message.lower()
                    if any(tok in msg for tok in ("unsupported", "unknown", "extension", "format")):
                        raise SkipPendingImpl(f"M3 pending: {fmt} importer not yet wired ({exc.message})") from exc
                    raise
                assert isinstance(res, dict) and res.get("ok") is not False, (fmt, res)


@e2e_test(
    id="T1_P11_05",
    tier=1,
    features=("P11",),
    title="P11: 16-bit PNG heightfield and RGBA splatmap terrain import",
    requires=("has_host",),
    milestone="M3",
)
def test_t1_p11_05_heightfield_png16_and_splatmap_import(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p11_05_") as iso:
        hf_path = write_heightfield_png16(iso.path("terrain_height.png"), width=16, height=16)
        splat_path = write_splatmap_rgba_png(iso.path("terrain_splat.png"), width=16, height=16)
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_map(host.client)
            terrain_props = tools.get("native_terrain_foliage", {}).get("inputSchema", {}).get("properties", {})
            actions = set(terrain_props.get("action", {}).get("enum", []) or [])
            if "import_heightfield" in actions or "heightfield_path" in terrain_props:
                action_name = "import_heightfield" if "import_heightfield" in actions else "generate"
                res = host.client.call(
                    "native_terrain_foliage",
                    {
                        "action": action_name,
                        "heightfield_path": str(hf_path),
                        "splatmap_path": str(splat_path),
                    },
                )
                assert isinstance(res, dict) and res.get("ok") is not False, res
            else:
                raise SkipPendingImpl(
                    "M3 pending: 16-bit heightfield + RGBA splatmap import not yet exposed in native_terrain_foliage"
                )


# ============================================================================
# P12: tracy-client & puffin Profiling + Studio Flamegraph (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P12_01",
    tier=1,
    features=("P12",),
    title="P12: Cargo.toml declares profile-tracy and profile-puffin feature flags cleanly",
    requires=("has_cargo",),
    milestone="M4",
)
def test_t1_p12_01_cargo_profile_feature_flags(ctx: E2EContext) -> None:
    assert ctx.binaries.cargo is not None
    crates_to_check = ("aether-core", "aether-render", "aether-host")
    declared: dict[str, set[str]] = {}
    for crate in crates_to_check:
        toml_path = ctx.engine_root / "crates" / crate / "Cargo.toml"
        data = tomllib.loads(toml_path.read_text(encoding="utf-8"))
        declared[crate] = set((data.get("features") or {}).keys())

    missing = [
        f"{crate}:{feat}"
        for crate in crates_to_check
        for feat in ("profile-tracy", "profile-puffin")
        if feat not in declared[crate]
    ]
    if missing:
        raise SkipPendingImpl(f"M4 pending: profiler Cargo feature flags missing: {missing}")

    with ctx.new_isolated_env("t1_p12_01_") as iso:
        proc = subprocess.run(
            [str(ctx.binaries.cargo), "metadata", "--offline", "--no-deps", "--format-version", "1"],
            cwd=str(ctx.engine_root),
            env=_cargo_tool_env(ctx, iso),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=ctx.timeout,
            check=False,
        )
        assert proc.returncode == 0, proc.stderr
        meta = json.loads(proc.stdout)
        pkgs = {p["name"]: p for p in meta.get("packages", [])}
        for crate in crates_to_check:
            feats = pkgs[crate].get("features", {})
            assert "profile-tracy" in feats and "profile-puffin" in feats, (crate, feats)


@e2e_test(
    id="T1_P12_02",
    tier=1,
    features=("P12",),
    title="P12: GET /api/profiler/frame returns JSON frame scope tree",
    requires=("has_host", "has_profiler_frame"),
    milestone="M4",
)
def test_t1_p12_02_get_api_profiler_frame(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p12_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("native_render_frame", {"frames": 2})
            frame_doc = host.client.get_profiler_frame()
            assert isinstance(frame_doc, dict), frame_doc
            assert frame_doc.get("ok") is not False, frame_doc
            scopes = frame_doc.get("scopes") or frame_doc.get("threads") or frame_doc.get("spans") or frame_doc.get("root")
            assert scopes is not None, f"Missing scope tree in /api/profiler/frame: {frame_doc}"


@e2e_test(
    id="T1_P12_03",
    tier=1,
    features=("P12",),
    title="P12: studio_ui.html exposes interactive flamegraph panel wired to /api/profiler/frame",
    requires=("has_host", "has_profiler_frame"),
    milestone="M4",
)
def test_t1_p12_03_studio_ui_flamegraph_panel(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p12_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            st, _, body = host.client.raw_get("/")
            assert st == 200
            html = body.decode("utf-8", errors="replace").lower()
            assert "/api/profiler/frame" in html, "studio_ui.html missing /api/profiler/frame fetch"
            assert "flamegraph" in html or "profiler" in html, "studio_ui.html missing flamegraph panel"
            assert "<canvas" in html or "<svg" in html, "studio_ui.html missing Canvas/SVG flamegraph surface"


@e2e_test(
    id="T1_P12_04",
    tier=1,
    features=("P12",),
    title="P12: native_live_profiler and native_profile_gpu report finite frame and VRAM metrics over HTTP and MCP",
    requires=("has_host",),
)
def test_t1_p12_04_live_profiler_and_profile_gpu_mcp_http(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p12_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("boot_playable", {"goal": "profiler verification"})
            host.client.call("native_render_frame", {"frames": 2})

            live = host.client.call("native_live_profiler", {})
            assert live.get("ok") is True, live
            assert math.isfinite(float(live["cpu_ms"])) and float(live["cpu_ms"]) >= 0.0, live
            assert math.isfinite(float(live["vram_mb"])) and float(live["vram_mb"]) > 0.0, live
            assert int(live["meshlet_count"]) > 0, live

            gpu = host.client.call("native_profile_gpu", {"warmup": 2, "frames": 6})
            assert gpu["warmup_frames"] == 2 and gpu["measured_frames"] == 6, gpu
            assert float(gpu["pbr_p95_ms"]) >= float(gpu["pbr_median_ms"]) >= 0.0, gpu
            assert float(gpu["total_p95_ms"]) >= float(gpu["total_median_ms"]) > 0.0, gpu
            assert float(gpu["effective_gpu_fps"]) > 0.0, gpu

        with McpStdioClient(ctx.binaries.aether_host, iso, timeout=ctx.timeout) as mcp:
            mcp.initialize()
            mcp_live, is_err = mcp.call_tool("native_live_profiler", {})
            assert not is_err and isinstance(mcp_live, dict) and mcp_live.get("ok") is True, mcp_live


@e2e_test(
    id="T1_P12_05",
    tier=1,
    features=("P12",),
    title="P12: Multi-frame profiler capture delta reflects rendered frame progression",
    requires=("has_host", "has_profiler_frame"),
    milestone="M4",
)
def test_t1_p12_05_multi_frame_profiler_delta(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p12_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            f1 = host.client.get_profiler_frame()
            host.client.call("native_render_frame", {"frames": 5})
            f2 = host.client.get_profiler_frame()
            assert isinstance(f1, dict) and isinstance(f2, dict)
            idx1 = f1.get("frame_index") or f1.get("frame") or f1.get("seq")
            idx2 = f2.get("frame_index") or f2.get("frame") or f2.get("seq")
            if isinstance(idx1, int) and isinstance(idx2, int):
                assert idx2 > idx1, (f1, f2)


# ============================================================================
# P13: proptest Invariants & VLM PlaytestCritic (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P13_01",
    tier=1,
    features=("P13",),
    title="P13: proptest dependency and invariant test suites are declared in workspace metadata",
    requires=("has_cargo",),
    milestone="M4",
)
def test_t1_p13_01_proptest_invariants_declared(ctx: E2EContext) -> None:
    assert ctx.binaries.cargo is not None
    with ctx.new_isolated_env("t1_p13_01_") as iso:
        cargo_env = _cargo_tool_env(ctx, iso)
        proc = subprocess.run(
            [str(ctx.binaries.cargo), "metadata", "--no-deps", "--offline", "--format-version", "1"],
            cwd=str(ctx.engine_root),
            env=cargo_env,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=ctx.timeout,
            check=False,
        )
        assert proc.returncode == 0, proc.stderr
        meta = json.loads(proc.stdout)
        proptest_pkgs = [
            pkg["name"]
            for pkg in meta.get("packages", [])
            if any(dep.get("name") == "proptest" for dep in pkg.get("dependencies", []))
        ]
        if not proptest_pkgs:
            raise SkipPendingImpl("M4 pending: proptest crate not yet added to workspace dependencies")

        listed_tests: list[str] = []
        for pkg in proptest_pkgs:
            proc_list = subprocess.run(
                [str(ctx.binaries.cargo), "test", "--offline", "-p", str(pkg), "--", "--list"],
                cwd=str(ctx.engine_root),
                env=cargo_env,
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                timeout=max(ctx.timeout, 120.0),
                check=False,
            )
            assert proc_list.returncode == 0, f"cargo test --list failed for {pkg}: {proc_list.stderr}\n{proc_list.stdout}"
            listed_tests.extend(
                ln.strip()
                for ln in proc_list.stdout.splitlines()
                if ln.strip().endswith(": test")
            )
        assert listed_tests, f"proptest dependency present in {proptest_pkgs}, but cargo test -- --list found no compiled test targets"


@e2e_test(
    id="T1_P13_02",
    tier=1,
    features=("P13",),
    title="P13: playtest_critic passes clean walkable scene navmesh and physics audit",
    requires=("has_host", "has_playtest_critic"),
    milestone="M3",
)
def test_t1_p13_02_playtest_critic_clean_scene_audit(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p13_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("boot_playable", {"goal": "clean nav physics audit"})
            host.client.call("rebuild_nav", {})
            res = host.client.call(
                "playtest_critic",
                {"check_navmesh": True, "check_physics": True, "failures": []},
            )
            assert isinstance(res, dict) and res.get("ok") is True, res
            assert res.get("reachable") is not False and res.get("path_reachable") is not False, res
            assert int(res.get("fall_through_count", 0)) == 0, res
            assert res.get("issues", []) == [], res


@e2e_test(
    id="T1_P13_03",
    tier=1,
    features=("P13",),
    title="P13: playtest_critic detects intentional overlap, softlock, or fall-kill violation",
    requires=("has_host", "has_playtest_critic"),
    milestone="M3",
)
def test_t1_p13_03_playtest_critic_detects_violation(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p13_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("clear", {})
            host.client.call("native_scene_graph", {"action": "spawn", "name": "Floor", "pos": [0.0, -0.5, 0.0], "scale": [6.0, 1.0, 6.0]})
            for wall_name, pos, scale in (
                ("W_N", [0.0, 1.5, -3.0], [6.0, 4.0, 0.5]),
                ("W_S", [0.0, 1.5, 3.0], [6.0, 4.0, 0.5]),
                ("W_E", [3.0, 1.5, 0.0], [0.5, 4.0, 6.0]),
                ("W_W", [-3.0, 1.5, 0.0], [0.5, 4.0, 6.0]),
            ):
                host.client.call("native_scene_graph", {"action": "spawn", "name": wall_name, "pos": pos, "scale": scale})

            res = host.client.call(
                "playtest_critic",
                {"check_navmesh": True, "check_physics": True, "spawn": [0.0, 0.5, 0.0], "goal": [18.0, 0.5, 0.0]},
            )
            assert isinstance(res, dict), res
            assert (
                res.get("reachable") is False
                or res.get("passed") is False
                or res.get("ok") is False
                or len(res.get("issues", [])) >= 1
            ), f"Expected violation detected on sealed softlock scene: {res}"


@e2e_test(
    id="T1_P13_04",
    tier=1,
    features=("P13",),
    title="P13: VLM PlaytestCritic inspects cropped 1080p native_capture_png via MockByokServer",
    requires=("has_host", "has_playtest_critic"),
    milestone="M4",
)
def test_t1_p13_04_vlm_playtest_critic_visual_inspection(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p13_04_") as iso, MockByokServer() as mock_srv:
        with HostProcess(ctx.binaries.aether_host, iso, width=640, height=360, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            tools = _tool_map(host.client)
            props = tools.get("playtest_critic", {}).get("inputSchema", {}).get("properties", {})
            if not any(k in props for k in ("image_path", "screenshot_path", "vlm", "check_visual", "provider")):
                raise SkipPendingImpl("M4 pending: VLM visual inspection arguments not yet exposed in playtest_critic")

            host.client.call(
                "native_ai_accounts",
                {
                    "action": "sign_in",
                    "provider": "local_ollama",
                    "api_key": "",
                    "model": "qwen2.5vl:7b",
                    "endpoint": mock_srv.endpoint_for("local_ollama"),
                },
            )
            host.client.call("boot_playable", {"goal": "vlm inspection"})
            png_path = iso.path("critic_frame.png")
            host.client.call("native_capture_png", {"frames": 2, "path": str(png_path)})
            assert png_path.is_file()

            mock_srv.clear_requests()
            args: dict[str, Any] = {"provider": "local_ollama", "model": "qwen2.5vl:7b"}
            if "image_path" in props:
                args["image_path"] = str(png_path)
            else:
                args["screenshot_path"] = str(png_path)
            if "check_visual" in props:
                args["check_visual"] = True
            res = host.client.call("playtest_critic", args)
            assert isinstance(res, dict) and res.get("ok") is True, res
            posts = [r for r in mock_srv.requests_for("local_ollama") if r.method == "POST"]
            assert len(posts) >= 1, "Expected VLM request sent to MockByokServer local_ollama"


@e2e_test(
    id="T1_P13_05",
    tier=1,
    features=("P13",),
    title="P13: VLM PlaytestCritic handles local VLM fault with cloud fallback or structured diagnostic",
    requires=("has_host", "has_playtest_critic"),
    milestone="M4",
)
def test_t1_p13_05_vlm_fault_and_cloud_fallback(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p13_05_") as iso, MockByokServer() as mock_srv:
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
            host.client.call(
                "native_ai_accounts",
                {"action": "sign_in", "provider": "openai_codex", "api_key": "e2e-vlm-fb-key", "endpoint": mock_srv.endpoint_for("openai_codex")},
            )
            png_path = iso.path("vlm_fallback.png")
            host.client.call("native_capture_png", {"frames": 1, "path": str(png_path)})
            mock_srv.set_fault("local_ollama", status=503, body={"error": "vlm_busy"})

            args: dict[str, Any] = {"provider": "local_ollama", "fallback_provider": "openai_codex"}
            args["image_path" if "image_path" in props else "screenshot_path"] = str(png_path)
            if "check_visual" in props:
                args["check_visual"] = True
            try:
                res = host.client.call("playtest_critic", args)
                assert isinstance(res, dict), res
            except HostRpcError as exc:
                assert exc.message.strip(), exc
            assert host.client.health().get("protocol") == "aether.agent.v1"


# ============================================================================
# P14: WebSocket Viewport Streaming & Studio/DCC Parity (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P14_01",
    tier=1,
    features=("P14",),
    title="P14: GET /ws/viewport completes RFC 6455 WebSocket upgrade handshake",
    requires=("has_host", "has_ws_viewport"),
    milestone="M4",
)
def test_t1_p14_01_ws_viewport_handshake(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p14_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            with host.client.connect_ws_viewport() as ws:
                assert ws.response_headers.get("upgrade", "").lower() == "websocket", ws.response_headers
                assert "sec-websocket-accept" in ws.response_headers, ws.response_headers


@e2e_test(
    id="T1_P14_02",
    tier=1,
    features=("P14",),
    title="P14: /ws/viewport streams valid binary viewport frames with low latency",
    requires=("has_host", "has_ws_viewport"),
    milestone="M4",
)
def test_t1_p14_02_ws_viewport_streams_binary_frames(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p14_02_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("boot_playable", {"goal": "ws binary frame check"})
            with host.client.connect_ws_viewport(timeout=5.0) as ws:
                t0 = time.perf_counter()
                frame = ws.recv_bytes(timeout=5.0)
                dt_ms = (time.perf_counter() - t0) * 1000.0
                assert len(frame) > 64, f"Unexpectedly small WS viewport frame: {len(frame)}B"
                assert dt_ms < 2000.0, f"Initial WS frame took {dt_ms:.1f}ms"
                is_img = frame.startswith(b"\xff\xd8") or frame.startswith(PNG_MAGIC) or len(frame) >= 320 * 180
                assert is_img, f"Unrecognized binary viewport frame header: {frame[:16]!r}"


@e2e_test(
    id="T1_P14_03",
    tier=1,
    features=("P14",),
    title="P14: Camera input updates streamed WebSocket viewport frame contents",
    requires=("has_host", "has_ws_viewport"),
    milestone="M4",
)
def test_t1_p14_03_ws_viewport_interactive_camera_update(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p14_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, width=320, height=180, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("boot_playable", {"goal": "ws camera orbit"})
            with host.client.connect_ws_viewport(timeout=5.0) as ws:
                frame1 = ws.recv_bytes(timeout=5.0)
                host.client.call("native_fly_camera", {"orbit_yaw": 0.9, "orbit_pitch": 0.25})
                host.client.call("native_render_frame", {"frames": 2})
                # Drain any queued pre-orbit frame and inspect subsequent frame
                frame2 = ws.recv_bytes(timeout=5.0)
                for _ in range(3):
                    if frame2 != frame1:
                        break
                    frame2 = ws.recv_bytes(timeout=5.0)
                assert frame2 != frame1, "Expected camera orbit to update streamed WS viewport frame"


@e2e_test(
    id="T1_P14_04",
    tier=1,
    features=("P14",),
    title="P14: studio_ui.html consumes /ws/viewport and maintains Studio/MCP tool parity",
    requires=("has_host", "has_ws_viewport"),
    milestone="M4",
)
def test_t1_p14_04_studio_ui_ws_and_mcp_parity(ctx: E2EContext) -> None:
    if not ctx.caps.has_ws_viewport:
        raise SkipPendingImpl("M4 pending: /ws/viewport and Studio parity not yet implemented")
    with ctx.new_isolated_env("t1_p14_04_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            st, _, body = host.client.raw_get("/")
            assert st == 200
            html = body.decode("utf-8", errors="replace")
            low = html.lower()
            assert "/ws/viewport" in low and "websocket" in low, "studio_ui.html missing /ws/viewport WebSocket consumer"
            tools = host.client.tools_json().get("tools", [])
            assert len(tools) >= 62, f"Expected >= 62 MCP tools, got {len(tools)}"
            native_tools = [
                str(t.get("name", ""))
                for t in tools
                if isinstance(t, dict) and str(t.get("name", "")).startswith("native_")
            ]
            assert native_tools, "Expected native_* tools in /agent/tools.json"

            consumes_tools_json = "/agent/tools.json" in low and "/aether/call" in low
            has_m1_m4_controls = bool(
                re.search(r"\baudio\b", low)
                and re.search(r"\b(narrative|dialogue|quest)\b", low)
                and ("/api/profiler/frame" in low or "flamegraph" in low)
                and "/ws/viewport" in low
            )
            if not consumes_tools_json:
                assert has_m1_m4_controls, (
                    "studio_ui.html neither consumes /agent/tools.json nor exposes M1-M4 controls "
                    "(audio, narrative/quest, /api/profiler/frame or flamegraph, /ws/viewport)"
                )
                missing_native = [name for name in native_tools if name not in html]
                assert not missing_native, (
                    f"studio_ui.html neither wires /agent/tools.json nor references native_* tools: {missing_native}"
                )


@e2e_test(
    id="T1_P14_05",
    tier=1,
    features=("P14",),
    title="P14: DCC connectors (maya/houdini/substance/zbrush/fbx/usd) export and verify deterministic parity",
    requires=("has_host",),
)
def test_t1_p14_05_dcc_connectors_parity_and_diagnostics(ctx: E2EContext) -> None:
    connectors = (
        "maya_connect",
        "houdini_connect",
        "substance_connect",
        "zbrush_connect",
        "fbx_connect",
        "usd_connect",
    )
    with ctx.new_isolated_env("t1_p14_05_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            for tool in connectors:
                exp = host.client.call(tool, {"op": "export", "source": "stub://hero", "latch": True, "verify": True})
                assert isinstance(exp, dict) and exp.get("ok") is True, (tool, exp)
                mesh_hash = exp.get("mesh_hash")
                assert isinstance(mesh_hash, str) and len(mesh_hash) > 0, (tool, exp)
                assert "fixture" in exp, f"{tool} must expose honest fixture/transcode indicator: {exp}"

                ver = host.client.call(tool, {"op": "verify", "mesh_hash": mesh_hash})
                assert isinstance(ver, dict) and ver.get("ok") is True, (tool, ver)


# ============================================================================
# P15: rerecast + polyanya Navmesh & parry3d Collision Upgrade (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P15_01",
    tier=1,
    features=("P15",),
    title="P15: Multi-level bridge navmesh pathfinding succeeds via rerecast + polyanya",
    requires=("has_host", "has_rerecast_nav"),
    milestone="M5",
)
def test_t1_p15_01_rerecast_multilevel_bridge_navmesh(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p15_01_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("clear", {})
            host.client.call("native_scene_graph", {"action": "spawn", "name": "LowerDeck", "pos": [-4.0, 0.0, 0.0], "scale": [4.0, 0.5, 4.0]})
            host.client.call("native_scene_graph", {"action": "spawn", "name": "BridgeRamp", "pos": [0.0, 1.0, 0.0], "scale": [4.0, 0.5, 2.0]})
            host.client.call("native_scene_graph", {"action": "spawn", "name": "UpperBalcony", "pos": [4.0, 2.0, 0.0], "scale": [4.0, 0.5, 4.0]})
            nav = host.client.call("rebuild_nav", {"backend": "rerecast"})
            assert int(nav.get("navmesh_polys", 0)) >= 1, nav
            path_res = host.client.call("navmesh_path", {"fx": -4.0, "fy": 0.5, "fz": 0.0, "tx": 4.0, "ty": 2.5, "tz": 0.0})
            assert int(path_res.get("length", 0)) >= 2, path_res


@e2e_test(
    id="T1_P15_02",
    tier=1,
    features=("P15",),
    title="P15: parry3d convex decomposition and raycast/overlap queries succeed",
    requires=("has_host", "has_parry3d_physics"),
    milestone="M5",
)
def test_t1_p15_02_parry3d_convex_decomp_and_queries(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p15_02_") as iso:
        glb_path = write_minimal_glb(iso.path("collider_mesh.glb"))
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            imp = host.client.call("native_import_asset", {"path": str(glb_path)})
            assert isinstance(imp, dict), imp
            step = host.client.call(
                "native_physics_step",
                {
                    "reset": True,
                    "backend": "parry3d",
                    "spawn_bodies": [{"position": [0.0, 2.0, 0.0], "mass": 1.0, "radius": 0.5}],
                    "dt": 1.0 / 60.0,
                    "steps": 60,
                },
            )
            assert step.get("contacts", 0) >= 1, step
            hit = host.client.call("native_raycast", {"origin": [0.0, 5.0, 0.0], "direction": [0.0, -1.0, 0.0], "max_dist": 20.0})
            assert hit.get("hit") is True, hit


@e2e_test(
    id="T1_P15_03",
    tier=1,
    features=("P15",),
    title="P15: playtest_critic validates crouch clearance and slope/step-height on multi-level geometry",
    requires=("has_host", "has_rerecast_nav", "has_parry3d_physics"),
    milestone="M5",
)
def test_t1_p15_03_playtest_critic_crouch_and_slope_multilevel(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p15_03_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            host.client.call("boot_playable", {"goal": "multilevel clearance"})
            host.client.call("rebuild_nav", {})
            res = host.client.call(
                "playtest_critic",
                {
                    "check_navmesh": True,
                    "check_physics": True,
                    "slope_deg": 35.0,
                    "step_height": 0.35,
                    "crouch_height": 1.1,
                },
            )
            assert isinstance(res, dict) and res.get("ok") is True, res
            assert res.get("reachable") is not False, res


@e2e_test(
    id="T1_P15_04",
    tier=1,
    features=("P15",),
    title="P15: rerecast, polyanya, and parry3d dependencies and benchmarks are declared",
    requires=("has_cargo",),
    milestone="M5",
)
def test_t1_p15_04_rerecast_parry3d_cargo_and_benches_present(ctx: E2EContext) -> None:
    if not (ctx.caps.has_rerecast_nav or ctx.caps.has_parry3d_physics):
        raise SkipPendingImpl("M5 pending: rerecast/polyanya/parry3d integration not yet enabled")
    assert ctx.binaries.cargo is not None
    with ctx.new_isolated_env("t1_p15_04_") as iso:
        proc = subprocess.run(
            [str(ctx.binaries.cargo), "metadata", "--offline", "--format-version", "1"],
            cwd=str(ctx.engine_root),
            env=_cargo_tool_env(ctx, iso),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=ctx.timeout,
            check=False,
        )
        assert proc.returncode == 0, proc.stderr
        names = {p.get("name") for p in json.loads(proc.stdout).get("packages", [])}
        assert "parry3d" in names or "rerecast" in names or "polyanya" in names, sorted(names)[:20]


@e2e_test(
    id="T1_P15_05",
    tier=1,
    features=("P15",),
    title="P15: rerecast navmesh + parry3d physics produce deterministic WorldHash across fresh sessions",
    requires=("has_host", "has_rerecast_nav", "has_parry3d_physics"),
    milestone="M5",
)
def test_t1_p15_05_deterministic_nav_physics_world_hash(ctx: E2EContext) -> None:
    hashes: list[str] = []
    for idx in range(2):
        with ctx.new_isolated_env(f"t1_p15_05_{idx}_") as iso:
            with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
                assert host.client is not None
                host.client.call("boot_playable", {"goal": "deterministic nav physics"})
                host.client.call("rebuild_nav", {})
                host.client.call("native_physics_step", {"steps": 30, "dt": 1.0 / 60.0})
                hashes.append(str(host.client.call("world_hash", {})["hash"]))
    assert hashes[0] == hashes[1], f"Nav/physics WorldHash non-deterministic: {hashes}"


# ============================================================================
# P16: sentry-minidump Crash Capture & Steam/USCO AI Provenance (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P16_01",
    tier=1,
    features=("P16",),
    title="P16: Crash/panic capture hook records WorldHash, TxId, and seed metadata into sandbox",
    requires=("has_host", "has_crash_minidump"),
    milestone="M5",
)
def test_t1_p16_01_crash_hook_records_world_hash_tx_seed(ctx: E2EContext) -> None:
    if not ctx.caps.has_crash_minidump:
        raise SkipPendingImpl("M5 pending: crash minidump capture not yet wired")
    assert ctx.binaries.aether_host is not None
    with ctx.new_isolated_env("t1_p16_01_") as iso:
        dump_dir = iso.path("crash_dumps")
        dump_dir.mkdir(parents=True, exist_ok=True)
        used_tool = False
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            env_overrides={"AETHER_CRASH_DIR": str(dump_dir)},
            request_timeout=ctx.timeout,
        ) as host:
            assert host.client is not None
            tools = _tool_map(host.client)
            if "native_crash_test" in tools:
                used_tool = True
                props = tools["native_crash_test"].get("inputSchema", {}).get("properties", {})
                crash_args: dict[str, Any] = {}
                if "dump_dir" in props:
                    crash_args["dump_dir"] = str(dump_dir)
                elif "dir" in props:
                    crash_args["dir"] = str(dump_dir)
                if "dry_run" in props:
                    crash_args["dry_run"] = False
                try:
                    res = host.client.call("native_crash_test", crash_args, timeout=min(ctx.timeout, 10.0))
                    assert isinstance(res, dict) and res.get("ok") is True, res
                except (OSError, urllib.error.URLError, http.client.HTTPException, HostApiError, EOFError):
                    if host.proc is not None:
                        host.proc.wait(timeout=min(ctx.timeout, 10.0))

        if not used_tool:
            proc = subprocess.run(
                [str(ctx.binaries.aether_host), "--trigger-crash-test"],
                cwd=str(iso.work),
                env=iso.build_env({"AETHER_CRASH_DIR": str(dump_dir)}),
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

        json_files = sorted(dump_dir.rglob("*.json"))
        dmp_files = sorted(dump_dir.rglob("*.dmp"))
        artifacts = json_files + dmp_files
        assert artifacts, f"Expected generated .json/.dmp crash artifact in {dump_dir}"
        for art in artifacts:
            assert art.stat().st_size > 0, f"Empty crash artifact: {art}"
        assert json_files, f"Expected crash metadata .json artifact in {dump_dir} (found {artifacts})"
        json_dumps = [json.loads(p.read_text(encoding="utf-8")) for p in json_files]
        blob = json.dumps(json_dumps).lower()
        assert "world_hash" in blob or "worldhash" in blob, json_dumps
        assert "tx_id" in blob or "txid" in blob or '"tx"' in blob, json_dumps
        assert "seed" in blob, json_dumps


@e2e_test(
    id="T1_P16_02",
    tier=1,
    features=("P16",),
    title="P16: Spatial JSONL (x, y, z, event) telemetry emission records finite coordinates",
    requires=("has_host", "has_crash_minidump"),
    milestone="M5",
)
def test_t1_p16_02_spatial_jsonl_telemetry_emission(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p16_02_") as iso:
        telem_path = iso.path("telemetry.jsonl")
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            env_overrides={"AETHER_TELEMETRY_JSONL": str(telem_path)},
            request_timeout=ctx.timeout,
        ) as host:
            assert host.client is not None
            host.client.call("boot_playable", {"goal": "telemetry check"})
            host.client.call("sim_step", {"seconds": 0.25})
        assert telem_path.is_file(), f"Missing spatial telemetry JSONL at {telem_path}"
        lines = [ln.strip() for ln in telem_path.read_text(encoding="utf-8").splitlines() if ln.strip()]
        assert len(lines) >= 1
        first = json.loads(lines[0])
        for key in ("x", "y", "z"):
            assert math.isfinite(float(first[key])), first
        assert isinstance(first.get("event"), str) and first["event"].strip(), first


@e2e_test(
    id="T1_P16_03",
    tier=1,
    features=("P16",),
    title="P16: .aether.meta ai_provenance round-trip validates UUID v4 and provenance metadata",
    requires=("has_host", "has_provenance_manifest"),
    milestone="M5",
)
def test_t1_p16_03_aether_meta_ai_provenance_roundtrip(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p16_03_") as iso:
        glb_path = write_minimal_glb(iso.path("ai_prop.glb"))
        meta_path = write_ai_provenance_fixture(
            iso.path("ai_prop.glb.aether.meta"),
            kind="mesh",
            origin="ai_assisted",
            provider="forge3d_local",
            human_authored_ratio=0.6,
        )
        ok_meta, errs_meta = validate_aether_meta(meta_path, require_uuid_v4=True, require_ai_provenance=True)
        assert ok_meta and not errs_meta, errs_meta
        meta_before = parse_aether_meta(meta_path)

        with HostProcess(ctx.binaries.aether_host, iso, request_timeout=ctx.timeout) as host:
            assert host.client is not None
            imp = host.client.call("native_import_asset", {"path": str(glb_path)})
            assert isinstance(imp, dict) and imp.get("ok") is not False, imp
        meta_after = parse_aether_meta(meta_path)
        assert meta_after["asset_id"] == meta_before["asset_id"]
        assert is_valid_uuid128(meta_after["asset_id"], require_v4=True)
        assert meta_after["ai_provenance"]["provider"] == "forge3d_local"


@e2e_test(
    id="T1_P16_04",
    tier=1,
    features=("P16",),
    title="P16: aether-cook generates valid Steam/USCO provenance_manifest.json",
    requires=("has_aether_cook", "has_provenance_manifest"),
    milestone="M5",
)
def test_t1_p16_04_aether_cook_provenance_manifest(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p16_04_") as iso:
        in_dir = iso.path("assets_in")
        in_dir.mkdir(parents=True, exist_ok=True)
        write_minimal_glb(in_dir / "hero_prop.glb")
        write_ai_provenance_fixture(
            in_dir / "hero_prop.glb.aether.meta",
            kind="mesh",
            origin="ai_assisted",
            provider="comfyui_local",
            human_authored_ratio=0.7,
        )
        cook = CookProcess(ctx.binaries.aether_cook, iso, timeout=max(ctx.timeout, 60.0))
        res = cook.run(["--input", str(in_dir), "--output", str(iso.cook_out), "--provenance"])
        assert res.returncode == 0, f"aether-cook failed: {res.stderr}\n{res.stdout}"
        manifest_path = iso.cook_out / "provenance_manifest.json"
        assert manifest_path.is_file(), f"Missing {manifest_path}"
        ok, errs = validate_provenance_manifest(manifest_path)
        assert ok, errs


@e2e_test(
    id="T1_P16_05",
    tier=1,
    features=("P16",),
    title="P16: Mixed human-authored vs AI-assisted assets classified accurately in provenance_manifest.json",
    requires=("has_aether_cook", "has_provenance_manifest"),
    milestone="M5",
)
def test_t1_p16_05_mixed_human_vs_ai_provenance_classification(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t1_p16_05_") as iso:
        in_dir = iso.path("mixed_assets")
        in_dir.mkdir(parents=True, exist_ok=True)
        write_minimal_glb(in_dir / "hand_crafted.glb")
        write_aether_meta(
            in_dir / "hand_crafted.glb.aether.meta",
            kind="mesh",
            ai_provenance=build_ai_provenance_dict(
                origin="human_only",
                provider="blender",
                model="none",
                human_authored_ratio=1.0,
                disclose_steam=False,
            ),
        )
        write_minimal_glb(in_dir / "ai_scatter.glb")
        write_ai_provenance_fixture(
            in_dir / "ai_scatter.glb.aether.meta",
            kind="mesh",
            origin="ai_generated",
            provider="forge3d_local",
            human_authored_ratio=0.1,
        )

        cook = CookProcess(ctx.binaries.aether_cook, iso, timeout=max(ctx.timeout, 60.0))
        res = cook.run(["--input", str(in_dir), "--output", str(iso.cook_out), "--provenance"])
        assert res.returncode == 0, f"aether-cook failed: {res.stderr}\n{res.stdout}"
        manifest_path = iso.cook_out / "provenance_manifest.json"
        ok, errs = validate_provenance_manifest(manifest_path)
        assert ok, errs
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        entries = manifest.get("assets") or manifest.get("entries") or manifest.get("items") or []
        assert len(entries) >= 2, manifest
        steam = manifest.get("steam_disclosure") or manifest.get("steam") or {}
        assert steam.get("uses_generative_ai") is True or steam.get("disclosure_required") is True, manifest


# ============================================================================
# P17: Completeness, E2E Suite & Reproducible Benchmarks (5 tests)
# ============================================================================


@e2e_test(
    id="T1_P17_01",
    tier=1,
    features=("P17",),
    title="P17: aether-bench preflight passes valid contract and independent left/right run receipts",
    requires=("has_bench",),
)
def test_t1_p17_01_aether_bench_preflight_valid_receipts(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_bench is not None
    groups = (
        ("workload", ("warmup_ticks", "measured_ticks", "frame_ids_sha256", "simulation_hz", "camera_path_sha256", "camera_projection_sha256", "scene_state_sha256")),
        ("assets", ("geometry_sha256", "transforms_sha256", "triangle_count", "texture_texels_sha256", "material_parameters_sha256", "texture_sampling_sha256", "lod_policy_sha256")),
        ("lighting", ("environment", "direct_lights", "ambient_lights", "sky_background")),
        ("color", ("working_primaries", "working_transfer", "output_primaries", "output_transfer", "reference_white_nits", "exposure")),
        ("targets", ("render_px", "output_px", "render_scale", "dynamic_resolution", "depth_format", "scene_color_format")),
        ("device", ("os_build", "adapter_id", "driver_version", "display_mode")),
        ("image", ("capture_ticks", "dimensions_px", "stage", "channels", "pixel_format", "alpha_mode", "orientation", "color_space")),
        ("presentation", ("mode", "entry", "exit", "compositor", "vsync", "refresh_hz", "limiter_hz", "buffer_count")),
        ("timing", ("domain", "begin", "end", "queue_coverage", "presentation_included", "unit", "frame_ids_sha256", "valid_ticks", "instrumentation_state")),
    )
    effects = (
        "direct_shadows", "environment_visibility", "ambient_occlusion", "diffuse_gi", "specular_ibl",
        "scene_reflections", "ray_tracing", "decals", "transparency", "subsurface_scattering",
        "volumetric_lighting", "fog", "anti_aliasing", "spatial_upscaling", "temporal_upscaling",
        "frame_generation", "exposure_adaptation", "tone_mapping", "color_grading", "bloom",
        "glare", "lens_flares", "motion_blur", "depth_of_field", "film_grain", "vignette",
        "chromatic_aberration", "distortion", "sharpening", "dithering",
    )
    roles = (
        ("state", ("workload", "assets", "lighting", "color", "targets", "device", "effects")),
        ("image", ("image",)),
        ("presentation", ("presentation",)),
        ("timing", ("timing",)),
    )
    ticks = [30, 31]
    frame_digest = _sha256_bytes(_canonical_json_bytes(ticks))
    off = {"enabled": False, "algorithm": "off", "parameters": {}}
    facts: dict[str, Any] = {}
    for grp, fields in groups:
        facts[grp] = {
            f: (_sha256_bytes(f.encode("utf-8")) if f.endswith("_sha256") else "e2e-val")
            for f in fields
        }
    facts["workload"].update({"warmup_ticks": 30, "measured_ticks": 2, "simulation_hz": 60, "frame_ids_sha256": frame_digest})
    facts["assets"]["triangle_count"] = 1
    facts["lighting"].update({"environment": dict(off), "direct_lights": [], "ambient_lights": [], "sky_background": {"mode": "solid", "linear_rgb": [0, 0, 0]}})
    facts["color"].update({"reference_white_nits": 100, "exposure": 1})
    facts["targets"].update({"render_px": [2, 2], "output_px": [2, 2], "dynamic_resolution": False})
    facts["image"].update({"capture_ticks": [30], "dimensions_px": [2, 2], "pixel_format": "rgba16f-le", "channels": ["R", "G", "B", "A"]})
    facts["presentation"].update({"vsync": False, "entry": "before-submit", "exit": "after-resolve"})
    facts["timing"].update({"unit": "ns", "frame_ids_sha256": frame_digest, "valid_ticks": 2, "queue_coverage": ["graphics"], "presentation_included": False})
    facts["effects"] = {name: dict(off) for name in effects}

    with ctx.new_isolated_env("t1_p17_01_") as iso:
        contract_path = iso.path("contract.json")
        contract_path.write_bytes(_canonical_json_bytes({"schema": "aether.render-match/1", "facts": facts}))

        def _write_run(run_name: str) -> Path:
            rdir = iso.path(run_name)
            rdir.mkdir(parents=True, exist_ok=True)
            build_sha = _sha256_bytes(run_name.encode("utf-8"))
            pres_frames = [{"tick": t, "entry": "before-submit", "exit": "after-resolve"} for t in ticks]
            time_frames = [{"tick": t, "start_ns": t, "end_ns": t + 1} for t in ticks]
            obs: dict[str, Any] = {}
            for role, r_groups in roles:
                if role == "state":
                    p_bytes = f"state-{run_name}".encode("utf-8")
                elif role == "image":
                    p_bytes = b"\x00" * 32
                elif role == "presentation":
                    p_bytes = _canonical_json_bytes({"schema": "aether.render-presentation/1", "run_id": run_name, "frames": pres_frames})
                else:
                    p_bytes = _canonical_json_bytes({"schema": "aether.render-timestamps/1", "run_id": run_name, "frames": time_frames})
                pname = f"{role}-payload"
                (rdir / pname).write_bytes(p_bytes)
                rec = {
                    "schema": "aether.render-observation/1",
                    "run_id": run_name,
                    "engine": run_name,
                    "build_sha256": build_sha,
                    "role": role,
                    "payload": {"path": pname, "sha256": _sha256_bytes(p_bytes)},
                    "facts": {g: facts[g] for g in r_groups},
                }
                rec_bytes = _canonical_json_bytes(rec)
                rec_name = f"{role}.json"
                (rdir / rec_name).write_bytes(rec_bytes)
                obs[role] = {"path": rec_name, "sha256": _sha256_bytes(rec_bytes)}
            run_obj = {
                "schema": "aether.render-run/1",
                "run_id": run_name,
                "engine": run_name,
                "build_sha256": build_sha,
                "observations": obs,
            }
            run_path = rdir / "run.json"
            run_path.write_bytes(_canonical_json_bytes(run_obj))
            return run_path

        left_run = _write_run("left_run")
        right_run = _write_run("right_run")
        proc = subprocess.run(
            [str(ctx.binaries.aether_bench), "preflight", str(contract_path), str(left_run), str(right_run)],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=ctx.timeout,
            check=False,
        )
        assert proc.returncode == 0, f"preflight failed: {proc.stderr}\n{proc.stdout}"
        out = json.loads(proc.stdout)
        assert out["eligible"] is True and out["errors"] == [], out


@e2e_test(
    id="T1_P17_02",
    tier=1,
    features=("P17",),
    title="P17: aether-bench compare computes SSIM/PSNR/RMSE on identical and perturbed PNGs",
    requires=("has_bench",),
)
def test_t1_p17_02_aether_bench_compare_identical_and_perturbed(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_bench is not None
    with ctx.new_isolated_env("t1_p17_02_") as iso:
        w, h = 24, 24
        row_ref = b"".join(bytes((int(x * 255 / (w - 1)), 120, 60, 255)) for x in range(w))
        ref_bytes = build_png_bytes(w, h, color_type=6, bit_depth=8, rows=[row_ref] * h)
        row_cand = b"".join(bytes((max(0, int(x * 200 / (w - 1))), 95, 45, 255)) for x in range(w))
        cand_bytes = build_png_bytes(w, h, color_type=6, bit_depth=8, rows=[row_cand] * h)

        ref_p = iso.path("ref.png")
        same_p = iso.path("same.png")
        pert_p = iso.path("pert.png")
        ref_p.write_bytes(ref_bytes)
        same_p.write_bytes(ref_bytes)
        pert_p.write_bytes(cand_bytes)

        p_same = subprocess.run(
            [str(ctx.binaries.aether_bench), "compare", str(ref_p), str(same_p)],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert p_same.returncode == 0, p_same.stderr
        r_same = json.loads(p_same.stdout)
        assert r_same["identical_pixels"] is True
        assert abs(float(r_same["display_luma_ssim"]) - 1.0) < 1e-9
        assert float(r_same["linear_display_rgb_rmse"]) == 0.0
        assert r_same["linear_display_rgb_psnr_db"] is None

        p_pert = subprocess.run(
            [str(ctx.binaries.aether_bench), "compare", str(ref_p), str(pert_p)],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert p_pert.returncode == 0, p_pert.stderr
        r_pert = json.loads(p_pert.stdout)
        assert r_pert["identical_pixels"] is False
        assert 0.0 < float(r_pert["display_luma_ssim"]) < 1.0
        assert float(r_pert["linear_display_rgb_rmse"]) > 0.0
        assert float(r_pert["linear_display_rgb_psnr_db"]) > 0.0


@e2e_test(
    id="T1_P17_03",
    tier=1,
    features=("P17",),
    title="P17: aether-bench fg-quality writes structured report JSON for capture fixture",
    requires=("has_bench",),
)
def test_t1_p17_03_aether_bench_fg_quality_report(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_bench is not None
    w, h = 32, 32
    cam_z, fg_z, bg_z = 5.0, 2.0, 0.0
    fg_depth = cam_z - fg_z
    hx, hy = 0.5, 0.5
    fov_deg = 60.0
    focal = h / (2.0 * math.tan(math.radians(fov_deg) * 0.5))

    def _render_rgba16f(fg_x: float, fg_y: float, tint_g: float) -> bytes:
        buf = bytearray()
        for y in range(h):
            ry = (h * 0.5 - y - 0.5) / focal
            for x in range(w):
                rx = (x + 0.5 - w * 0.5) / focal
                px = rx * fg_depth
                py = ry * fg_depth
                if abs(px - fg_x) < hx and abs(py - fg_y) < hy:
                    rgba = (1.0, 0.0, 0.0, 1.0)
                else:
                    rgba = (0.1, tint_g, 0.3, 1.0)
                for c in rgba:
                    buf.extend(_f32_to_f16_le(c))
        return bytes(buf)

    with ctx.new_isolated_env("t1_p17_03_") as iso:
        cap_dir = iso.path("fg_capture")
        pair_dir = cap_dir / "pair-02"
        pair_dir.mkdir(parents=True, exist_ok=True)
        capture_meta = {
            "render_extent": [w, h],
            "generated_extent": [w, h],
            "jitter_px": [0.0, 0.0],
            "fixture": {
                "camera_z": cam_z,
                "foreground_z": fg_z,
                "background_z": bg_z,
                "foreground_half_extents": [hx, hy],
                "vertical_fov_deg": fov_deg,
            },
            "pairs": [
                {
                    "end_tick": 2,
                    "previous": {"camera_xy": [0.0, 0.0], "foreground_xy": [-0.4, 0.0]},
                    "midpoint": {"camera_xy": [0.0, 0.0], "foreground_xy": [0.0, 0.0]},
                    "current": {"camera_xy": [0.0, 0.0], "foreground_xy": [0.4, 0.0]},
                }
            ],
        }
        (cap_dir / "capture.json").write_text(json.dumps(capture_meta, indent=2), encoding="utf-8")
        (pair_dir / "previous.rgba16f").write_bytes(_render_rgba16f(-0.4, 0.0, 0.2))
        (pair_dir / "current.rgba16f").write_bytes(_render_rgba16f(0.4, 0.0, 0.25))
        (pair_dir / "midpoint.rgba16f").write_bytes(_render_rgba16f(0.0, 0.0, 0.2))
        (pair_dir / "generated.rgba16f").write_bytes(_render_rgba16f(0.0, 0.0, 0.22))

        report_path = iso.path("fg_report.json")
        proc = subprocess.run(
            [str(ctx.binaries.aether_bench), "fg-quality", str(cap_dir), str(report_path)],
            cwd=str(iso.work),
            env=iso.build_env(),
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert proc.returncode == 0, f"fg-quality failed: {proc.stderr}\n{proc.stdout}"
        assert report_path.is_file()
        rep = json.loads(report_path.read_text(encoding="utf-8"))
        assert "aggregate" in rep and len(rep.get("pairs", [])) == 1, rep
        for region in ("all", "moving_foreground", "static_visible_background", "disoccluded_background"):
            assert region in rep["aggregate"], rep["aggregate"]
            assert float(rep["aggregate"][region]["fsr"]["linear_rgb_rmse"]) >= 0.0, rep["aggregate"]


@e2e_test(
    id="T1_P17_04",
    tier=1,
    features=("P17",),
    title="P17: .github/workflows/agent-benches.yml and package.json benchmark scripts are valid and wired",
)
def test_t1_p17_04_ci_workflow_and_package_bench_scripts(ctx: E2EContext) -> None:
    wf_path = ctx.engine_root / ".github" / "workflows" / "agent-benches.yml"
    pkg_path = ctx.engine_root / "package.json"
    assert wf_path.is_file(), f"Missing workflow: {wf_path}"
    assert pkg_path.is_file(), f"Missing package.json: {pkg_path}"

    wf_text = wf_path.read_text(encoding="utf-8")
    for job_name in ("js-benches:", "native-tool-runtime:", "density-fps-lavapipe:"):
        assert job_name in wf_text, f"Missing CI bench job '{job_name}' in agent-benches.yml"

    pkg = json.loads(pkg_path.read_text(encoding="utf-8"))
    scripts = pkg.get("scripts", {})
    bench_keys = [k for k in scripts if k.startswith("bench:")]
    assert len(bench_keys) >= 15, f"Expected >= 15 bench:* scripts, got {len(bench_keys)}"
    for key in ("bench:agent", "bench:verify", "bench:ecs-compose", "bench:density", "bench:navmesh"):
        assert key in scripts, f"Missing required package.json script '{key}'"

    # Verify every single-file `node [flags] scripts/...` referenced by bench:* scripts exists on disk
    for key in bench_keys:
        cmd = str(scripts[key])
        m = re.search(r"scripts/[A-Za-z0-9_./-]+\.m?js", cmd)
        if m:
            script_file = ctx.engine_root / m.group(0)
            assert script_file.is_file(), f"{key} references missing script: {script_file}"


@e2e_test(
    id="T1_P17_05",
    tier=1,
    features=("P17",),
    title="P17: New Phase 1-3 subsystem benchmarks exist and emit structured metrics",
    milestone="M5",
)
def test_t1_p17_05_new_subsystem_benchmarks_produce_metrics(ctx: E2EContext) -> None:
    pkg = json.loads((ctx.engine_root / "package.json").read_text(encoding="utf-8"))
    scripts = pkg.get("scripts", {})
    benches_dirs = [
        *(ctx.engine_root / "crates" / c / "benches" for c in ("aether-core", "aether-render", "aether-agent", "aether-host")),
    ]
    bench_stems = {p.stem.lower() for d in benches_dirs if d.is_dir() for p in d.glob("*.rs")}
    script_keys = {k.lower() for k in scripts if k.startswith("bench:")}

    expected_groups = {
        "asset_cook": ("cook", "asset_cook"),
        "audio_hot_reload": ("audio", "hot_reload", "hot-reload"),
        "ws_viewport": ("ws_viewport", "viewport_ws", "websocket"),
        "rerecast_parry3d": ("rerecast", "polyanya", "parry3d"),
    }
    missing_groups = [
        grp
        for grp, tokens in expected_groups.items()
        if not any(any(tok in s for tok in tokens) for s in (bench_stems | script_keys))
    ]
    if missing_groups:
        raise SkipPendingImpl(f"M5 pending: new subsystem benchmark targets not yet added: {missing_groups}")

    assert ctx.binaries.node is not None
    # Execute any Node-based new subsystem benchmark scripts cleanly in isolated env
    with ctx.new_isolated_env("t1_p17_05_") as iso:
        ran_any = False
        for key in sorted(script_keys):
            if any(tok in key for tokens in expected_groups.values() for tok in tokens):
                cmd = str(scripts[key])
                m = re.search(r"scripts/[A-Za-z0-9_./-]+\.m?js", cmd)
                if m:
                    ran_any = True
                    proc = subprocess.run(
                        [str(ctx.binaries.node), str(ctx.engine_root / m.group(0))],
                        cwd=str(ctx.engine_root),
                        env=iso.build_env(),
                        capture_output=True,
                        text=True,
                        timeout=max(ctx.timeout, 60.0),
                        check=False,
                    )
                    assert proc.returncode == 0, f"{key} failed: {proc.stderr}\n{proc.stdout}"
                    assert proc.stdout.strip(), f"{key} produced empty stdout"
        if not ran_any:
            assert len(bench_stems) > 0
