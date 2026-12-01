"""Compare matched sRGB PNGs or scene-linear Rec.709 EXR / RGBA16F captures."""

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


def read_hdr(path, extent):
    if path.suffix.lower() == ".rgba16f":
        if extent is None or min(extent) <= 0:
            raise ValueError("Tightly packed RGBA16F captures require --hdr-extent WIDTH HEIGHT")
        w, h = extent
        if path.stat().st_size != w * h * 8:
            raise ValueError(f"Unexpected byte count for {path}")
        rgb = np.fromfile(path, dtype="<f2").reshape(h, w, 4)[:, :, :3]
    elif path.suffix.lower() == ".exr":
        import OpenEXR
        with OpenEXR.File(str(path), separate_channels=True) as image:
            if len(image.parts) != 1:
                raise ValueError("Select one RGB layer before comparing a multipart EXR")
            header = image.header()
            if not np.array_equal(header["dataWindow"], header["displayWindow"]):
                raise ValueError("EXR data and display windows must cover the same region")
            chroma = header.get("chromaticities")
            if chroma is not None and not np.allclose(chroma, (0.64, 0.33, 0.30, 0.60, 0.15, 0.06, 0.3127, 0.329), atol=0.001):
                raise ValueError("Convert the EXR primaries to linear Rec.709 before comparison")
            rgb = np.stack([image.channels()[c].pixels for c in "RGB"], axis=-1)
        if extent and tuple(extent) != (rgb.shape[1], rgb.shape[0]):
            raise ValueError("EXR dimensions differ from --hdr-extent")
    else:
        raise ValueError("Scene-linear inputs must be EXR or tightly packed RGBA16F")
    if rgb.ndim != 3 or rgb.shape[-1] != 3 or not np.isfinite(rgb).all():
        raise ValueError(f"{path} contains invalid scene-linear RGB samples")
    return np.asarray(rgb, dtype=np.float32)


def score_hdr(reference, candidate):
    difference = reference.astype(np.float64) - candidate
    weights = np.array([0.2126, 0.7152, 0.0722])
    def log_luminance(rgb):
        return np.log2(1.0 + np.maximum(rgb @ weights, 0.0))
    return {
        "linear_scene_rgb_rmse": float(np.sqrt(np.mean(difference ** 2))),
        "linear_scene_rgb_mae": float(np.mean(np.abs(difference))),
        "linear_scene_rgb_p99_absolute_error": float(np.quantile(np.abs(difference), 0.99)),
        "log2_one_plus_luminance_mae": float(np.mean(np.abs(log_luminance(reference) - log_luminance(candidate)))),
        "reference_pixels_above_one": int(np.count_nonzero(reference.max(axis=2) > 1.0)),
        "candidate_pixels_above_one": int(np.count_nonzero(candidate.max(axis=2) > 1.0)),
        "identical_pixels": bool(np.array_equal(reference, candidate)),
    }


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
    parser.add_argument("--linear-rec709", action="store_true",
                        help="Score scene-linear Rec.709 RGB before display transforms, using the same exposure and top-down row order")
    parser.add_argument("--hdr-extent", nargs=2, type=int, metavar=("WIDTH", "HEIGHT"))
    args = parser.parse_args()
    if args.hdr_extent and not args.linear_rec709:
        parser.error("--hdr-extent requires --linear-rec709")
    paths = (args.reference, args.candidate)
    if args.linear_rec709:
        reference, candidate = (read_hdr(p, args.hdr_extent) for p in paths)
    else:
        reference, candidate = map(read_png, paths)
    if reference.shape != candidate.shape:
        parser.error("Capture dimensions differ")
    h, w = reference.shape[:2]
    x, y, width, height = args.crop or (0, 0, w, h)
    if min(x, y) < 0 or min(width, height) < (1 if args.linear_rec709 else 11) or x + width > w or y + height > h:
        parser.error("The crop must fit both captures and the selected metric window")
    region = np.s_[y:y + height, x:x + width]
    metric = score_hdr if args.linear_rec709 else score
    result = metric(reference[region], candidate[region])
    result.update(dimensions=[w, h], crop_xywh=[x, y, width, height])
    for key in ("reference", "candidate"):
        path = getattr(args, key)
        with path.open("rb") as source:
            result[key] = {"file": path.name, "sha256": hashlib.file_digest(source, "sha256").hexdigest()}
    print(json.dumps(result, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
