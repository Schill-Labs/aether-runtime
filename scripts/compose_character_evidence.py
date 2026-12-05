#!/usr/bin/env python3
"""Compose evidence/characters/2026-12-04/ from aether-player outputs and UE 5.8 frames.

All paths written into result.json and ue_metrics.json are strictly repo-relative.
Curated keyframes and the 1080p benchmark still are compressed to WebP to keep repo size lean.
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

REPO_ROOT = Path(__file__).resolve().parent.parent


def get_commit_hash() -> str:
    try:
        return subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=str(REPO_ROOT), text=True
        ).strip()
    except Exception:
        return "unknown"


def load_font(size: int = 18):
    for cand in (
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\consola.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ):
        if os.path.exists(cand):
            try:
                return ImageFont.truetype(cand, size)
            except Exception:
                pass
    return ImageFont.load_default()


def draw_banner(img: Image.Image, left_text: str, right_text: str, font) -> Image.Image:
    out = img.copy().convert("RGB")
    draw = ImageDraw.Draw(out)
    w, _ = out.size
    bar_h = 34
    draw.rectangle([0, 0, w, bar_h], fill=(16, 20, 28))
    draw.text((12, 7), left_text, fill=(235, 242, 255), font=font)
    bbox = draw.textbbox((0, 0), right_text, font=font)
    tw = bbox[2] - bbox[0]
    draw.text((max(12, w - tw - 12), 7), right_text, fill=(185, 215, 255), font=font)
    return out


def encode_webp(frames: list[Image.Image], out_path: Path, fps: int = 15) -> None:
    if not frames:
        return
    duration_ms = max(16, int(round(1000.0 / fps)))
    frames[0].save(
        out_path,
        format="WEBP",
        save_all=True,
        append_images=frames[1:],
        duration=duration_ms,
        loop=0,
        quality=80,
        method=4,
    )


def fp_segment_label(idx: int) -> str:
    if idx < 30:
        return "FP Walk"
    if idx < 55:
        return "FP Sprint"
    if idx < 85:
        return "FP Crouch + Look Down"
    if idx < 115:
        return "FP Lean Left / Right (Q/E)"
    if idx < 145:
        return "FP ADS + Fire + Light/Laser"
    return "FP Tactical Reload + Mag-Check"


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--out-dir",
        default=str(REPO_ROOT / "evidence" / "characters" / "2026-12-04"),
        help="Target evidence directory (repo-relative paths recorded in result.json)",
    )
    parser.add_argument(
        "--ue-frames",
        default="",
        help="Directory of matched UE 5.8 PNG frames (frame_0000.png..frame_0479.png)",
    )
    parser.add_argument(
        "--ue-metrics",
        default="",
        help="Path to matched UE 5.8 ue_metrics.json (sanitized to repo-relative paths)",
    )
    parser.add_argument(
        "--code-commit",
        default="",
        help="Exact git commit hash of the code that produced this evidence (defaults to HEAD)",
    )
    parser.add_argument(
        "--cleanup-raw",
        action="store_true",
        help="Remove bulk intermediate raw PNG folders after composing WebPs",
    )
    args = parser.parse_args()

    ev_dir = Path(args.out_dir).resolve()
    bench_dir = ev_dir / "bench40"
    showcase_dir = ev_dir / "showcase"
    aether_vs_ue_dir = ev_dir / "aether_vs_ue"
    curated_showcase_dir = ev_dir / "showcase_frames"
    challenger_dir = ev_dir / "challenger_frames"
    curated_showcase_dir.mkdir(parents=True, exist_ok=True)
    challenger_dir.mkdir(parents=True, exist_ok=True)

    # Clear stale PNGs in curated directories so only compressed WebP keyframes remain
    for d in (curated_showcase_dir, challenger_dir):
        for old in d.glob("*.png"):
            old.unlink()

    font = load_font(17)

    # 0. Compress bench_40_1080p.png (8+ MB) -> bench_40_1080p.webp (~200 KB)
    bench_png = bench_dir / "bench_40_1080p.png"
    bench_webp = bench_dir / "bench_40_1080p.webp"
    if bench_png.exists():
        Image.open(bench_png).convert("RGB").save(bench_webp, format="WEBP", quality=85, method=4)
        bench_png.unlink()

    # 1. Compose FP + TP + 4-walkers showcase WebP & curated WebP keyframes
    fp_dir = showcase_dir / "fp_frames"
    tp_dir = showcase_dir / "tp_frames"
    showcase_webp_frames: list[Image.Image] = []
    curated_fp = [10, 40, 68, 76, 95, 108, 125, 138, 155, 170]
    curated_tp = [10, 45, 80, 115, 140]

    fp_pngs = sorted(fp_dir.glob("frame_*.png")) if fp_dir.exists() else []
    for idx, p in enumerate(fp_pngs):
        im = Image.open(p).convert("RGB")
        labeled = draw_banner(
            im,
            f"AETHER PLAYER — {fp_segment_label(idx)} (SYNTHETIC TEST RIG)",
            f"FP {idx:03d}/{len(fp_pngs):03d}",
            font,
        )
        if idx % 2 == 0:
            showcase_webp_frames.append(labeled)
        if idx in curated_fp:
            labeled.save(curated_showcase_dir / f"fp_{idx:04d}.webp", format="WEBP", quality=85, method=4)

    tp_pngs = sorted(tp_dir.glob("frame_*.png")) if tp_dir.exists() else []
    for idx, p in enumerate(tp_pngs):
        im = Image.open(p).convert("RGB")
        labeled = draw_banner(
            im,
            "AETHER PLAYER — TP + 4 AI-FREE WALKERS (SYNTHETIC TEST RIG)",
            f"TP {idx:03d}/{len(tp_pngs):03d}",
            font,
        )
        if idx % 2 == 0:
            showcase_webp_frames.append(labeled)
        if idx in curated_tp:
            labeled.save(curated_showcase_dir / f"tp_{idx:04d}.webp", format="WEBP", quality=85, method=4)

    if showcase_webp_frames:
        encode_webp(showcase_webp_frames, ev_dir / "fp_tp_showcase.webp", fps=15)

    # 2. Compose Side-by-Side (aether-player vs UE 5.8) WebP & 20 curated WebP challenger frames
    aether_frames_dir = aether_vs_ue_dir / "aether_frames"
    aether_pngs = sorted(aether_frames_dir.glob("frame_*.png")) if aether_frames_dir.exists() else []
    ue_dir = Path(args.ue_frames).resolve() if args.ue_frames else None
    has_ue = ue_dir is not None and ue_dir.exists() and any(ue_dir.glob("frame_*.png"))

    choreo_path = REPO_ROOT / "assets" / "synthetic_coliseum_rig" / "synthetic_coliseum_choreography.json"
    choreo = json.loads(choreo_path.read_text(encoding="utf-8")) if choreo_path.exists() else {"frames": []}
    choreo_frames = choreo.get("frames", [])

    curated_sbs = [
        0, 28, 54, 80, 114, 145, 174, 204, 234, 264,
        294, 308, 330, 354, 385, 410, 426, 432, 452, 470,
    ]
    sbs_webp_frames: list[Image.Image] = []
    for idx, ap in enumerate(aether_pngs):
        seg = choreo_frames[idx]["segment"] if idx < len(choreo_frames) else ""
        a_im = Image.open(ap).convert("RGB")
        a_w, a_h = a_im.size
        if has_ue:
            up = ue_dir / ap.name
            if up.exists():
                u_im = Image.open(up).convert("RGB").resize((a_w, a_h), Image.Resampling.BILINEAR)
            else:
                u_im = Image.new("RGB", (a_w, a_h), (24, 24, 28))
            canvas = Image.new("RGB", (a_w * 2, a_h + 34), (16, 20, 28))
            canvas.paste(a_im, (0, 34))
            canvas.paste(u_im, (a_w, 34))
            draw = ImageDraw.Draw(canvas)
            draw.text((12, 7), f"AETHER PLAYER (SYNTHETIC TEST RIG) — {seg}", fill=(235, 242, 255), font=font)
            draw.text((a_w + 12, 7), f"UNREAL 5.8 (SYNTHETIC TEST RIG) — f{idx:04d}", fill=(255, 226, 175), font=font)
            draw.line([(a_w, 0), (a_w, a_h + 34)], fill=(70, 82, 102), width=2)
        else:
            canvas = draw_banner(
                a_im,
                f"AETHER PLAYER (SYNTHETIC TEST RIG) — {seg}",
                f"f{idx:04d}/{len(aether_pngs):04d}",
                font,
            )

        if idx % 2 == 0:
            sbs_webp_frames.append(
                canvas.resize((canvas.width // 2, canvas.height // 2), Image.Resampling.LANCZOS)
            )
        if idx in curated_sbs:
            canvas.save(
                challenger_dir / f"sbs_{idx:04d}_{seg.lower()}.webp",
                format="WEBP",
                quality=85,
                method=4,
            )

    if sbs_webp_frames:
        encode_webp(sbs_webp_frames, ev_dir / "side_by_side_aether_player_vs_ue58.webp", fps=15)

    # 3. Sanitize and save UE 5.8 metrics (strictly repo-relative, zero user paths)
    ue_baseline: dict = {}
    if args.ue_metrics:
        ue_m_path = Path(args.ue_metrics).resolve()
        if ue_m_path.exists():
            raw_ue = json.loads(ue_m_path.read_text(encoding="utf-8-sig"))
            ue_baseline = {
                "engine_version": raw_ue.get("engine_version", "UE 5.8"),
                "setup_seconds": raw_ue.get("setup_seconds"),
                "mrq_render_seconds": raw_ue.get("mrq_render_seconds"),
                "fps_mrq_effective": raw_ue.get("fps_mrq_effective"),
                "frame_count": raw_ue.get("frame_count", 480),
                "resolution": raw_ue.get("resolution", [960, 540]),
                "fps": raw_ue.get("fps", 30),
                "frames_dir": "evidence/characters/2026-12-04/ue_capture/ue_frames",
                "reproduce_command": "powershell -ExecutionPolicy Bypass -File scripts/run_ue_coliseum_anim.ps1 -EvidenceDir evidence/characters/2026-12-04/ue_capture",
            }
            (ev_dir / "ue_metrics.json").write_text(json.dumps(ue_baseline, indent=2) + "\n", encoding="utf-8")

    # 4. Aggregate result.json (strictly repo-relative paths)
    bench_json_path = bench_dir / "benchmark_40_skinned_1080p.json"
    showcase_json_path = showcase_dir / "showcase_metrics.json"
    choreo_json_path = aether_vs_ue_dir / "aether_player_metrics.json"

    bench_data = json.loads(bench_json_path.read_text(encoding="utf-8")) if bench_json_path.exists() else {}
    if "capture_image" in bench_data and bench_webp.exists():
        bench_data["capture_image"] = "evidence/characters/2026-12-04/bench40/bench_40_1080p.webp"
        bench_json_path.write_text(json.dumps(bench_data, indent=2) + "\n", encoding="utf-8")

    showcase_data = json.loads(showcase_json_path.read_text(encoding="utf-8")) if showcase_json_path.exists() else {}
    choreo_data = json.loads(choreo_json_path.read_text(encoding="utf-8")) if choreo_json_path.exists() else {}

    choreo_summary = {
        k: choreo_data[k]
        for k in (
            "total_frames",
            "skeleton_joints",
            "avg_foot_slide_mm",
            "max_foot_slide_mm",
            "max_transition_substep_jump_mm",
            "max_joint_delta_deg",
            "max_joint_pos_jump_mm",
            "max_limb_penetration_mm",
            "avg_solver_ms",
            "avg_render_submit_cpu_ms",
        )
        if k in choreo_data
    }

    code_commit = args.code_commit.strip() or get_commit_hash()
    max_slide = round(float(choreo_summary.get("max_foot_slide_mm", 0.0)), 1)
    max_jump = round(float(choreo_summary.get("max_joint_pos_jump_mm", 0.0)), 1)
    max_trans = round(float(choreo_summary.get("max_transition_substep_jump_mm", 0.0)), 1)

    result = {
        "area": "characters",
        "slice": "shipped-aether-player-characters-synthetic-rig",
        "date": "2026-12-04",
        "verdict": "BEHIND",
        "verdict_summary": (
            f"BEHIND Unreal 5.8 on visual & animation parity: uses Blender-authored synthetic test rig "
            f"(real_mixamo_assets=false, mixamo-inbox empty), foot slide up to {max_slide} mm, "
            f"max joint jump {max_jump} mm, max transition substep jump {max_trans} mm, and FP/TP weapon grip & "
            f"HitReaction pose quality still trail UE 5.8. 40-character 1080p throughput benchmark passes "
            f"with caveats listed in benchmark_40_skinned_1080p.caveats."
        ),
        "code_commit_hash": code_commit,
        "asset_source": "synthetic_coliseum_rig (Blender-authored Synthetic Test Rig, Mixamo 52-bone convention)",
        "real_mixamo_assets": False,
        "mixamo_inbox_status": "empty (no owner-supplied real mocap files present yet)",
        "ue58_side_by_side_included": has_ue,
        "exact_commands": {
            "generate_coliseum_rig": "blender -b --factory-startup -noaudio --python scripts/generate_synthetic_coliseum_rig.py",
            "benchmark_40_1080p": "cargo run --release --locked -j 3 -p aether-player -- --benchmark-skinned 40 --width 1920 --height 1080 --capture-dir evidence/characters/2026-12-04/bench40",
            "character_showcase": "cargo run --release --locked -j 3 -p aether-player -- --character-showcase evidence/characters/2026-12-04/showcase --width 960 --height 540",
            "choreography_capture": "cargo run --release --locked -j 3 -p aether-player -- --choreography assets/synthetic_coliseum_rig/synthetic_coliseum_choreography.json --capture-dir evidence/characters/2026-12-04/aether_vs_ue --width 960 --height 540",
            "ue58_capture": "powershell -ExecutionPolicy Bypass -File scripts/run_ue_coliseum_anim.ps1 -EvidenceDir evidence/characters/2026-12-04/ue_capture",
            "compose_evidence": "python scripts/compose_character_evidence.py --out-dir evidence/characters/2026-12-04 --ue-frames evidence/characters/2026-12-04/ue_capture/ue_frames --ue-metrics evidence/characters/2026-12-04/ue_capture/ue_metrics.json --cleanup-raw",
        },
        "outputs": {
            "benchmark_40_json": "evidence/characters/2026-12-04/bench40/benchmark_40_skinned_1080p.json",
            "benchmark_40_image": "evidence/characters/2026-12-04/bench40/bench_40_1080p.webp",
            "showcase_webp": "evidence/characters/2026-12-04/fp_tp_showcase.webp",
            "showcase_metrics_json": "evidence/characters/2026-12-04/showcase/showcase_metrics.json",
            "showcase_keyframes_dir": "evidence/characters/2026-12-04/showcase_frames",
            "side_by_side_webp": "evidence/characters/2026-12-04/side_by_side_aether_player_vs_ue58.webp",
            "choreography_metrics_json": "evidence/characters/2026-12-04/aether_vs_ue/aether_player_metrics.json",
            "ue58_metrics_json": "evidence/characters/2026-12-04/ue_metrics.json",
            "challenger_frames_dir": "evidence/characters/2026-12-04/challenger_frames",
        },
        "benchmark_40_skinned_1080p": bench_data,
        "fp_tp_showcase": showcase_data,
        "choreography_aether_player": {
            "summary": choreo_summary,
            "transitions": choreo_data.get("transitions", []),
            "rt_shadows_enabled": choreo_data.get("rt_shadows_enabled", False),
        },
        "unreal_5_8_baseline": ue_baseline,
    }

    (ev_dir / "result.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")

    if args.cleanup_raw:
        for raw_dir in (fp_dir, tp_dir, aether_frames_dir):
            if raw_dir.exists():
                shutil.rmtree(raw_dir)

    print(
        f"Wrote {ev_dir / 'result.json'} (verdict=BEHIND, code_commit={code_commit[:8]}, "
        f"ue_side_by_side={has_ue}, showcase_webp_frames={len(showcase_webp_frames)}, sbs_webp_frames={len(sbs_webp_frames)})"
    )


if __name__ == "__main__":
    main()
