"""Single-command Pillar A reference-compare rig for Aether Engine.

Subcommands:
  run   - Capture real-time frame, temporal stability sequences, and unbiased offline
          reference frame from Aether, then compute FLIP, SSIM, PSNR, error heat-map,
          temporal stability, and result.json under evidence/realism/<date>-<scene>/.
  score - Score any external candidate (e.g. an Unreal Engine capture of the same scene
          and camera) against a reference PNG using the exact same metrics and result.json
          schema.
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import os
import shlex
import shutil
import subprocess
import sys
import urllib.request
from pathlib import Path
from typing import Any

import metrics

REPO_ROOT = Path(__file__).resolve().parents[2]


def rel_posix(path: Path) -> str:
    """Return a repo-relative POSIX path (never emit absolute user paths in tracked files)."""
    try:
        return path.resolve().relative_to(REPO_ROOT.resolve()).as_posix()
    except ValueError:
        return path.name


def git_commit_hash() -> str:
    try:
        out = subprocess.check_output(
            ["git", "-C", str(REPO_ROOT), "rev-parse", "HEAD"],
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
        return out
    except Exception:
        return "unknown"


def git_dirty_state() -> tuple[bool, list[str]]:
    """Return (is_dirty, modified_tracked_files) for tracked non-evidence files in the worktree."""
    try:
        out = subprocess.check_output(
            [
                "git",
                "-C",
                str(REPO_ROOT),
                "status",
                "--porcelain",
                "--untracked-files=no",
                "--",
                ":(exclude)evidence",
            ],
            text=True,
            stderr=subprocess.DEVNULL,
        )
        files = [line[3:].strip().replace("\\", "/") for line in out.splitlines() if line.strip()]
        return (len(files) > 0, files)
    except Exception:
        return (False, [])


def ensure_sponza_assets(cache_dir: Path) -> Path:
    """Ensure Khronos Sponza glTF assets (CC BY 4.0) are cached and SHA-256 verified."""
    manifest_path = REPO_ROOT / "scripts" / "sponza-assets.json"
    if not manifest_path.is_file():
        raise FileNotFoundError(f"Missing Sponza manifest: {manifest_path}")
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    source_base = manifest["source"]
    files: dict[str, dict[str, Any]] = manifest["files"]
    cache_dir.mkdir(parents=True, exist_ok=True)

    missing = 0
    for name, expected in files.items():
        if Path(name).name != name:
            raise ValueError(f"Sponza manifest entry must be basename: {name}")
        target = cache_dir / name
        if target.is_file() and target.stat().st_size == expected["bytes"]:
            if metrics.sha256_file(target) == expected["sha256"]:
                continue
        missing += 1
        url = source_base.rstrip("/") + "/" + expected["path"].lstrip("/")
        with urllib.request.urlopen(url, timeout=60) as resp:
            data = resp.read()
        if len(data) != expected["bytes"]:
            raise ValueError(f"Sponza {name}: size mismatch ({len(data)} != {expected['bytes']})")
        digest = hashlib.sha256(data).hexdigest()
        if digest != expected["sha256"]:
            raise ValueError(f"Sponza {name}: SHA-256 mismatch ({digest} != {expected['sha256']})")
        target.write_bytes(data)

    if missing > 0:
        print(f"Downloaded and verified {missing} Khronos Sponza file(s) into {rel_posix(cache_dir)}")
    return cache_dir / "Sponza.gltf"


def find_capture_binary() -> Path:
    exe = "aether-refcompare.exe" if os.name == "nt" else "aether-refcompare"
    for profile in ("release", "debug"):
        cand = REPO_ROOT / "target" / profile / exe
        if cand.is_file():
            return cand
    raise FileNotFoundError(
        f"aether-refcompare binary not found in target/{{release,debug}}/{exe}; "
        "build with: cargo build -p aether-host --bin aether-refcompare -j 4"
    )


def score_pair(
    reference_path: Path,
    candidate_path: Path,
    out_dir: Path,
    command_str: str,
    temporal_dir: Path | None = None,
    capture_meta: dict[str, Any] | None = None,
    reference_run2_path: Path | None = None,
    extra_metadata: dict[str, Any] | None = None,
) -> dict[str, Any]:
    out_dir.mkdir(parents=True, exist_ok=True)
    ref_srgb = metrics.load_srgb_rgb(reference_path)
    cand_srgb = metrics.load_srgb_rgb(candidate_path)
    h, w = ref_srgb.shape[:2]

    flip_summary, _, magma_u8 = metrics.compute_flip(ref_srgb, cand_srgb)
    ssim_psnr = metrics.compute_ssim_psnr(ref_srgb, cand_srgb)

    heatmap_path = out_dir / "error_heatmap.png"
    strip_path = out_dir / "comparison_strip.png"
    metrics.save_heatmap_and_strip(ref_srgb, cand_srgb, magma_u8, heatmap_path, strip_path)

    temporal_res = None
    if temporal_dir is not None and temporal_dir.is_dir():
        if len(list(temporal_dir.glob("static_*.png"))) >= 2:
            temporal_res = metrics.compute_temporal_stability(temporal_dir)

    ref_noise = None
    if reference_run2_path is not None and reference_run2_path.is_file():
        ref2_srgb = metrics.load_srgb_rgb(reference_run2_path)
        n_flip, _, _ = metrics.compute_flip(ref_srgb, ref2_srgb)
        n_sp = metrics.compute_ssim_psnr(ref_srgb, ref2_srgb)
        ref_noise = {
            "run2_file": reference_run2_path.name,
            "run2_sha256": metrics.sha256_file(reference_run2_path),
            "flip_mean": n_flip["mean"],
            "flip_p95": n_flip["p95"],
            "ssim_luma": n_sp["ssim_luma"],
            "psnr_srgb_db": n_sp["psnr_srgb_db"],
            "srgb_rmse": n_sp["srgb_rmse"],
            "linear_rmse": n_sp["linear_rmse"],
        }

    is_dirty, dirty_files = git_dirty_state()
    result: dict[str, Any] = {
        "schema": "aether.refcompare/1",
        "date_utc": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "commit": git_commit_hash(),
        "git_dirty": is_dirty,
        "git_dirty_files": dirty_files,
        "command": command_str,
        "resolution": [w, h],
        "files": {
            "candidate": {"file": candidate_path.name, "sha256": metrics.sha256_file(candidate_path)},
            "reference": {"file": reference_path.name, "sha256": metrics.sha256_file(reference_path)},
            "error_heatmap": {"file": heatmap_path.name, "sha256": metrics.sha256_file(heatmap_path)},
            "comparison_strip": {"file": strip_path.name, "sha256": metrics.sha256_file(strip_path)},
        },
        "metrics": {
            "flip": flip_summary,
            "ssim_luma": ssim_psnr["ssim_luma"],
            "ssim_rgb": ssim_psnr["ssim_rgb"],
            "psnr_srgb_db": ssim_psnr["psnr_srgb_db"],
            "psnr_linear_db": ssim_psnr["psnr_linear_db"],
            "srgb_rmse": ssim_psnr["srgb_rmse"],
            "linear_rmse": ssim_psnr["linear_rmse"],
            "linear_mae": ssim_psnr["linear_mae"],
            "linear_luma_ratio": ssim_psnr["linear_luma_ratio"],
            "identical_pixels": ssim_psnr["identical_pixels"],
        },
        "temporal_stability": temporal_res,
        "reference_noise_two_runs": ref_noise,
    }

    if capture_meta is not None:
        result["scene"] = capture_meta.get("scene")
        result["camera_name"] = capture_meta.get("camera_name")
        result["camera"] = capture_meta.get("camera")
        result["gpu"] = capture_meta.get("gpu")
        result["backend"] = capture_meta.get("backend")
        result["tone_map"] = capture_meta.get("tone_map")
        result["exposure"] = capture_meta.get("exposure")
        result["triangles"] = capture_meta.get("triangles")
        result["renderer_settings"] = capture_meta.get("renderer_settings")
        result["realtime"] = capture_meta.get("realtime")
        result["reference"] = capture_meta.get("reference")
    if extra_metadata:
        result["external_metadata"] = extra_metadata

    result_path = out_dir / "result.json"
    result_path.write_text(json.dumps(result, indent=2, allow_nan=False) + "\n", encoding="utf-8")
    return result


def cmd_run(args: argparse.Namespace) -> int:
    scene_path = Path(args.scene)
    if not scene_path.is_absolute():
        scene_path = REPO_ROOT / scene_path
    if not scene_path.is_file():
        raise FileNotFoundError(f"Scene file not found: {scene_path}")

    scene_slug = scene_path.stem.replace("-preview-scene", "")
    cam_slug = f"-{args.camera}" if args.camera and args.camera != "hero" else ""
    date_str = args.date or dt.date.today().strftime("%Y-%m-%d")
    if args.out_dir:
        out_dir = Path(args.out_dir)
        if not out_dir.is_absolute():
            out_dir = REPO_ROOT / out_dir
    else:
        out_dir = REPO_ROOT / "evidence" / "realism" / f"{date_str}-{scene_slug}{cam_slug}"

    asset_dir = None
    if "sponza" in scene_path.name.lower():
        cache_dir = REPO_ROOT / "target" / "sponza-source"
        ensure_sponza_assets(cache_dir)
        asset_dir = cache_dir

    bin_path = find_capture_binary()
    bin_cmd = [
        str(bin_path),
        "--scene",
        str(scene_path),
        "--width",
        str(args.width),
        "--height",
        str(args.height),
        "--warmup",
        str(args.warmup),
        "--measure-frames",
        str(args.measure_frames),
        "--static-frames",
        str(args.static_frames),
        "--move-frames",
        str(args.move_frames),
        "--settle-frames",
        str(args.settle_frames),
        "--spp",
        str(args.spp),
        "--max-bounces",
        str(args.max_bounces),
        "--seed",
        str(args.seed),
        "--backend",
        args.backend,
        "--out-dir",
        str(out_dir),
    ]
    if args.camera:
        bin_cmd += ["--camera", args.camera]
    if args.eye:
        bin_cmd += ["--eye", args.eye]
    if args.target:
        bin_cmd += ["--target", args.target]
    if args.fov is not None:
        bin_cmd += ["--fov", str(args.fov)]
    if args.camera_path:
        cp = Path(args.camera_path)
        if not cp.is_absolute():
            cp = REPO_ROOT / cp
        bin_cmd += ["--camera-path", str(cp)]
    if asset_dir is not None:
        bin_cmd += ["--asset-dir", str(asset_dir)]
    if args.second_ref_seed is not None:
        bin_cmd += ["--second-ref-seed", str(args.second_ref_seed)]
    if args.disable_rt_shadows:
        bin_cmd += ["--disable-rt-shadows"]
    if args.rt_exposure_override is not None:
        bin_cmd += ["--rt-exposure-override", str(args.rt_exposure_override)]

    subprocess.run(bin_cmd, cwd=str(REPO_ROOT), check=True)

    meta = json.loads((out_dir / "capture_meta.json").read_text(encoding="utf-8"))
    # Build clean repo-relative reproducible command string
    rel_argv = ["python", "tools/refcompare/refcompare.py", "run", "--scene", rel_posix(scene_path)]
    if args.camera:
        rel_argv += ["--camera", args.camera]
    if args.eye:
        rel_argv += ["--eye", args.eye]
    if args.target:
        rel_argv += ["--target", args.target]
    if args.fov is not None:
        rel_argv += ["--fov", str(args.fov)]
    if args.camera_path:
        rel_argv += ["--camera-path", rel_posix(Path(args.camera_path))]
    rel_argv += [
        "--width", str(args.width),
        "--height", str(args.height),
        "--spp", str(args.spp),
        "--max-bounces", str(args.max_bounces),
        "--seed", str(args.seed),
        "--out-dir", rel_posix(out_dir),
    ]
    if args.backend != "vulkan":
        rel_argv += ["--backend", args.backend]
    if args.warmup != 24:
        rel_argv += ["--warmup", str(args.warmup)]
    if args.measure_frames != 16:
        rel_argv += ["--measure-frames", str(args.measure_frames)]
    if args.second_ref_seed is not None:
        rel_argv += ["--second-ref-seed", str(args.second_ref_seed)]
    if args.disable_rt_shadows:
        rel_argv += ["--disable-rt-shadows"]
    if args.rt_exposure_override is not None:
        rel_argv += ["--rt-exposure-override", str(args.rt_exposure_override)]
    cmd_str = " ".join(shlex.quote(x) for x in rel_argv)

    run2_path = out_dir / "reference_run2.png" if args.second_ref_seed is not None else None
    temporal_dir = out_dir / "temporal"
    result = score_pair(
        reference_path=out_dir / "reference.png",
        candidate_path=out_dir / "realtime.png",
        out_dir=out_dir,
        command_str=cmd_str,
        temporal_dir=temporal_dir,
        capture_meta=meta,
        reference_run2_path=run2_path,
    )
    if not args.keep_temporal_frames:
        if temporal_dir.is_dir():
            shutil.rmtree(temporal_dir)
        meta_path = out_dir / "capture_meta.json"
        if meta_path.is_file():
            meta_path.unlink()
    m = result["metrics"]
    rt_ms = result.get("realtime", {}).get("frame_time_p50_ms", 0.0)
    psnr_str = f"{m['psnr_srgb_db']:.2f}dB" if m["psnr_srgb_db"] is not None else "inf"
    print(
        f"refcompare done -> {rel_posix(out_dir)} | "
        f"FLIP={m['flip']['mean']:.4f} (p95={m['flip']['p95']:.4f}) "
        f"SSIM={m['ssim_luma']:.4f} PSNR={psnr_str} "
        f"RT_p50={rt_ms:.2f}ms"
    )
    return 0


def cmd_score(args: argparse.Namespace) -> int:
    ref_path = Path(args.reference)
    cand_path = Path(args.candidate)
    out_dir = Path(args.out_dir)
    temporal_dir = Path(args.temporal_dir) if args.temporal_dir else None
    extra_meta = None
    if args.metadata:
        extra_meta = json.loads(Path(args.metadata).read_text(encoding="utf-8"))

    cmd_str = (
        f"python tools/refcompare/refcompare.py score "
        f"--reference {rel_posix(ref_path)} --candidate {rel_posix(cand_path)} "
        f"--out-dir {rel_posix(out_dir)}"
    )
    result = score_pair(
        reference_path=ref_path,
        candidate_path=cand_path,
        out_dir=out_dir,
        command_str=cmd_str,
        temporal_dir=temporal_dir,
        extra_metadata=extra_meta,
    )
    m = result["metrics"]
    print(
        f"refcompare score -> {rel_posix(out_dir)} | "
        f"FLIP={m['flip']['mean']:.4f} SSIM={m['ssim_luma']:.4f} "
        f"PSNR={m['psnr_srgb_db'] if m['psnr_srgb_db'] is not None else 'inf'}"
    )
    return 0


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description="Aether Pillar A reference-compare rig")
    sub = p.add_subparsers(dest="subcommand", required=True)

    r = sub.add_parser("run", help="Capture real-time + reference + temporal frames and score")
    r.add_argument("--scene", required=True, help="Path to scene JSON or glTF/GLB")
    r.add_argument("--camera", help="Named camera (e.g. hero, closeup, holdout, close_emissive)")
    r.add_argument("--eye", help="Explicit camera eye X,Y,Z")
    r.add_argument("--target", help="Explicit camera target X,Y,Z")
    r.add_argument("--fov", type=float, help="Vertical FOV in degrees")
    r.add_argument("--camera-path", help="JSON file with named camera definitions")
    r.add_argument("--width", type=int, default=1280)
    r.add_argument("--height", type=int, default=720)
    r.add_argument("--warmup", type=int, default=24)
    r.add_argument("--measure-frames", type=int, default=16)
    r.add_argument("--static-frames", type=int, default=12)
    r.add_argument("--move-frames", type=int, default=10)
    r.add_argument("--settle-frames", type=int, default=16)
    r.add_argument("--spp", type=int, default=256)
    r.add_argument("--max-bounces", type=int, default=8)
    r.add_argument("--seed", type=int, default=1)
    r.add_argument("--second-ref-seed", type=int, help="Optional 2nd reference seed to measure MC noise")
    r.add_argument("--backend", default="vulkan", choices=["vulkan", "dx12"])
    r.add_argument("--date", help="Override YYYY-MM-DD date prefix for default out-dir")
    r.add_argument("--out-dir", help="Output directory (default: evidence/realism/<date>-<scene>)")
    r.add_argument("--disable-rt-shadows", action="store_true", help="Disable RT shadows on real-time path")
    r.add_argument("--rt-exposure-override", type=float, help="Override real-time exposure (testing)")
    r.add_argument(
        "--keep-temporal-frames",
        action="store_true",
        help="Retain intermediate temporal/*.png frames and capture_meta.json after scoring",
    )
    r.set_defaults(func=cmd_run)

    s = sub.add_parser("score", help="Score an external candidate capture (e.g. Unreal) against a reference")
    s.add_argument("--reference", required=True, help="Path to reference PNG")
    s.add_argument("--candidate", required=True, help="Path to candidate PNG")
    s.add_argument("--out-dir", required=True, help="Output directory for error_heatmap.png and result.json")
    s.add_argument("--temporal-dir", help="Optional directory containing static_*.png and settle_*.png")
    s.add_argument("--metadata", help="Optional JSON file with external engine metadata (GPU, frame time, etc.)")
    s.set_defaults(func=cmd_score)

    return p


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
