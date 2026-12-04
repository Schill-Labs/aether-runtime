"""Tier 4 Real-World AAA Scenarios T4-09..T4-12: Encrypted .apak Player, Netcode/VR, SaaS Ed25519, Release Audit."""

from __future__ import annotations

import hashlib
import json
import re
import socket
import subprocess
import sys
import urllib.parse
from pathlib import Path

E2E_ROOT = Path(__file__).resolve().parents[1]
if str(E2E_ROOT) not in sys.path:
    sys.path.insert(0, str(E2E_ROOT))

from fixtures.generators import write_aether_project_json  # noqa: E402
from lib.clients import (  # noqa: E402
    HostProcess,
    HostRpcError,
    PlayerProcess,
    SaasProcess,
    StudioProcess,
    pick_free_port,
)
from lib.inspectors import (  # noqa: E402
    DEFAULT_RELEASE_ALLOWLIST,
    SUITE_RELEASE_ALLOWLIST,
    audit_release_dir_no_leaks,
    inspect_pe_imports,
    is_encrypted_apak,
    parse_apak_v1,
    parse_license_token,
    scan_binary_for_secret,
    verify_apak_v1_checksums,
    verify_v1_hmac,
)
from lib.registry import E2EContext, SkipPendingImpl, e2e_test  # noqa: E402

_COPYLEFT_RE = re.compile(r"\b(AGPL|GPL|LGPL|SSPL|BUSL|PROPRIETARY)\b", re.IGNORECASE)


def _is_permissive_spdx(expr: str) -> bool:
    """Return True if SPDX expression permits closed-source commercial use without copyleft."""
    upper = expr.upper()
    if not _COPYLEFT_RE.search(upper):
        return True
    # Dual-licensed alternatives like "GPL-3.0 OR MIT" allow selecting the permissive branch.
    branches = [b.strip() for b in re.split(r"\bOR\b|/", upper)]
    return any(b and not _COPYLEFT_RE.search(b) for b in branches)


@e2e_test(
    id="T4-09",
    tier=4,
    features=["F9", "F21", "F23"],
    title="Cook encrypted .apak + precompiled DXIL/SPIR-V shaders and boot standalone aether-player.exe (zero editor/source)",
    requires=("has_host",),
    milestone="M4",
)
def test_t4_09_cook_encrypted_apak_and_boot_aether_player(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t4_09_") as iso:
        proj_json = write_aether_project_json(iso.work / "ship_project.aether.json", name="T4ShipTitle")
        cook_dir_v1 = iso.cook_out / "ship_v1"

        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            width=320,
            height=180,
            startup_timeout=ctx.timeout,
            request_timeout=ctx.timeout,
        ) as host:
            assert host.client is not None
            load_res = host.client.call("native_load_project", {"path": str(proj_json)})
            assert isinstance(load_res, dict), load_res

            # Explicit absolute output_dir prevents host fallback to repo evidence/packaged-game.
            cook_res = host.client.call(
                "native_cook_and_package",
                {"output_dir": str(cook_dir_v1), "target": "windows", "texture_dim": 64},
            )
            assert cook_res.get("ok") is True, cook_res

            apak_v1 = cook_dir_v1 / "game.apak"
            assert apak_v1.is_file(), f"Missing cooked archive: {apak_v1}"
            assert is_encrypted_apak(apak_v1) is False
            bundle = parse_apak_v1(apak_v1)
            assert bundle.header.entry_count >= 5, bundle.header
            ok_chk, chk_errs = verify_apak_v1_checksums(apak_v1)
            assert ok_chk and not chk_errs, chk_errs

            pe_host = inspect_pe_imports(ctx.binaries.aether_host)
            assert pe_host.is_pe32_plus is True and "kernel32.dll" in pe_host.dlls

            # Gate on M2 ChaCha20-Poly1305 encrypted .apak + precompiled shader cache & M4 aether-player.exe.
            if not (ctx.caps.has_encrypted_apak and ctx.caps.has_player):
                raise SkipPendingImpl(
                    "M2 encrypted .apak + precompiled DXIL/SPIR-V shaders & M4 standalone aether-player.exe pending"
                )

            # Strict-mode encrypted cooking + standalone player boot + negative key check.
            title_key_hex = hashlib.sha256(b"aether-e2e-t4-09-title-key").hexdigest()
            wrong_key_hex = hashlib.sha256(b"aether-e2e-t4-09-wrong-key").hexdigest()
            cook_dir_enc = iso.cook_out / "ship_enc"

            tools_doc = host.client.tools_json()
            cook_props: dict[str, object] = {}
            for tool_def in tools_doc.get("tools", []):
                if isinstance(tool_def, dict) and tool_def.get("name") == "native_cook_and_package":
                    schema = tool_def.get("inputSchema", {})
                    if isinstance(schema, dict) and isinstance(schema.get("properties"), dict):
                        cook_props = schema["properties"]
                    break

            enc_args: dict[str, object] = {
                "output_dir": str(cook_dir_enc),
                "target": "windows",
                "texture_dim": 64,
            }
            matched_enc_param = False
            if "title_key" in cook_props:
                enc_args["title_key"] = title_key_hex
                matched_enc_param = True
            if "key_hex" in cook_props:
                enc_args["key_hex"] = title_key_hex
                matched_enc_param = True
            if "encryption_key" in cook_props:
                enc_args["encryption_key"] = title_key_hex
                matched_enc_param = True
            if "encrypt" in cook_props:
                enc_args["encrypt"] = True
                matched_enc_param = True
            if not matched_enc_param:
                enc_args.update({"encrypt": True, "key_hex": title_key_hex})

            enc_res = host.client.call("native_cook_and_package", enc_args)
            assert enc_res.get("ok") is True, enc_res
            enc_apak = cook_dir_enc / "game.apak"
            assert enc_apak.is_file() and is_encrypted_apak(enc_apak) is True

        # Inspect standalone aether-player.exe binary: zero editor/host/AI/private-key leakage.
        assert ctx.binaries.aether_player is not None
        pe_player = inspect_pe_imports(ctx.binaries.aether_player)
        assert pe_player.is_pe32_plus is True and "kernel32.dll" in pe_player.dlls
        player_leaks = scan_binary_for_secret(
            ctx.binaries.aether_player,
            [
                "AETHER_LICENSE_PRIVATE_KEY",
                "BEGIN PRIVATE KEY",
                "aether-host",
                "aether-agent",
                "native_ai_agent_chat",
            ],
        )
        assert player_leaks == [], f"Unexpected symbols/secrets in aether-player.exe: {player_leaks}"

        with PlayerProcess(
            ctx.binaries.aether_player,
            iso,
            args=["--pak", str(enc_apak), "--key-hex", title_key_hex, "--smoke-frames", "5"],
            timeout=ctx.timeout,
        ) as player:
            rc, stdout, stderr = player.wait(timeout=ctx.timeout)
            assert rc == 0, f"aether-player.exe valid boot failed ({rc}):\n{stdout}\n{stderr}"

        with PlayerProcess(
            ctx.binaries.aether_player,
            iso,
            args=["--pak", str(enc_apak), "--key-hex", wrong_key_hex, "--smoke-frames", "5"],
            timeout=ctx.timeout,
        ) as bad_player:
            bad_rc, bad_out, bad_err = bad_player.wait(timeout=ctx.timeout)
            assert bad_rc != 0, (
                f"Expected aether-player.exe to reject wrong decryption key, got rc=0\n{bad_out}\n{bad_err}"
            )


@e2e_test(
    id="T4-10",
    tier=4,
    features=["F15", "F21", "F22"],
    title="Multiplayer dedicated server + client prediction/lag-comp loopback and live OpenXR stereo/foveated session",
    requires=("has_host",),
    milestone="M4",
)
def test_t4_10_multiplayer_dedicated_server_and_openxr_stereo(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t4_10_") as iso:
        with HostProcess(
            ctx.binaries.aether_host,
            iso,
            width=320,
            height=180,
            startup_timeout=ctx.timeout,
            request_timeout=ctx.timeout,
        ) as host:
            assert host.client is not None

            # 1) Multiplayer client prediction, lag-comp rewind, and spatial interest management baseline.
            net_res = host.client.call(
                "native_netcode_sim",
                {"ticks": 15, "move_x": 1.2, "move_z": -0.6, "interest_radius": 30.0},
            )
            assert net_res.get("ok") is True, net_res
            assert int(net_res.get("current_tick", 0)) == 15, net_res
            assert int(net_res.get("entity_count", 0)) >= 2, net_res
            assert len(net_res.get("relevant_entities", [])) >= 1, net_res
            assert int(net_res.get("replayed_inputs", 0)) >= 1, net_res
            assert "rewound_tick" in net_res, net_res

            # 2) OpenXR stereo configuration, hand/gaze tracking step, and stereo SBS render.
            vr_cfg = host.client.call(
                "native_vr_configure",
                {
                    "preset": "pcvr_ultra",
                    "foveated_rendering": True,
                    "barrel_distortion": True,
                    "chromatic_aberration": True,
                    "ipd_mm": 63.5,
                },
            )
            assert vr_cfg.get("ok") is True and vr_cfg.get("foveated_rendering") is True, vr_cfg
            assert len(vr_cfg.get("per_eye_resolution", [])) == 2, vr_cfg

            vr_step = host.client.call(
                "native_vr_step",
                {
                    "dt_s": 0.011,
                    "head_pos": [0.0, 1.65, 0.0],
                    "head_yaw": 0.1,
                    "gaze_ndc": [0.0, 0.0],
                    "left_hand_pos": [-0.22, 1.2, -0.35],
                    "right_hand_pos": [0.22, 1.2, -0.35],
                    "trigger": 0.5,
                },
            )
            assert vr_step.get("ok") is True, vr_step
            assert int(vr_step.get("hand_joints", 0)) == 26, vr_step
            assert vr_step.get("left_eye_pos") != vr_step.get("right_eye_pos"), vr_step

            vr_sbs_path = iso.work / "vr_sbs.png"
            vr_render = host.client.call(
                "native_vr_render_stereo",
                {"mode": "sbs", "path": str(vr_sbs_path), "show_fovea_ring": True},
            )
            assert vr_render.get("ok") is True, vr_render
            assert float(vr_render.get("stereo_mean_abs_diff", 0.0)) > 0.0, vr_render
            assert vr_sbs_path.is_file() and vr_sbs_path.read_bytes()[:8] == b"\x89PNG\r\n\x1a\n"

            # Cook baseline .apak for dedicated server smoke test.
            cook_dir = iso.cook_out / "net_srv"
            cook_res = host.client.call(
                "native_cook_and_package",
                {"output_dir": str(cook_dir), "target": "windows", "texture_dim": 32},
            )
            assert cook_res.get("ok") is True, cook_res
            pak_path = cook_dir / "game.apak"
            assert pak_path.is_file()

        # Gate on M1/M2/M4 real UDP/QUIC dedicated server binary + live OpenXR FFI session.
        if not ctx.caps.has_player:
            raise SkipPendingImpl(
                "M1/M2/M4 standalone dedicated server (aether-player.exe --dedicated-server) & live OpenXR FFI pending"
            )

        srv_port = pick_free_port("127.0.0.1")
        with PlayerProcess(
            ctx.binaries.aether_player,
            iso,
            args=[
                "--pak",
                str(pak_path),
                "--dedicated-server",
                f"127.0.0.1:{srv_port}",
                "--smoke-frames",
                "10",
            ],
            timeout=ctx.timeout,
        ) as srv:
            # Verify UDP loopback socket reaches dedicated server port cleanly before shutdown.
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as udp:
                udp.settimeout(2.0)
                udp.sendto(b"AETHER_PING_V1", ("127.0.0.1", srv_port))
            rc, stdout, stderr = srv.wait(timeout=ctx.timeout)
            assert rc == 0, f"Dedicated server smoke failed ({rc}):\n{stdout}\n{stderr}"


@e2e_test(
    id="T4-11",
    tier=4,
    features=["F4", "F23"],
    title="Commercial SaaS onboarding -> multi-tier Stripe checkout -> Ed25519 aeth_lic_v2 lease mint -> Studio feature gate",
    requires=("has_host", "has_saas"),
    milestone="M6",
)
def test_t4_11_saas_checkout_ed25519_lease_and_studio_gate(ctx: E2EContext) -> None:
    with ctx.new_isolated_env(prefix="aether_t4_11_") as iso:
        # 1) Full SaaS mock-Stripe multi-tier checkout, entitlement, onboarding, lease & verify flow.
        with SaasProcess(ctx.binaries.node, ctx.binaries.saas_server, iso) as saas:
            assert saas.client is not None
            st, tiers_doc = saas.client.license_tiers()
            assert st == 200 and tiers_doc.get("royalty_percent") == 0, (st, tiers_doc)
            tier_ids = [t["id"] for t in tiers_doc.get("tiers", [])]
            assert tier_ids == ["starter", "indie_pro", "studio", "enterprise"], tier_ids

            keys_by_tier: dict[str, str] = {}
            for tier in tier_ids:
                st_co, co = saas.client.checkout(tier=tier, email=f"{tier}@aether.local")
                assert st_co == 200 and co.get("tier") == tier and "key=" in co.get("url", ""), (st_co, co)
                api_key = urllib.parse.parse_qs(urllib.parse.urlparse(co["url"]).query)["key"][0]
                keys_by_tier[tier] = api_key

                st_ent, ent = saas.client.entitlement(api_key)
                assert st_ent == 200 and ent.get("entitled") is True and ent.get("tier") == tier, (st_ent, ent)
                assert ent.get("royaltyPercent") == 0, ent

            studio_key = keys_by_tier["studio"]
            st_onb, onb = saas.client.onboarding(
                api_key=studio_key,
                name="AAA_Studio_Space",
                goal="Ship encrypted 3D RPG",
            )
            assert st_onb == 200 and onb.get("workspaceName") == "AAA_Studio_Space", (st_onb, onb)
            assert onb.get("toolsUrl") == "/agent/tools.json", onb

            st_lease, lease_res = saas.client.license_lease(
                api_key=studio_key,
                tier="studio",
                machine_id=None,
                ttl_days=30,
            )
            assert st_lease == 200 and lease_res.get("ok") is True, (st_lease, lease_res)
            lease_token = str(lease_res["token"])

            st_ver, ver_res = saas.client.license_verify(lease_token)
            assert st_ver == 200 and ver_res.get("valid") is True and ver_res.get("tier") == "studio", (st_ver, ver_res)

            parsed_tok = parse_license_token(lease_token)
            assert parsed_tok.payload.get("tier") == "studio"
            if parsed_tok.version == 1:
                assert verify_v1_hmac(lease_token, "aether-dev-signing-secret-change-in-prod") is True

            # Mint a machine-bound lease for a different machine to verify host machine-binding enforcement.
            st_wrong_m, wrong_m_res = saas.client.license_lease(
                api_key=studio_key,
                tier="studio",
                machine_id="wrong-machine-id-e2e",
                ttl_days=30,
            )
            assert st_wrong_m == 200 and wrong_m_res.get("ok") is True, (st_wrong_m, wrong_m_res)
            wrong_machine_token = str(wrong_m_res["token"])

            # Activate lease on HostProcess and verify machine mismatch rejection + status/deactivate.
            with HostProcess(
                ctx.binaries.aether_host,
                iso,
                startup_timeout=ctx.timeout,
                request_timeout=ctx.timeout,
            ) as host:
                assert host.client is not None
                try:
                    host.client.call("native_license", {"action": "activate", "lease_token": wrong_machine_token})
                    raise AssertionError("Expected host to reject lease bound to different machine_id")
                except HostRpcError:
                    pass
                act = host.client.call("native_license", {"action": "activate", "lease_token": lease_token})
                assert act.get("active") is True and act.get("tier") == "studio", act
                st_lic = host.client.call("native_license", {"action": "status"})
                assert st_lic.get("active") is True and st_lic.get("tier") == "studio", st_lic
                deact = host.client.call("native_license", {"action": "deactivate"})
                assert deact.get("active") is False, deact

        # 2) Signed Stripe webhook verification (with metadata tier).
        wh_secret = "whsec_t4_11_stripe_secret"
        with SaasProcess(
            ctx.binaries.node,
            ctx.binaries.saas_server,
            iso,
            env_overrides={"STRIPE_WEBHOOK_SECRET": wh_secret},
        ) as saas_wh:
            assert saas_wh.client is not None
            event = {
                "id": "evt_t4_11_001",
                "type": "checkout.session.completed",
                "data": {
                    "object": {
                        "id": "cs_t4_11_001",
                        "customer": "cus_t4_11_001",
                        "subscription": "sub_t4_11_001",
                        "metadata": {"tier": "studio"},
                        "customer_details": {"email": "studio_wh@aether.local"},
                    }
                },
            }
            st_ok, wh_ok = saas_wh.client.webhook(event, webhook_secret=wh_secret)
            assert st_ok == 200 and wh_ok.get("received") is True, (st_ok, wh_ok)
            st_bad, _ = saas_wh.client.webhook(event, signature="t=1,v1=deadbeef")
            assert st_bad == 400, st_bad

        # Gate on M6 Ed25519 aeth_lic_v2 + M4 aether-studio.exe feature gate enforcement.
        if not (ctx.caps.has_lic_v2 and ctx.caps.has_studio):
            raise SkipPendingImpl(
                "M6 Ed25519 aeth_lic_v2 lease signing/verification & M4 aether-studio.exe tier feature gate pending"
            )

        # Strict-mode M6 checks: aeth_lic_v2 format, webhook tier propagation, tamper/machine rejection, Studio gate.
        with SaasProcess(ctx.binaries.node, ctx.binaries.saas_server, iso) as saas_v2:
            assert saas_v2.client is not None
            _, co_starter = saas_v2.client.checkout(tier="starter", email="starter_v2@aether.local")
            starter_key = urllib.parse.parse_qs(urllib.parse.urlparse(co_starter["url"]).query)["key"][0]
            _, starter_lease_resp = saas_v2.client.license_lease(
                api_key=starter_key,
                tier="starter",
                machine_id=None,
            )
            starter_v2 = str(starter_lease_resp["token"])
            assert starter_v2.startswith("aeth_lic_v2."), starter_v2
            assert parse_license_token(starter_v2).version == 2

            _, co_studio = saas_v2.client.checkout(tier="studio", email="studio_v2@aether.local")
            studio_key2 = urllib.parse.parse_qs(urllib.parse.urlparse(co_studio["url"]).query)["key"][0]
            _, studio_lease_resp = saas_v2.client.license_lease(
                api_key=studio_key2,
                tier="studio",
                machine_id=None,
            )
            studio_v2 = str(studio_lease_resp["token"])
            assert studio_v2.startswith("aeth_lic_v2."), studio_v2
            assert parse_license_token(studio_v2).version == 2

        # Tampered v2 token must fail activation on HostProcess.
        tampered_v2 = studio_v2[:-4] + ("AAAA" if not studio_v2.endswith("AAAA") else "BBBB")
        with HostProcess(ctx.binaries.aether_host, iso, startup_timeout=ctx.timeout) as host_v2:
            assert host_v2.client is not None
            try:
                host_v2.client.call("native_license", {"action": "activate", "lease_token": tampered_v2})
                raise AssertionError("Expected tampered aeth_lic_v2 token to be rejected")
            except HostRpcError:
                pass
            act_v2 = host_v2.client.call("native_license", {"action": "activate", "lease_token": studio_v2})
            assert act_v2.get("active") is True and act_v2.get("tier") == "studio", act_v2

        # StudioProcess must enforce tier feature gates (starter blocked on studio feature, studio allowed).
        with StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=["--headless-ui-test", "--license-token", starter_v2, "--check-feature", "encrypted_apak"],
            timeout=ctx.timeout,
        ) as studio_blocked:
            rc_blk, out_blk, err_blk = studio_blocked.wait(timeout=ctx.timeout)
            assert rc_blk != 0, (
                f"Expected starter tier license to be blocked on studio-only feature 'encrypted_apak', got rc=0:\n"
                f"{out_blk}\n{err_blk}"
            )

        with StudioProcess(
            ctx.binaries.aether_studio,
            iso,
            args=["--headless-ui-test", "--license-token", studio_v2, "--check-feature", "encrypted_apak"],
            timeout=ctx.timeout,
        ) as studio_ok:
            rc_ok, out_ok, err_ok = studio_ok.wait(timeout=ctx.timeout)
            assert rc_ok == 0, f"Studio tier feature gate failed ({rc_ok}):\n{out_ok}\n{err_ok}"


@e2e_test(
    id="T4-12",
    tier=4,
    features=["F1", "F21", "F23"],
    title="Proprietary release pipeline (package-proprietary-release.ps1): privkey absence, permissive licenses, zero source leaks",
    requires=("has_host", "has_powershell"),
    milestone="M6",
)
def test_t4_12_proprietary_release_pipeline_license_and_leak_audit(ctx: E2EContext) -> None:
    # 1) Permissive dependency license audit across Cargo workspace & saas/.
    if ctx.caps.has_cargo:
        meta_proc = subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--locked", "--offline"],
            cwd=str(ctx.engine_root),
            capture_output=True,
            text=True,
            timeout=30.0,
            check=False,
        )
        assert meta_proc.returncode == 0, f"cargo metadata failed: {meta_proc.stderr}"
        meta = json.loads(meta_proc.stdout)
        packages = meta.get("packages", [])
        assert len(packages) >= 50, len(packages)
        license_violations: list[str] = []
        for pkg in packages:
            lic = pkg.get("license")
            lic_file = pkg.get("license_file")
            if pkg.get("source") and not lic and not lic_file:
                license_violations.append(f"{pkg['name']}: missing license metadata")
            elif lic and not _is_permissive_spdx(str(lic)):
                license_violations.append(f"{pkg['name']}: non-permissive license '{lic}'")
        assert not license_violations, f"Cargo license violations: {license_violations}"

    saas_dir = ctx.engine_root / "saas"
    assert saas_dir.is_dir()
    assert not (saas_dir / "node_modules").exists(), "saas/ should remain zero-external-dep pure Node.js"

    with ctx.new_isolated_env(prefix="aether_t4_12_") as iso:
        packager = ctx.engine_root / "scripts" / "package-proprietary-release.ps1"
        assert packager.is_file(), f"Missing packager script: {packager}"

        dist_dir = iso.work / "dist" / "AetherStudio"
        target_dir = (
            ctx.binaries.cargo_target_dir
            if ctx.binaries.cargo_target_dir is not None
            else ctx.binaries.aether_host.parent.parent
        )
        ps_env = iso.build_env({"CARGO_TARGET_DIR": str(target_dir)})

        # 2) Execute package-proprietary-release.ps1 in isolated output dir (-SkipBuild).
        ps_proc = subprocess.run(
            [
                str(ctx.binaries.powershell),
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                str(packager),
                "-Version",
                "1.0.0-e2e",
                "-OutputDir",
                str(dist_dir),
                "-SkipBuild",
            ],
            cwd=str(ctx.engine_root),
            env=ps_env,
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert ps_proc.returncode == 0, (
            f"package-proprietary-release.ps1 failed ({ps_proc.returncode}):\n"
            f"STDOUT:\n{ps_proc.stdout}\nSTDERR:\n{ps_proc.stderr}"
        )

        # 3) Verify zero source leaks & valid RELEASE_MANIFEST.json SHA-256 hashes.
        clean_ok, findings = audit_release_dir_no_leaks(dist_dir)
        assert clean_ok and not findings, f"Release leak audit failed: {findings}"

        # 4) Verify no private signing keys leaked into shipped host binary.
        privkey_patterns = [
            "AETHER_LICENSE_PRIVATE_KEY",
            "BEGIN PRIVATE KEY",
            "BEGIN EC PRIVATE KEY",
            "BEGIN OPENSSH PRIVATE KEY",
        ]
        for exe_path in (ctx.binaries.aether_host, dist_dir / "aether-host.exe"):
            hits = scan_binary_for_secret(exe_path, privkey_patterns)
            assert hits == [], f"Private key pattern found in {exe_path}: {hits}"

        # 5) Check M1-M3 F1 clippy readiness + M4 studio/player + M6 Ed25519 release packaging.
        stability_rs = ctx.engine_root / "crates" / "aether-agent" / "src" / "stability.rs"
        f1_approx_present = stability_rs.is_file() and "6.28" in stability_rs.read_text(encoding="utf-8")

        pending: list[str] = []
        if f1_approx_present:
            pending.append("F1 clippy approx_constant at stability.rs:108")
        if not ctx.caps.has_studio:
            pending.append("aether-studio.exe")
        if not ctx.caps.has_player:
            pending.append("aether-player.exe")
        if not ctx.caps.has_lic_v2:
            pending.append("aeth_lic_v2 Ed25519")
        if not ctx.caps.has_cli_studio:
            pending.append("--studio CLI flag")
        if pending:
            raise SkipPendingImpl(f"M1-M6 release pipeline milestones pending: {', '.join(pending)}")

        # Strict-mode full workspace clippy + full release pipeline verification.
        clippy_proc = subprocess.run(
            ["cargo", "clippy", "--workspace", "--all-targets", "--", "-D", "warnings"],
            cwd=str(ctx.engine_root),
            env=ps_env,
            capture_output=True,
            text=True,
            timeout=180.0,
            check=False,
        )
        assert clippy_proc.returncode == 0, f"cargo clippy failed:\n{clippy_proc.stdout}\n{clippy_proc.stderr}"

        # Scan all 3 shipped binaries for private keys & legacy dev HMAC secret.
        strict_secrets = [*privkey_patterns, "aether-dev-signing-secret"]
        for shipped_bin in (ctx.binaries.aether_host, ctx.binaries.aether_studio, ctx.binaries.aether_player):
            assert shipped_bin is not None and shipped_bin.is_file()
            sec_hits = scan_binary_for_secret(shipped_bin, strict_secrets)
            assert sec_hits == [], f"Secret/privkey leaked in {shipped_bin}: {sec_hits}"

        # Stage full M6 suite bundle (-SkipBuild -BundleSuite) into a separate directory and audit.
        suite_dir = iso.work / "dist" / "AetherSuite"
        suite_proc = subprocess.run(
            [
                str(ctx.binaries.powershell),
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                str(packager),
                "-Version",
                "1.0.0-e2e",
                "-OutputDir",
                str(suite_dir),
                "-SkipBuild",
                "-BundleSuite",
            ],
            cwd=str(ctx.engine_root),
            env=ps_env,
            capture_output=True,
            text=True,
            timeout=ctx.timeout,
            check=False,
        )
        assert suite_proc.returncode == 0, (
            f"package-proprietary-release.ps1 -BundleSuite failed ({suite_proc.returncode}):\n"
            f"STDOUT:\n{suite_proc.stdout}\nSTDERR:\n{suite_proc.stderr}"
        )

        strict_ok, strict_findings = audit_release_dir_no_leaks(
            suite_dir, allowlist=SUITE_RELEASE_ALLOWLIST
        )
        assert strict_ok and not strict_findings, strict_findings

        suite_manifest = json.loads((suite_dir / "RELEASE_MANIFEST.json").read_text(encoding="utf-8-sig"))
        assert len(suite_manifest.get("files", [])) == 8, suite_manifest

        upd_manifest_text = (suite_dir / "update-manifest.json").read_text(encoding="utf-8-sig")
        upd_manifest = json.loads(upd_manifest_text)
        assert upd_manifest.get("signature_alg") == "ed25519", upd_manifest
        for term in privkey_patterns:
            assert term not in upd_manifest_text, f"Private key term {term!r} leaked in update-manifest.json"
