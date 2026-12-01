from hashlib import file_digest
import json
from pathlib import Path
import sys

import numpy as np
import OpenEXR
from PIL import Image

base = Path(sys.argv[1]).resolve()
aether = Path(sys.argv[2]).resolve()
aether_rgb = np.fromfile(aether, dtype="<f2").reshape(720, 1280, 4)[:, :, :3].astype(np.float32)
backdrop = aether_rgb[0, 0]
assert np.allclose(aether_rgb[:100, :200], backdrop, rtol=0, atol=0.0002)

# Three 0.187.0 ACESFilmicToneMapping, using its column-major matrices.
aces_input = np.array([
    [0.59719, 0.07600, 0.02840],
    [0.35458, 0.90834, 0.13383],
    [0.04823, 0.01566, 0.83777],
], dtype=np.float32)
aces_output = np.array([
    [1.60475, -0.10208, -0.00327],
    [-0.53108, 1.10813, -0.07276],
    [-0.07367, -0.00605, 1.07602],
], dtype=np.float32)

def display(rgb):
    rgb = (rgb / 0.6) @ aces_input
    fitted = (rgb * (rgb + 0.0245786) - 0.000090537) / (
        rgb * (0.983729 * rgb + 0.4329510) + 0.238081
    )
    rgb = np.clip(fitted @ aces_output, 0, 1)
    encoded = np.where(rgb <= 0.0031308, 12.92 * rgb, 1.055 * rgb ** (1 / 2.4) - 0.055)
    return np.rint(encoded * 255).astype(np.uint8)

def read_unreal(preset):
    path = base / "Images" / preset / f"{preset}.0000.exr"
    with OpenEXR.File(str(path), separate_channels=True) as frame:
        channels = frame.channels()
        rgb = np.stack([channels[c].pixels for c in "RGB"], axis=-1).astype(np.float32)
        coverage = channels["A"].pixels.astype(np.float32)
        assert np.isfinite(rgb).all() and np.isfinite(coverage).all()
        rgb[coverage == 0] = 0
        # EXR color is treated as associated alpha at partially covered edges.
        # Comparison statistics should exclude all partial coverage.
        rgb += (1 - np.clip(coverage, 0, 1)[..., None]) * backdrop
    return path, rgb

output = base / "Images/Display"
output.mkdir(exist_ok=True)
receipt = {
    "aether_input": str(aether),
    "tonemapper": "Three.js 0.187.0 ACESFilmicToneMapping, exposure 1.0, then sRGB",
    "linear_background_rgb": backdrop.tolist(),
    "display_background_rgb": display(backdrop).tolist(),
    "partial_coverage": "UE EXR RGB treated as associated alpha for display only",
    "outputs": {},
}
for label, source, rgb in [("Aether", aether, aether_rgb)] + [
    (preset, *read_unreal(preset)) for preset in ("Lumen", "PathReference", "PathConverged")
]:
    path = output / f"{label}-common-aces.png"
    Image.fromarray(display(rgb)).save(path)
    with source.open("rb") as file:
        source_hash = file_digest(file, "sha256").hexdigest()
    with path.open("rb") as file:
        receipt["outputs"][label] = {
            "input_sha256": source_hash,
            "path": path.relative_to(base).as_posix(),
            "sha256": file_digest(file, "sha256").hexdigest(),
        }

(base / "Logs/common-display-receipt.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
print(json.dumps(receipt))
