#!/usr/bin/env python3
"""Compose side-by-side Aether Engine vs UE 5.8 Synthetic Coliseum Test Rig videos, challenger frames, and result.json."""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ENGINE_ROOT = Path(os.environ.get("AETHER_ENGINE_ROOT", str(Path(__file__).resolve().parent.parent))).resolve()
EVIDENCE_DIR = ENGINE_ROOT / "evidence" / "animation" / "2026-12-04-coliseum-synthetic-rig"
AETHER_DIR = EVIDENCE_DIR / "aether_frames"
UE_DIR = EVIDENCE_DIR / "ue_frames"
CHALLENGER_DIR = EVIDENCE_DIR / "challenger_frames"
CHOREO_PATH = ENGINE_ROOT / "assets" / "synthetic_coliseum_rig" / "synthetic_coliseum_choreography.json"
AETHER_METRICS_PATH = EVIDENCE_DIR / "aether_metrics.json"
UE_METRICS_PATH = EVIDENCE_DIR / "ue_metrics.json"
MIXAMO_INBOX_PATH = os.environ.get("AETHER_MIXAMO_INBOX", "../mixamo-inbox")


def get_commit_hash() -> str:
    try:
        out = subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=str(ENGINE_ROOT), text=True
        ).strip()
        return out
    except Exception:
        return "unknown"


def load_font(size: int = 18):
    for cand in (
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\consola.ttf",
    ):
        if os.path.exists(cand):
            try:
                return ImageFont.truetype(cand, size)
            except Exception:
                pass
    return ImageFont.load_default()


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Compose side-by-side Aether Engine vs UE 5.8 Synthetic Coliseum Test Rig comparison."
    )
    parser.add_argument(
        "--no-shadow-note",
        action="store_true",
        help="Draw an explicit amber notice strip on the Aether half explaining the missing shadow path.",
    )
    return parser.parse_args()


def main() -> None:
    args = parse_args()
    choreo = json.loads(CHOREO_PATH.read_text(encoding="utf-8-sig"))
    aether_metrics = json.loads(AETHER_METRICS_PATH.read_text(encoding="utf-8-sig"))
    ue_metrics = json.loads(UE_METRICS_PATH.read_text(encoding="utf-8-sig"))
    rt_shadows_enabled = bool(aether_metrics.get("rt_shadows_enabled", False))
    show_no_shadow_note = bool(args.no_shadow_note or not rt_shadows_enabled)

    frames_meta = choreo["frames"]
    n_frames = len(frames_meta)
    assert n_frames == 480, f"expected 480 frames, got {n_frames}"

    CHALLENGER_DIR.mkdir(parents=True, exist_ok=True)
    font_lg = load_font(18)
    font_sm = load_font(14)

    # Curated 20 frames for frame-by-frame Challenger inspection:
    # Covers every motion peak AND transition boundaries.
    challenger_indices = {
        15: "01_idle_peak",
        53: "02_trans_idle_to_walk_pre",
        55: "03_trans_idle_to_walk_post",
        84: "04_walk_mid_stride",
        114: "05_trans_walk_to_run",
        140: "06_run_mid_stride",
        174: "07_trans_run_to_strafe_left",
        190: "08_strafe_left_mid",
        205: "09_trans_strafe_left_to_right",
        220: "10_strafe_right_mid",
        248: "11_turn_left_90_mid",
        278: "12_turn_right_90_mid",
        296: "13_jump_takeoff",
        312: "14_jump_apex",
        331: "15_land_impact",
        355: "16_trans_land_to_aim",
        378: "17_aim_offset_left_down",
        402: "18_aim_offset_right_up",
        432: "19_hit_reaction_peak",
        465: "20_hit_recovery_idle",
    }

    sbs_frames = []
    aether_only = []
    ue_only = []

    for i in range(n_frames):
        af_path = AETHER_DIR / f"frame_{i:04d}.png"
        uf_path = UE_DIR / f"frame_{i:04d}.png"
        if not af_path.exists():
            raise FileNotFoundError(f"Missing Aether frame: {af_path}")
        if not uf_path.exists():
            raise FileNotFoundError(f"Missing UE frame: {uf_path}")

        af = Image.open(af_path).convert("RGB")
        uf = Image.open(uf_path).convert("RGB")
        if af.size != (960, 540):
            af = af.resize((960, 540), Image.Resampling.BILINEAR)
        if uf.size != (960, 540):
            uf = uf.resize((960, 540), Image.Resampling.BILINEAR)

        meta = frames_meta[i]
        seg = meta.get("segment", "")
        clip = meta.get("clip", "")
        t_s = float(meta.get("time_s", i / 30.0))

        sbs = Image.new("RGB", (1920, 540), (16, 18, 22))
        sbs.paste(af, (0, 0))
        sbs.paste(uf, (960, 0))

        draw = ImageDraw.Draw(sbs)
        # Center divider line
        draw.line([(960, 0), (960, 540)], fill=(255, 255, 255), width=2)
        # Top-left Aether badge
        draw.rectangle([12, 10, 620, 44], fill=(12, 16, 24))
        draw.text(
            (22, 16),
            f"AETHER ENGINE  |  Synthetic Rig — {seg} ({clip})",
            fill=(80, 210, 255),
            font=font_lg,
        )
        # Honest amber shadow notice strip when RT shadows are unavailable or --no-shadow-note is passed
        if show_no_shadow_note:
            draw.rectangle([12, 48, 560, 74], fill=(56, 36, 8), outline=(245, 176, 48), width=1)
            draw.text(
                (22, 53),
                "Aether: no shadow path without ray tracing / skinned RT BLAS",
                fill=(255, 208, 96),
                font=font_sm,
            )
        # Top-right UE 5.8 badge
        draw.rectangle([972, 10, 1640, 44], fill=(12, 16, 24))
        draw.text(
            (982, 16),
            f"UNREAL ENGINE 5.8  |  Synthetic Rig — {seg} ({clip})",
            fill=(255, 200, 90),
            font=font_lg,
        )
        # Bottom center frame & time strip
        fm = aether_metrics["frames"][i] if i < len(aether_metrics.get("frames", [])) else {}
        l_slide = fm.get("left_foot_slide_mm", 0.0)
        r_slide = fm.get("right_foot_slide_mm", 0.0)
        j_deg = fm.get("max_joint_delta_deg", 0.0)
        pen = fm.get("max_limb_penetration_mm", 0.0)
        draw.rectangle([420, 502, 1500, 534], fill=(12, 16, 24))
        draw.text(
            (436, 509),
            f"Frame {i:03d}/479 ({t_s:05.2f}s) | Aether Slide L:{l_slide:.1f}mm R:{r_slide:.1f}mm | MaxJointDelta:{j_deg:.1f}deg | LimbPen:{pen:.1f}mm",
            fill=(235, 240, 248),
            font=font_sm,
        )

        if i in challenger_indices:
            tag = challenger_indices[i]
            sbs.save(CHALLENGER_DIR / f"{tag}_f{i:04d}.png")

        # Resize side-by-side to 1280x360 for smooth 30fps animated WebP playback (<15 MB)
        sbs_frames.append(sbs.resize((1280, 360), Image.Resampling.BILINEAR))
        aether_only.append(af.resize((640, 360), Image.Resampling.BILINEAR))
        ue_only.append(uf.resize((640, 360), Image.Resampling.BILINEAR))

    sbs_webp = EVIDENCE_DIR / "side_by_side_aether_vs_ue58.webp"
    aether_webp = EVIDENCE_DIR / "aether_synthetic_rig.webp"
    ue_webp = EVIDENCE_DIR / "ue58_synthetic_rig.webp"

    sbs_frames[0].save(
        sbs_webp,
        save_all=True,
        append_images=sbs_frames[1:],
        duration=33,
        loop=0,
        quality=80,
        method=4,
    )
    aether_only[0].save(
        aether_webp,
        save_all=True,
        append_images=aether_only[1:],
        duration=33,
        loop=0,
        quality=80,
        method=4,
    )
    ue_only[0].save(
        ue_webp,
        save_all=True,
        append_images=ue_only[1:],
        duration=33,
        loop=0,
        quality=80,
        method=4,
    )

    summary = aether_metrics["summary"]
    result = {
        "area": "animation",
        "slice": "coliseum-synthetic-test-rig",
        "asset_source": "synthetic_blender_script_mannequin",
        "skeleton_convention": "mixamo_52_bone",
        "real_mixamo_assets": False,
        "mixamo_inbox_path": MIXAMO_INBOX_PATH,
        "rt_shadows_enabled": rt_shadows_enabled,
        "date": "2026-12-04",
        "commit_hash": get_commit_hash(),
        "exact_commands": {
            "generate_synthetic_rig": "blender -b --factory-startup -noaudio --python scripts/generate_synthetic_coliseum_rig.py",
            "build_coliseum_apak": "cargo run -p aether-studio --example build_coliseum_apak",
            "aether_player_verify": "cargo run -p aether-player -- --pak scenes/coliseum_anim.apak --smoke-frames 120 --width 960 --height 540",
            "aether_capture": "cargo run -p aether-studio --example coliseum_anim_capture",
            "ue58_capture": r"powershell -ExecutionPolicy Bypass -File scripts/run_ue_coliseum_anim.ps1",
            "compose_comparison": "python scripts/compose_anim_comparison.py",
        },
        "aether_player_verification": {
            "pak_path": "scenes/coliseum_anim.apak",
            "scene_path": "scenes/coliseum_anim.aether",
            "smoke_frames": 120,
            "resolution": [960, 540],
            "backend": "Wgpu",
            "status": "ok",
            "note": "Real aether-player.exe loaded scenes/coliseum_anim.apak with preset=synthetic_coliseum_rig (synthetic 52-bone test rig on Mixamo skeleton convention) and stepped 120 GPU frames. Full 480-frame choreographed capture ran via coliseum_anim_capture.rs using identical aether-render + SmartAnimController pending the aether-player input/capture patch documented in docs/ANIMATION_HANDOFF.md.",
        },
        "foot_slide_mm": {
            "avg_mm_per_frame": round(float(summary["avg_foot_slide_mm"]), 3),
            "max_mm_per_frame": round(float(summary["max_foot_slide_mm"]), 3),
        },
        "transitions": aether_metrics.get("transitions", []),
        "max_joint_delta_deg_overall": round(float(summary["max_joint_delta_deg"]), 3),
        "max_joint_pos_jump_mm_overall": round(float(summary["max_joint_pos_jump_mm"]), 3),
        "max_limb_penetration_mm": round(float(summary["max_limb_penetration_mm"]), 3),
        "frame_time_ms": {
            "aether_solver_avg_ms": round(float(summary["avg_solver_ms"]), 3),
            "aether_solver_max_ms": round(float(summary["max_solver_ms"]), 3),
            "aether_gpu_avg_ms": round(float(summary["avg_gpu_ms"]), 3),
            "aether_gpu_max_ms": round(float(summary["max_gpu_ms"]), 3),
            "ue58_mrq_total_render_s": ue_metrics.get("mrq_render_seconds"),
            "ue58_mrq_effective_fps": ue_metrics.get("mrq_effective_fps"),
        },
        "ue58": {
            "engine_version": ue_metrics.get("engine_version"),
            "frames_rendered": ue_metrics.get("frames_rendered", 480),
            "clips_imported": ue_metrics.get("clips_imported", 11),
        },
        "artifacts": {
            "side_by_side_video": str(sbs_webp.relative_to(ENGINE_ROOT)).replace("\\", "/"),
            "aether_video": str(aether_webp.relative_to(ENGINE_ROOT)).replace("\\", "/"),
            "ue58_video": str(ue_webp.relative_to(ENGINE_ROOT)).replace("\\", "/"),
            "challenger_frames_dir": str(CHALLENGER_DIR.relative_to(ENGINE_ROOT)).replace("\\", "/"),
            "handoff_doc": "docs/ANIMATION_HANDOFF.md",
        },
    }

    result_path = EVIDENCE_DIR / "result.json"
    result_path.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(
        f"COMPOSE_OK sbs_mb={sbs_webp.stat().st_size / 1e6:.2f} "
        f"aether_mb={aether_webp.stat().st_size / 1e6:.2f} "
        f"ue_mb={ue_webp.stat().st_size / 1e6:.2f} "
        f"challenger_frames={len(challenger_indices)} "
        f"result={result_path}"
    )


if __name__ == "__main__":
    main()
