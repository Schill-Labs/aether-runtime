import unittest

import numpy as np

from compare import score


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
