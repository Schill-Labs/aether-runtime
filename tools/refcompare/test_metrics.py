"""Unit and adversarial tests for tools/refcompare/metrics.py."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

import numpy as np
from PIL import Image

import metrics


def make_synthetic_scene(h: int = 128, w: int = 128) -> np.ndarray:
    """Rich synthetic test image with sharp edges, gradients, and a shadow region."""
    y, x = np.mgrid[0:h, 0:w].astype(np.float32)
    img = np.zeros((h, w, 3), dtype=np.float32)
    img[:, :, 0] = 0.25 + 0.50 * (x / w)
    img[:, :, 1] = 0.20 + 0.45 * (y / h)
    img[:, :, 2] = 0.30 + 0.35 * ((x + y) / (w + h))
    # Bright object in center
    mask_obj = ((x - w * 0.5) ** 2 + (y - h * 0.45) ** 2) < (min(h, w) * 0.18) ** 2
    img[mask_obj] = [0.85, 0.72, 0.35]
    # Cast shadow underneath object
    mask_shadow = (x > w * 0.35) & (x < w * 0.75) & (y > h * 0.65) & (y < h * 0.85)
    img[mask_shadow] *= 0.22
    return np.clip(img, 0.0, 1.0)


class TestRefCompareMetrics(unittest.TestCase):
    def test_identical_images_score_perfectly(self) -> None:
        img = make_synthetic_scene()
        flip_s, _, magma = metrics.compute_flip(img, img)
        sp = metrics.compute_ssim_psnr(img, img)
        self.assertLess(flip_s["mean"], 1e-4)
        self.assertAlmostEqual(sp["ssim_luma"], 1.0, places=5)
        self.assertIsNone(sp["psnr_srgb_db"])
        self.assertTrue(sp["identical_pixels"])
        self.assertEqual(magma.shape, (128, 128, 3))

    def test_catches_wrong_exposure(self) -> None:
        ref = make_synthetic_scene()
        # +1 EV exposure error in linear light
        ref_lin = metrics.srgb_to_linear(ref)
        bad_lin = np.clip(ref_lin * 2.0, 0.0, 1.0)
        bad = np.where(bad_lin <= 0.0031308, bad_lin * 12.92, 1.055 * (bad_lin ** (1.0 / 2.4)) - 0.055).astype(np.float32)
        flip_s, _, _ = metrics.compute_flip(ref, bad)
        sp = metrics.compute_ssim_psnr(ref, bad)
        self.assertGreater(flip_s["mean"], 0.20)
        self.assertLess(sp["psnr_srgb_db"], 22.0)
        self.assertGreater(sp["linear_luma_ratio"], 1.5)

    def test_catches_missing_shadows(self) -> None:
        ref = make_synthetic_scene()
        no_shadow = ref.copy()
        h, w = ref.shape[:2]
        y, x = np.mgrid[0:h, 0:w]
        mask_shadow = (x > w * 0.35) & (x < w * 0.75) & (y > h * 0.65) & (y < h * 0.85)
        no_shadow[mask_shadow] = np.clip(no_shadow[mask_shadow] / 0.22, 0.0, 1.0)
        flip_s, _, _ = metrics.compute_flip(ref, no_shadow)
        sp = metrics.compute_ssim_psnr(ref, no_shadow)
        self.assertGreater(flip_s["mean"], 0.04)
        self.assertGreater(flip_s["p95"], 0.35)
        self.assertLess(sp["psnr_srgb_db"], 26.0)

    def test_catches_shifted_camera(self) -> None:
        ref = make_synthetic_scene()
        shifted = np.roll(ref, shift=6, axis=1)
        flip_s, _, _ = metrics.compute_flip(ref, shifted)
        sp = metrics.compute_ssim_psnr(ref, shifted)
        self.assertGreater(flip_s["mean"], 0.08)
        self.assertLess(sp["ssim_luma"], 0.90)

    def test_temporal_stability_detects_flicker(self) -> None:
        base = make_synthetic_scene(64, 64)
        with tempfile.TemporaryDirectory() as tmp:
            td = Path(tmp)
            # Clean static frames
            for i in range(6):
                Image.fromarray((base * 255).astype(np.uint8)).save(td / f"static_{i:02d}.png")
            # Flickering settle frames (+/- 6/255 alternating)
            for i in range(8):
                delta = (6.0 / 255.0) if (i % 2 == 0) else (-6.0 / 255.0)
                f = np.clip(base + delta, 0.0, 1.0)
                Image.fromarray((f * 255).astype(np.uint8)).save(td / f"settle_{i:02d}.png")

            st = metrics.compute_temporal_stability(td)
            self.assertAlmostEqual(st["static_mean_abs_diff_8bit"], 0.0, places=4)
            self.assertGreater(st["post_move_settled_mean_abs_diff_8bit"], 8.0)
            self.assertGreater(st["post_move_settled_flicker_pct_gt2"], 90.0)
            self.assertFalse(st["settled_within_abs_threshold"])
            self.assertIsNone(st["frames_to_settle"])
            self.assertEqual(len(st["static_frame_hashes"]), 6)
            self.assertEqual(len(st["settle_frame_hashes"]), 8)

    def test_score_subcommand_writes_heatmap_and_result_json(self) -> None:
        import json
        import refcompare

        ref = make_synthetic_scene(64, 64)
        cand = np.roll(ref, shift=4, axis=1)
        with tempfile.TemporaryDirectory() as tmp:
            td = Path(tmp)
            ref_p = td / "ref.png"
            cand_p = td / "unreal.png"
            out_d = td / "out"
            Image.fromarray((ref * 255).astype(np.uint8)).save(ref_p)
            Image.fromarray((cand * 255).astype(np.uint8)).save(cand_p)
            rc = refcompare.main([
                "score",
                "--reference", str(ref_p),
                "--candidate", str(cand_p),
                "--out-dir", str(out_d),
            ])
            self.assertEqual(rc, 0)
            self.assertTrue((out_d / "error_heatmap.png").is_file())
            self.assertTrue((out_d / "result.json").is_file())
            doc = json.loads((out_d / "result.json").read_text(encoding="utf-8"))
            self.assertEqual(doc["schema"], "aether.refcompare/1")
            self.assertGreater(doc["metrics"]["flip"]["mean"], 0.05)
            self.assertLess(doc["metrics"]["ssim_luma"], 0.95)


if __name__ == "__main__":
    unittest.main()
