"""Compare two opaque 8-bit sRGB PNGs produced with the same camera and display transform."""

import argparse
import hashlib
import io
import json
from pathlib import Path

import numpy as np
from PIL import Image, ImageCms
from skimage.metrics import structural_similarity


def read_png(path):
    with Image.open(path) as image:
        if image.format != "PNG" or image.mode not in ("RGB", "RGBA"):
            raise ValueError(f"{path} must be an RGB or opaque RGBA PNG")
        # Pillow downconverts 16-bit RGB PNGs during decode.
        with path.open("rb") as source:
            header = source.read(25)
        if header[24] != 8:
            raise ValueError(f"{path} must contain 8-bit channels")
        if image.mode == "RGBA" or "transparency" in image.info:
            if image.convert("RGBA").getchannel("A").getextrema() != (255, 255):
                raise ValueError(f"{path} contains uncomposited pixels")
        rgb = image.convert("RGB")
        if profile := image.info.get("icc_profile"):
            rgb = ImageCms.profileToProfile(rgb, ImageCms.ImageCmsProfile(io.BytesIO(profile)),
                                            ImageCms.createProfile("sRGB"), outputMode="RGB")
        elif "srgb" not in image.info:
            if "gamma" in image.info and abs(image.info["gamma"] - 0.45455) > 0.001:
                raise ValueError(f"{path} declares a different transfer function")
            primaries = image.info.get("chromaticity")
            if primaries and not np.allclose(primaries, (0.3127, 0.329, 0.64, 0.33, 0.3, 0.6, 0.15, 0.06), atol=0.001):
                raise ValueError(f"{path} needs an ICC profile for conversion to sRGB")
        return np.asarray(rgb, dtype=np.float32) / 255.0


def linear_light(rgb):
    return np.where(rgb <= 0.04045, rgb / 12.92, ((rgb + 0.055) / 1.055) ** 2.4)


def score(reference, candidate):
    if reference.shape != candidate.shape:
        raise ValueError("Capture dimensions differ")
    if min(reference.shape[:2]) < 11:
        raise ValueError("The SSIM window requires at least 11 pixels on each side")
    weights = np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)
    difference = linear_light(reference) - linear_light(candidate)
    rmse = float(np.sqrt(np.mean(difference ** 2, dtype=np.float64)))
    ssim = structural_similarity(reference @ weights, candidate @ weights, data_range=1.0,
                                 gaussian_weights=True, sigma=1.5, use_sample_covariance=False)
    return {
        "display_luma_ssim": float(ssim),
        "linear_display_rgb_rmse": rmse,
        "linear_display_rgb_mae": float(np.mean(np.abs(difference), dtype=np.float64)),
        "linear_display_rgb_p99_absolute_error": float(np.quantile(np.abs(difference), 0.99)),
        "linear_display_rgb_psnr_db": float(-20.0 * np.log10(rmse)) if rmse else None,
        "identical_pixels": bool(np.array_equal(reference, candidate)),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--crop", nargs=4, type=int, metavar=("X", "Y", "WIDTH", "HEIGHT"))
    args = parser.parse_args()
    reference, candidate = map(read_png, (args.reference, args.candidate))
    if reference.shape != candidate.shape:
        parser.error("Capture dimensions differ")
    h, w = reference.shape[:2]
    x, y, width, height = args.crop or (0, 0, w, h)
    if min(x, y) < 0 or min(width, height) < 11 or x + width > w or y + height > h:
        parser.error("The crop must fit both captures and the 11-pixel SSIM window")
    region = np.s_[y:y + height, x:x + width]
    result = score(reference[region], candidate[region])
    result.update(dimensions=[w, h], crop_xywh=[x, y, width, height])
    for key in ("reference", "candidate"):
        path = getattr(args, key)
        with path.open("rb") as source:
            result[key] = {"file": path.name, "sha256": hashlib.file_digest(source, "sha256").hexdigest()}
    print(json.dumps(result, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
