import json
import sys
from pathlib import Path

import numpy as np
import OpenEXR

base = Path(sys.argv[1]).resolve()

def read_opaque(preset):
    path = base / "Images" / preset / f"{preset}.0000.exr"
    with OpenEXR.File(str(path), separate_channels=True) as frame:
        channels = frame.channels()
        rgb = np.stack([channels[c].pixels for c in "RGB"], axis=-1).astype(np.float64)
        alpha = channels["A"].pixels.astype(np.float64)
    assert rgb.shape == (720, 1280, 3)
    assert np.isfinite(rgb).all() and np.isfinite(alpha).all()
    assert alpha.min() == 0 and alpha.max() == 1
    return rgb, alpha

coarse, a = read_opaque("PathReference")
fine, b = read_opaque("PathConverged")
each_opaque = [int((value == 1).sum()) for value in (a, b)]
mask = (a == 1) & (b == 1)
delta = coarse[mask] - fine[mask]
error = np.sqrt(np.mean(delta ** 2))
luma = delta @ np.array([0.2126, 0.7152, 0.0722])
receipt = {
    "sample_counts": [64, 1024],
    "color_space": "untone-mapped linear sRGB",
    "alpha_range": [[float(value.min()), float(value.max())] for value in (a, b)],
    "alpha_opaque_each": each_opaque,
    "alpha_intersection_fully_opaque_pixels": int(mask.sum()),
    "linear_rgb_rmse_64_vs_1024": float(error),
    "linear_rgb_mae_64_vs_1024": float(np.mean(np.abs(delta))),
    "linear_luma_signed_mean_64_minus_1024": float(np.mean(luma)),
    "linear_luma_p95_absolute_delta": float(np.percentile(np.abs(luma), 95)),
}
(base / "Logs/convergence-measurement.json").write_text(json.dumps(receipt, indent=2)+"\n", encoding="utf-8")
print(json.dumps(receipt))
