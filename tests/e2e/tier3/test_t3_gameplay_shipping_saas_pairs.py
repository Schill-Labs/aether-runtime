"""Tier 3 pairwise cross-feature E2E tests: Gameplay, Shipping & SaaS pairs (T3-19..T3-26)."""

from __future__ import annotations

import json
import sys
import time
import urllib.parse
from pathlib import Path
from typing import Any

E2E_ROOT = Path(__file__).resolve().parent.parent
if str(E2E_ROOT) not in sys.path:
    sys.path.insert(0, str(E2E_ROOT))

from lib.clients import (  # noqa: E402
    HostProcess,
    PlayerProcess,
    SaasProcess,
    StudioProcess,
    pick_free_port,
)
from lib.inspectors import (  # noqa: E402
    inspect_pe_imports,
    is_encrypted_apak,
    parse_apak_v1,
    parse_license_token,
    scan_binary_for_secret,
    verify_apak_v1_checksums,
)
from lib.registry import E2EContext, SkipPendingImpl, e2e_test  # noqa: E402


def _encrypted_cook_args(
    client: Any,
    output_dir: Path,
    key_hex: str,
    *,
    texture_dim: int = 32,
) -> dict[str, Any]:
    """Build native_cook_and_package args aligned with the live tool inputSchema."""
    args: dict[str, Any] = {
        "output_dir": str(output_dir),
        "target": "windows",
        "texture_dim": texture_dim,
    }
    tools_doc = client.tools_json()
    props: dict[str, Any] = {}
    for tool in tools_doc.get("tools", []):
        if isinstance(tool, dict) and tool.get("name") == "native_cook_and_package":
            schema = tool.get("inputSchema")
            if isinstance(schema, dict) and isinstance(schema.get("properties"), dict):
                props = schema["properties"]
            break

    matched = False
    if "encrypt" in props:
        args["encrypt"] = True
        matched = True
    if "title_key" in props:
        args["title_key"] = key_hex
        matched = True
    if "key_hex" in props:
        args["key_hex"] = key_hex
        matched = True
    if "encryption_key" in props:
        args["encryption_key"] = key_hex
        matched = True
    if not matched:
        args["title_key"] = key_hex
    return args


@e2e_test(
    "T3-19",
    tier=3,
    features=["F15", "F18"],
    title="Swept-capsule character controller / BVH physics / PIE + 3D Recast NavMesh & dynamic carving",
    requires=("has_host",),
    milestone="M1/M3/M4",
)
def test_t3_19_character_physics_and_navmesh(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_19_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            phys = host.client.call("native_physics_advanced", {"steps": 3, "dt": 0.016})
            assert phys.get("ok") is True and int(phys.get("steps", 0)) == 3, phys

            ray = host.client.call(
                "native_raycast",
                {"origin": [0.0, 2.0, 0.0], "direction": [0.0, -1.0, 0.0], "max_dist": 10.0},
            )
            assert isinstance(ray, dict), ray

            char_ai = host.client.call(
                "native_character_ai",
                {"dt": 0.016, "desired_move": [1.0, 0.0, 0.0], "speed": 4.0},
            )
            assert char_ai.get("ok") is True and char_ai.get("controller_moved", [0.0])[0] > 0.0, char_ai
            assert char_ai.get("bt_status") is not None, char_ai

            human_ai = host.client.call("native_human_ai_step", {"steps": 2, "dt_s": 0.016})
            assert human_ai.get("ok") is True and len(human_ai.get("agents", [])) >= 1, human_ai

            surv = host.client.call(
                "native_survival_step",
                {"steps": 2, "dt_s": 0.016, "weather_preset": "clear"},
            )
            assert surv.get("ok") is True, surv

            if not ctx.caps.has_playtest_critic:
                raise SkipPendingImpl(
                    "M1/M3/M4 F15+F18 3D Recast NavMesh carving + swept-capsule PIE critic pending"
                )

            critic = host.client.call("playtest_critic", {})
            assert isinstance(critic, dict) and critic.get("ok") is not False, critic


@e2e_test(
    "T3-20",
    tier=3,
    features=["F15", "F19"],
    title="Playable PIE / character controller + live HRTF spatial audio (acoustics.rs) & declarative HUD UI",
    requires=("has_host",),
    milestone="M1/M4",
)
def test_t3_20_pie_and_spatial_audio_hud(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_20_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            phys = host.client.call("native_physics_step", {"steps": 3, "dt": 0.016})
            assert isinstance(phys, dict), phys

            ac = host.client.call(
                "native_audio_acoustics",
                {"distance": 5.0, "occlusion": 0.6, "pan": -0.3, "samples": 256},
            )
            assert ac.get("ok") is True and float(ac.get("adpcm_compression_ratio", 0.0)) > 1.0, ac

            mix = host.client.call(
                "native_audio_mix",
                {"frames": 128, "listener_pos": [0.0, 1.0, 0.0], "source_pos": [4.0, 1.0, 2.0]},
            )
            assert int(mix.get("sample_rate", 0)) == 48000 and int(mix.get("wav_bytes", 0)) > 44, mix

            hud = host.client.call(
                "native_ui_hud",
                {"locale": "en-US", "font_scale": 1.1, "move_focus": "down"},
            )
            assert hud.get("ok") is True and int(hud.get("quad_count", 0)) >= 1, hud

            if not ctx.caps.has_studio:
                raise SkipPendingImpl("M1/M4 F15+F19 live WASAPI/HRTF spatial audio + PIE HUD editor pending")

            intro = host.client.introspect()
            intro_blob = json.dumps(intro).lower()
            assert any(tok in intro_blob for tok in ("audio", "hrtf", "acoustics", "wasapi")), (
                f"Expected spatial audio/HRTF telemetry in introspect(): {intro}"
            )
            ac_strict = host.client.call(
                "native_audio_acoustics",
                {"distance": 5.0, "occlusion": 0.6, "pan": -0.3, "samples": 256},
            )
            assert int(ac_strict.get("stereo_samples", 0)) == 512, ac_strict
            assert int(ac_strict.get("reverb_zones", 0)) >= 1, ac_strict
            mix_strict = host.client.call(
                "native_audio_mix",
                {"frames": 256, "listener_pos": [0.0, 1.6, 0.0], "source_pos": [4.0, 1.6, 2.0]},
            )
            assert int(mix_strict.get("wav_bytes", 0)) > 44, mix_strict

        with StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=["--headless-ui-test", "--pie-smoke", "--audio-hrtf-check"],
            timeout=ctx.timeout,
        ) as studio:
            rc, out, err = studio.wait(timeout=ctx.timeout)
            assert rc == 0, f"aether-studio.exe --pie-smoke --audio-hrtf-check failed ({rc}):\n{out}\n{err}"


@e2e_test(
    "T3-21",
    tier=3,
    features=["F15", "F22"],
    title="Playable PIE / BVH physics + real UDP/QUIC multiplayer prediction, lag-comp & dedicated server",
    requires=("has_host",),
    milestone="M1/M4",
)
def test_t3_21_physics_pie_and_multiplayer_netcode(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_21_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            phys = host.client.call("native_physics_step", {"steps": 4, "dt": 0.016})
            assert isinstance(phys, dict), phys

            net = host.client.call(
                "native_netcode_sim",
                {"ticks": 8, "move_x": 1.5, "move_z": 0.5, "interest_radius": 25.0},
            )
            assert net.get("ok") is True and int(net.get("current_tick", 0)) == 8, net
            assert int(net.get("replayed_inputs", 0)) >= 1, net
            assert len(net.get("relevant_entities", [])) >= 1, net
            assert float(net.get("local_pos", [0.0])[0]) > 0.0, net

        if not ctx.caps.has_player:
            raise SkipPendingImpl("M1/M4 F15+F22 UDP/QUIC dedicated server (--dedicated-server) pending")

        ded_port = pick_free_port()
        with PlayerProcess(
            ctx.binaries.aether_player,
            iso,
            args=["--dedicated-server", f"127.0.0.1:{ded_port}", "--smoke-frames", "5"],
            timeout=ctx.timeout,
        ) as ded:
            rc, out, err = ded.wait(timeout=ctx.timeout)
            assert rc == 0, f"Dedicated server exited {rc}:\n{out}\n{err}"


@e2e_test(
    "T3-22",
    tier=3,
    features=["F16", "F17"],
    title="AAA animation runtime (IK/FACS/state machine) + bidirectional Blueprints <-> Code (<100ms hot-reload)",
    requires=("has_host",),
    milestone="M1/M4",
)
def test_t3_22_animation_and_blueprint_hot_reload(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_22_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            anim = host.client.call("native_anim_editor", {"action": "inspect"})
            assert int(anim.get("bone_count", 0)) >= 20, anim

            ik = host.client.call(
                "native_solve_ik_and_motion",
                {"root": [0, 0, 0], "target": [0.3, 0.4, 0.2], "pole": [0, 1, 0], "upper_len": 0.5, "lower_len": 0.5},
            )
            assert isinstance(ik, dict) and ik, ik

            bp = host.client.call("native_blueprint_graph", {"action": "inspect"})
            assert bp.get("ok") is True and int(bp.get("node_count", 0)) >= 1, bp

            t0 = time.perf_counter()
            hr = host.client.call("native_blueprint_graph", {"action": "hot_reload_and_tick", "dt": 0.016})
            elapsed_ms = (time.perf_counter() - t0) * 1000.0
            assert hr.get("ok") is True and hr.get("hot_reloaded") is True, hr
            assert int(hr.get("executed_nodes", 0)) >= 1, hr
            assert elapsed_ms < 500.0, f"Hot-reload RPC exceeded 500ms: {elapsed_ms:.1f}ms"

            intro = host.client.introspect()
            blob = json.dumps(intro).lower()
            if not (ctx.caps.has_studio or "wasm" in blob or "logic_graph" in blob):
                raise SkipPendingImpl("M1/M4 F16+F17 bidirectional LogicGraph <-> code AST <100ms hot-reload pending")

            assert elapsed_ms < 100.0, f"Strict hot-reload latency must be <100ms, got {elapsed_ms:.2f}ms"


@e2e_test(
    "T3-23",
    tier=3,
    features=["F17", "F19"],
    title="Bidirectional Blueprints <-> Code (<100ms hot-reload) + declarative HUD/Inventory/Dialogue UI",
    requires=("has_host",),
    milestone="M1/M4",
)
def test_t3_23_blueprint_hot_reload_and_declarative_hud(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_23_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            added_node = host.client.call("native_blueprint_graph", {"action": "add_node", "kind": "Branch"})
            assert added_node.get("ok") is True, added_node

            t0 = time.perf_counter()
            hr = host.client.call("native_blueprint_graph", {"action": "hot_reload_and_tick", "dt": 0.016})
            elapsed_ms = (time.perf_counter() - t0) * 1000.0
            assert hr.get("ok") is True and hr.get("hot_reloaded") is True, hr

            hud = host.client.call(
                "native_ui_hud",
                {"add_node": {"id": "hp_bar", "kind": "bar", "value": 0.75}, "colorblind_mode": "deuteranopia"},
            )
            assert hud.get("ok") is True and int(hud.get("quad_count", 0)) >= 1, hud
            assert str(hud.get("colorblind_mode", "")).lower() == "deuteranopia", hud

            if not ctx.caps.has_studio:
                raise SkipPendingImpl("M1/M4 F17+F19 script-driven declarative HUD/UI editor hot-reload pending")

            assert elapsed_ms < 100.0, f"Strict hot-reload latency must be <100ms, got {elapsed_ms:.2f}ms"


@e2e_test(
    "T3-24",
    tier=3,
    features=["F18", "F22"],
    title="3D NavMesh / AI perception + dedicated server / live OpenXR stereo VR session",
    requires=("has_host",),
    milestone="M2/M4",
)
def test_t3_24_navmesh_ai_and_openxr_vr_net(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_24_") as iso:
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            char_ai = host.client.call(
                "native_character_ai",
                {"dt": 0.016, "desired_move": [0.5, 0.0, 0.8], "speed": 3.0},
            )
            assert char_ai.get("ok") is True and int(char_ai.get("perceived_targets", 0)) >= 1, char_ai

            vr_cfg = host.client.call(
                "native_vr_configure",
                {"preset": "pcvr_ultra", "foveated_rendering": True},
            )
            assert vr_cfg.get("ok") is True and vr_cfg.get("foveated_rendering") is True, vr_cfg

            vr_step = host.client.call(
                "native_vr_step",
                {"dt_s": 0.016, "head_pos": [0.0, 1.65, 0.0]},
            )
            assert vr_step.get("ok") is True and int(vr_step.get("hand_joints", 0)) == 26, vr_step

            vr_png = iso.work / "t3_24_sbs.png"
            vr_ren = host.client.call(
                "native_vr_render_stereo",
                {"mode": "sbs", "path": str(vr_png), "show_fovea_ring": True},
            )
            assert vr_ren.get("ok") is True and vr_png.is_file(), vr_ren
            assert float(vr_ren.get("stereo_mean_abs_diff", 0.0)) > 0.0, vr_ren

        if not ctx.caps.has_player:
            raise SkipPendingImpl("M2/M4 F18+F22 live OpenXR FFI (openxr_loader.rs) + dedicated server pending")

        ded_port = pick_free_port()
        with PlayerProcess(
            ctx.binaries.aether_player,
            iso,
            args=["--dedicated-server", f"127.0.0.1:{ded_port}", "--smoke-frames", "5"],
            timeout=ctx.timeout,
        ) as ded:
            rc, out, err = ded.wait(timeout=ctx.timeout)
            assert rc == 0, f"Dedicated server exited {rc}:\n{out}\n{err}"


@e2e_test(
    "T3-25",
    tier=3,
    features=["F7", "F21"],
    title="Bindless VTex UDIM/BC6H/BC7 cooked assets + encrypted .apak + aether-player.exe boot",
    requires=("has_host",),
    milestone="M2/M4",
)
def test_t3_25_vtex_bc7_cooked_encrypted_apak_player(ctx: E2EContext) -> None:
    with ctx.new_isolated_env("t3_25_") as iso:
        cook_dir = iso.cook_out / "t3_25_vtex_pak"
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            cook_res = host.client.call(
                "native_cook_and_package",
                {"output_dir": str(cook_dir), "target": "windows", "texture_dim": 128},
            )
            assert cook_res.get("ok") is True, cook_res

            apak_path = cook_dir / "game.apak"
            assert apak_path.is_file()
            bundle = parse_apak_v1(apak_path)
            assert any(e.name.lower().endswith(".bc7") for e in bundle.entries), [
                e.name for e in bundle.entries
            ]
            ok, errs = verify_apak_v1_checksums(apak_path)
            assert ok and not errs, errs

            if not (ctx.caps.has_encrypted_apak and ctx.caps.has_player):
                raise SkipPendingImpl("M2/M4 F7+F21 encrypted .apak (BC6H/BC7 VTex) + aether-player.exe pending")

            key_hex = "fedcba9876543210" * 4
            enc_dir = iso.cook_out / "t3_25_enc"
            enc_cook = host.client.call(
                "native_cook_and_package",
                _encrypted_cook_args(host.client, enc_dir, key_hex, texture_dim=128),
            )
            assert enc_cook.get("ok") is True, enc_cook
            enc_apak = enc_dir / "game.apak"
            assert enc_apak.is_file() and is_encrypted_apak(enc_apak) is True

        with PlayerProcess(
            ctx.binaries.aether_player,
            iso,
            args=["--pak", str(enc_apak), "--key-hex", key_hex, "--smoke-frames", "5"],
            timeout=ctx.timeout,
        ) as player:
            rc, out, err = player.wait(timeout=ctx.timeout)
            assert rc == 0, f"aether-player.exe exited {rc}:\n{out}\n{err}"


@e2e_test(
    "T3-26",
    tier=3,
    features=["F21", "F23"],
    title="Encrypted .apak + aether-player.exe + Ed25519 aeth_lic_v2 gating & private-key absence audit",
    requires=("has_host", "has_saas"),
    milestone="M4/M6",
)
def test_t3_26_encrypted_apak_player_and_ed25519_license_audit(ctx: E2EContext) -> None:
    assert ctx.binaries.aether_host is not None
    with ctx.new_isolated_env("t3_26_") as iso:
        with SaasProcess(ctx.binaries.node, ctx.binaries.saas_server, iso) as saas:
            assert saas.client is not None
            st_co, co = saas.client.checkout(tier="indie_pro", email="pro@aether.local")
            assert st_co == 200 and co.get("tier") == "indie_pro", co
            api_key = urllib.parse.parse_qs(urllib.parse.urlparse(co["url"]).query)["key"][0]

            st_lease, lease = saas.client.license_lease(api_key=api_key, tier="indie_pro", ttl_days=14)
            assert st_lease == 200 and lease.get("ok") is True, lease
            token = lease["token"]
            parsed = parse_license_token(token)
            assert parsed.payload.get("tier") == "indie_pro", parsed

        pe_host = inspect_pe_imports(ctx.binaries.aether_host)
        assert pe_host.is_pe32_plus is True and "kernel32.dll" in pe_host.dlls
        host_priv_hits = scan_binary_for_secret(
            ctx.binaries.aether_host,
            ["AETHER_LICENSE_PRIVATE_KEY", "BEGIN PRIVATE KEY", "BEGIN EC PRIVATE KEY"],
        )
        assert not host_priv_hits, host_priv_hits

        cook_dir = iso.cook_out / "t3_26_pak"
        with HostProcess(ctx.binaries.aether_host, iso) as host:
            assert host.client is not None
            cook_res = host.client.call(
                "native_cook_and_package",
                {"output_dir": str(cook_dir), "target": "windows", "texture_dim": 32},
            )
            assert cook_res.get("ok") is True, cook_res
            apak_path = cook_dir / "game.apak"
            ok, errs = verify_apak_v1_checksums(apak_path)
            assert ok and not errs, errs

            tampered = iso.work / "tampered.apak"
            raw = bytearray(apak_path.read_bytes())
            raw[20] ^= 0xFF
            tampered.write_bytes(bytes(raw))
            bad_ok, bad_errs = verify_apak_v1_checksums(tampered)
            assert not bad_ok and bad_errs

            if not (ctx.caps.has_lic_v2 and ctx.caps.has_encrypted_apak and ctx.caps.has_player):
                raise SkipPendingImpl(
                    "M4/M6 F21+F23 Ed25519 aeth_lic_v2 + encrypted .apak + aether-player.exe pending"
                )

            assert parsed.version == 2, f"Expected Ed25519 v2 license token, got v{parsed.version}"
            key_hex = "a1b2c3d4e5f60718" * 4
            enc_dir = iso.cook_out / "t3_26_enc"
            enc_cook = host.client.call(
                "native_cook_and_package",
                _encrypted_cook_args(host.client, enc_dir, key_hex, texture_dim=32),
            )
            assert enc_cook.get("ok") is True, enc_cook
            enc_apak = enc_dir / "game.apak"
            assert is_encrypted_apak(enc_apak) is True

        assert ctx.binaries.aether_player is not None
        player_hits = scan_binary_for_secret(
            ctx.binaries.aether_player,
            ["aether-dev-signing-secret-change-in-prod", "AETHER_LICENSE_PRIVATE_KEY", "BEGIN PRIVATE KEY"],
        )
        assert not player_hits, f"Secret leaked in aether-player.exe: {player_hits}"

        with PlayerProcess(
            ctx.binaries.aether_player,
            iso,
            args=["--pak", str(enc_apak), "--key-hex", key_hex, "--smoke-frames", "5"],
            timeout=ctx.timeout,
        ) as good_player:
            rc_ok, out_ok, err_ok = good_player.wait(timeout=ctx.timeout)
            assert rc_ok == 0, f"aether-player.exe failed with valid key:\n{out_ok}\n{err_ok}"

        bad_key_hex = "0000000000000000" * 4
        with PlayerProcess(
            ctx.binaries.aether_player,
            iso,
            args=["--pak", str(enc_apak), "--key-hex", bad_key_hex, "--smoke-frames", "5"],
            timeout=ctx.timeout,
        ) as bad_player:
            rc_bad, _, _ = bad_player.wait(timeout=ctx.timeout)
            assert rc_bad != 0, "aether-player.exe must fail when given wrong .apak key"
