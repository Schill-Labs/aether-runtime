import tempfile
import unittest
from pathlib import Path

import OpenEXR

import numpy as np

from compare import read_hdr, score, score_hdr


class ReferenceTest(unittest.TestCase):
    def test_alignment_and_exposure(self):
        ramp = np.linspace(0, 1, 32, dtype=np.float32)
        ref = np.broadcast_to(ramp[None, :, None], (24, 32, 3))
        exact = score(ref, ref)
        self.assertEqual(exact["display_luma_ssim"], 1)
        self.assertIsNone(exact["linear_display_rgb_psnr_db"])
        for changed in (ref * 0.8, np.roll(ref, 8, axis=1)):
            stats = score(ref, changed)
            self.assertLess(stats["display_luma_ssim"], 0.99)
            self.assertGreater(stats["linear_display_rgb_rmse"], 0.05)
        with self.assertRaises(ValueError):
            score(ref, ref[:, :-1])

    def test_scene_linear_exr_matches_half_float_and_detects_clipping(self):
        rgb = np.zeros((16, 24, 3), dtype=np.float16)
        rgb[4:8, 3:6] = [0.25, 2.0, 4.0]
        with tempfile.TemporaryDirectory() as directory:
            directory = Path(directory)
            exr = directory / "reference.exr"
            raw = directory / "render.rgba16f"
            with OpenEXR.File({}, {"RGB": rgb}) as image:
                image.write(str(exr))
            rgba = np.ones((16, 24, 4), dtype="<f2")
            rgba[:, :, :3] = rgb
            rgba.tofile(raw)
            reference = read_hdr(exr, None)
            rendered = read_hdr(raw, (24, 16))
            self.assertTrue(score_hdr(reference, rendered)["identical_pixels"])
            clipped = score_hdr(reference, np.minimum(rendered, 1.0))
            self.assertEqual(clipped["reference_pixels_above_one"], 12)
            self.assertEqual(clipped["candidate_pixels_above_one"], 0)
            self.assertGreater(clipped["linear_scene_rgb_rmse"], 0.0)
            with self.assertRaises(ValueError):
                read_hdr(raw, (12, 16))
            rgba[0, 0, 1] = np.nan
            rgba.tofile(raw)
            with self.assertRaises(ValueError):
                read_hdr(raw, (24, 16))
