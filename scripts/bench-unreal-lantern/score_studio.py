"""Compare the same opaque surfaces against the converged 1,024-spp path trace."""
import hashlib
import json
from pathlib import Path
import sys

import numpy as np
import OpenEXR
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "bench-photoreal-reference"))
from compare import read_hdr, read_png, score, score_hdr


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def main(project, aether):
    receipt = json.loads((project / "Logs/common-display-receipt.json").read_text())
    regions = json.loads(Path(__file__).with_name("reference-regions.json").read_text())
    width, height = regions["extent"]
    reference = "PathConverged"
    names = ("Lumen", "PathReference", reference)
    raw_paths = {k: project / "Images" / k / f"{k}.0000.exr" for k in names}
    raw_paths["Aether"] = aether
    displays = {name: project / entry["path"] for name, entry in receipt["outputs"].items()}
    mask = np.ones((height, width), dtype=bool)
    for name, path in raw_paths.items():
        entry = receipt["outputs"][name]
        if digest(path) != entry["input_sha256"] or digest(displays[name]) != entry["sha256"]:
            raise ValueError(f"Raw and display capture receipt mismatch for {name}")
        if name == "Aether":
            alpha = np.memmap(path, dtype="<f2", mode="r", shape=(height, width, 4))[:, :, 3]
            mask &= alpha == 1.0
        else:
            with OpenEXR.File(str(path), separate_channels=True) as image:
                mask &= image.channels()["A"].pixels == 1.0
            with Image.open(path.with_suffix(".png")) as image:
                mask &= np.asarray(image.getchannel("A")) == 255
    mask_path = project / "Images/Display/common-opaque.png"
    Image.fromarray(mask.astype(np.uint8) * 255).save(mask_path)
    hdr = {k: read_hdr(path, (width, height), mask) for k, path in raw_paths.items()}
    rgb = {k: read_png(path, mask) for k, path in displays.items()}
    report = {"extent": [width, height], "mask_sha256": digest(mask_path),
              "display": receipt, "measurements": {}}
    for region in ("full_frame", "model_and_fittings", "ground_contact"):
        x, y, w, h = regions[region]
        box = np.s_[y:y+h, x:x+w]
        results = {}
        for name in ("Aether", "Lumen", "PathReference"):
            results[name] = {"display": score(rgb[reference][box], rgb[name][box], mask[box]),
                             "hdr": score_hdr(hdr[reference][box], hdr[name][box], mask[box])}
        report["measurements"][region] = {"crop_xywh": regions[region], "results": results}
    (project / "Logs/studio-quality.json").write_text(json.dumps(report, indent=2, allow_nan=False) + "\n")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
