"""Image quality (FLIP, SSIM, PSNR, heat-map) and temporal stability metrics for Aether refcompare."""

from __future__ import annotations

import hashlib
from pathlib import Path
from typing import Any

import flip_evaluator
import numpy as np
from PIL import Image
from skimage.metrics import structural_similarity


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def load_srgb_rgb(path: Path) -> np.ndarray:
    """Load an 8-bit PNG as float32 sRGB array with shape (H, W, 3) in [0, 1]."""
    with Image.open(path) as img:
        rgb = img.convert("RGB")
        arr = np.asarray(rgb, dtype=np.float32) / 255.0
    if arr.ndim != 3 or arr.shape[2] != 3:
        raise ValueError(f"{path}: expected RGB image, got shape {arr.shape}")
    return arr


def srgb_to_linear(rgb: np.ndarray) -> np.ndarray:
    return np.where(rgb <= 0.04045, rgb / 12.92, ((rgb + 0.055) / 1.055) ** 2.4).astype(np.float64)


def compute_flip(ref_srgb: np.ndarray, cand_srgb: np.ndarray, ppd: float = 67.0) -> tuple[dict[str, Any], np.ndarray, np.ndarray]:
    """Compute official NVIDIA LDR-FLIP (Andersson et al. 2020).

    Returns (summary_dict, scalar_error_map_hw, magma_rgb_uint8_hwc).
    """
    if ref_srgb.shape != cand_srgb.shape:
        raise ValueError(f"Dimension mismatch: reference={ref_srgb.shape} candidate={cand_srgb.shape}")
    ref_c = np.ascontiguousarray(ref_srgb, dtype=np.float32)
    cand_c = np.ascontiguousarray(cand_srgb, dtype=np.float32)

    scalar_map, mean_err, params = flip_evaluator.evaluate(
        ref_c, cand_c, "LDR", inputsRGB=True, applyMagma=False, computeMeanError=True, parameters={"ppd": ppd}
    )
    magma_map, _, _ = flip_evaluator.evaluate(
        ref_c, cand_c, "LDR", inputsRGB=True, applyMagma=True, computeMeanError=False, parameters={"ppd": ppd}
    )
    scalar = np.asarray(scalar_map, dtype=np.float64)
    if scalar.ndim == 3:
        scalar = scalar[:, :, 0]
    flat = scalar.ravel()
    summary = {
        "mean": float(mean_err),
        "median": float(np.median(flat)),
        "q1": float(np.quantile(flat, 0.25)),
        "q3": float(np.quantile(flat, 0.75)),
        "p95": float(np.quantile(flat, 0.95)),
        "p99": float(np.quantile(flat, 0.99)),
        "min": float(np.min(flat)),
        "max": float(np.max(flat)),
        "ppd": float(params.get("ppd", ppd)),
    }
    magma_u8 = np.clip(np.round(np.asarray(magma_map, dtype=np.float64) * 255.0), 0, 255).astype(np.uint8)
    return summary, scalar, magma_u8


def compute_ssim_psnr(ref_srgb: np.ndarray, cand_srgb: np.ndarray) -> dict[str, Any]:
    """Compute SSIM (luma & RGB) and PSNR (sRGB & linear-display RGB) plus luminance ratio."""
    if ref_srgb.shape != cand_srgb.shape:
        raise ValueError(f"Dimension mismatch: reference={ref_srgb.shape} candidate={cand_srgb.shape}")
    if min(ref_srgb.shape[:2]) < 11:
        raise ValueError("Images must be at least 11x11 for Gaussian SSIM")

    weights = np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)
    ref_luma = ref_srgb @ weights
    cand_luma = cand_srgb @ weights

    ssim_opts = dict(data_range=1.0, gaussian_weights=True, sigma=1.5, use_sample_covariance=False)
    ssim_luma = float(structural_similarity(ref_luma, cand_luma, **ssim_opts))
    ssim_rgb = float(structural_similarity(ref_srgb, cand_srgb, channel_axis=2, **ssim_opts))

    diff_srgb = ref_srgb.astype(np.float64) - cand_srgb.astype(np.float64)
    mse_srgb = float(np.mean(diff_srgb * diff_srgb))
    rmse_srgb = float(np.sqrt(mse_srgb))
    psnr_srgb = float(-10.0 * np.log10(mse_srgb)) if mse_srgb > 0.0 else None

    ref_lin = srgb_to_linear(ref_srgb)
    cand_lin = srgb_to_linear(cand_srgb)
    diff_lin = ref_lin - cand_lin
    mse_lin = float(np.mean(diff_lin * diff_lin))
    rmse_lin = float(np.sqrt(mse_lin))
    mae_lin = float(np.mean(np.abs(diff_lin)))
    psnr_lin = float(-10.0 * np.log10(mse_lin)) if mse_lin > 0.0 else None

    ref_mean_lin_luma = float(np.mean(ref_lin @ weights.astype(np.float64)))
    cand_mean_lin_luma = float(np.mean(cand_lin @ weights.astype(np.float64)))
    luma_ratio = float(cand_mean_lin_luma / ref_mean_lin_luma) if ref_mean_lin_luma > 1e-8 else None

    return {
        "ssim_luma": ssim_luma,
        "ssim_rgb": ssim_rgb,
        "psnr_srgb_db": psnr_srgb,
        "psnr_linear_db": psnr_lin,
        "srgb_rmse": rmse_srgb,
        "linear_rmse": rmse_lin,
        "linear_mae": mae_lin,
        "mean_linear_luma_reference": ref_mean_lin_luma,
        "mean_linear_luma_candidate": cand_mean_lin_luma,
        "linear_luma_ratio": luma_ratio,
        "identical_pixels": bool(np.array_equal(ref_srgb, cand_srgb)),
    }


def save_heatmap_and_strip(
    ref_srgb: np.ndarray,
    cand_srgb: np.ndarray,
    magma_u8: np.ndarray,
    heatmap_path: Path,
    strip_path: Path | None = None,
) -> None:
    heatmap_path.parent.mkdir(parents=True, exist_ok=True)
    Image.fromarray(magma_u8, mode="RGB").save(heatmap_path)
    if strip_path is not None:
        ref_u8 = np.clip(np.round(ref_srgb * 255.0), 0, 255).astype(np.uint8)
        cand_u8 = np.clip(np.round(cand_srgb * 255.0), 0, 255).astype(np.uint8)
        h = ref_u8.shape[0]
        sep = np.full((h, 4, 3), 255, dtype=np.uint8)
        strip = np.concatenate([ref_u8, sep, cand_u8, sep, magma_u8], axis=1)
        Image.fromarray(strip, mode="RGB").save(strip_path)


def _pair_delta_metrics(a: np.ndarray, b: np.ndarray) -> dict[str, float]:
    diff = np.round(np.abs(a.astype(np.float64) - b.astype(np.float64)) * 255.0)
    max_ch = np.max(diff, axis=2)
    mse_norm = float(np.mean((diff / 255.0) ** 2))
    psnr = float(-10.0 * np.log10(mse_norm)) if mse_norm > 0.0 else 99.0
    return {
        "mean_abs_diff_8bit": float(np.mean(diff)),
        "p99_abs_diff_8bit": float(np.quantile(max_ch, 0.99)),
        "flicker_pct_gt1": float(np.mean(max_ch > 1.0) * 100.0),
        "flicker_pct_gt2": float(np.mean(max_ch > 2.0) * 100.0),
        "psnr_db": psnr,
    }


SETTLE_ABS_MEAN_THRESHOLD_8BIT = 0.50
SETTLE_ABS_P99_THRESHOLD_8BIT = 4.0


def compute_temporal_stability(temporal_dir: Path) -> dict[str, Any]:
    """Measure static flicker/crawl and post-move settle stability from captured frame sequences."""
    static_paths = sorted(temporal_dir.glob("static_*.png"))
    settle_paths = sorted(temporal_dir.glob("settle_*.png"))
    if len(static_paths) < 2:
        raise ValueError(f"{temporal_dir}: expected at least 2 static_*.png frames")

    static_frames = [load_srgb_rgb(p) for p in static_paths]
    static_hashes = [{"file": p.name, "sha256": sha256_file(p)} for p in static_paths]
    static_pairs = [
        _pair_delta_metrics(static_frames[i], static_frames[i + 1])
        for i in range(len(static_frames) - 1)
    ]
    # FLIP on the last static consecutive pair
    static_flip, _, _ = compute_flip(static_frames[-2], static_frames[-1])

    result: dict[str, Any] = {
        "static_frame_count": len(static_frames),
        "static_frame_hashes": static_hashes,
        "static_mean_abs_diff_8bit": float(np.mean([p["mean_abs_diff_8bit"] for p in static_pairs])),
        "static_max_pair_mean_abs_diff_8bit": float(np.max([p["mean_abs_diff_8bit"] for p in static_pairs])),
        "static_p99_abs_diff_8bit": float(np.mean([p["p99_abs_diff_8bit"] for p in static_pairs])),
        "static_flicker_pct_gt1": float(np.mean([p["flicker_pct_gt1"] for p in static_pairs])),
        "static_flicker_pct_gt2": float(np.mean([p["flicker_pct_gt2"] for p in static_pairs])),
        "static_consecutive_psnr_db": float(np.mean([p["psnr_db"] for p in static_pairs])),
        "static_consecutive_flip_mean": float(static_flip["mean"]),
    }

    if len(settle_paths) >= 2:
        settle_frames = [load_srgb_rgb(p) for p in settle_paths]
        settle_hashes = [{"file": p.name, "sha256": sha256_file(p)} for p in settle_paths]
        settle_pairs = [
            _pair_delta_metrics(settle_frames[i], settle_frames[i + 1])
            for i in range(len(settle_frames) - 1)
        ]
        # Settled tail = second half of settle frames (once image should be stable)
        tail_start = len(settle_pairs) // 2
        tail_pairs = settle_pairs[tail_start:]
        settle_tail_flip, _, _ = compute_flip(settle_frames[-2], settle_frames[-1])
        # Return-to-pose hysteresis vs clean static frame
        hyst_flip, _, _ = compute_flip(static_frames[-1], settle_frames[-1])
        hyst_pair = _pair_delta_metrics(static_frames[-1], settle_frames[-1])

        # Absolute stability threshold: earliest frame index where consecutive mean_abs_diff_8bit
        # <= 0.50 AND p99_abs_diff_8bit <= 4.0 and remains below threshold for all subsequent frames.
        frames_to_settle: int | None = None
        for idx in range(len(settle_pairs)):
            if all(
                p["mean_abs_diff_8bit"] <= SETTLE_ABS_MEAN_THRESHOLD_8BIT
                and p["p99_abs_diff_8bit"] <= SETTLE_ABS_P99_THRESHOLD_8BIT
                for p in settle_pairs[idx:]
            ):
                frames_to_settle = idx + 1
                break

        result.update(
            {
                "settle_frame_count": len(settle_frames),
                "settle_frame_hashes": settle_hashes,
                "settle_abs_mean_threshold_8bit": SETTLE_ABS_MEAN_THRESHOLD_8BIT,
                "settle_abs_p99_threshold_8bit": SETTLE_ABS_P99_THRESHOLD_8BIT,
                "post_move_settle_curve_mean_abs_diff_8bit": [
                    round(p["mean_abs_diff_8bit"], 4) for p in settle_pairs
                ],
                "post_move_settle_curve_p99_abs_diff_8bit": [
                    round(p["p99_abs_diff_8bit"], 4) for p in settle_pairs
                ],
                "post_move_settled_mean_abs_diff_8bit": float(
                    np.mean([p["mean_abs_diff_8bit"] for p in tail_pairs])
                ),
                "post_move_settled_p99_abs_diff_8bit": float(
                    np.mean([p["p99_abs_diff_8bit"] for p in tail_pairs])
                ),
                "post_move_settled_flicker_pct_gt1": float(
                    np.mean([p["flicker_pct_gt1"] for p in tail_pairs])
                ),
                "post_move_settled_flicker_pct_gt2": float(
                    np.mean([p["flicker_pct_gt2"] for p in tail_pairs])
                ),
                "post_move_settled_flip_mean": float(settle_tail_flip["mean"]),
                "post_move_vs_static_flip_mean": float(hyst_flip["mean"]),
                "post_move_vs_static_mean_abs_diff_8bit": float(hyst_pair["mean_abs_diff_8bit"]),
                "post_move_vs_static_psnr_db": float(hyst_pair["psnr_db"]),
                "settled_within_abs_threshold": frames_to_settle is not None,
                "frames_to_settle": frames_to_settle,
            }
        )

    return result
