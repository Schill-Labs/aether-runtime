"""Package the Windows DX12 preview and its executable-relative studio assets."""
import argparse
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

ROOT = Path(__file__).resolve().parents[1]
NAME = "AetherStudio-Windows-x64"
LAUNCHER = """@echo off
"%~dp0AetherStudio.exe" --{scene} %*
set "aether_studio_exit=%errorlevel%"
if not "%aether_studio_exit%"=="0" pause
exit /b %aether_studio_exit%
"""
README = """Aether Studio | Native Windows x64 preview

Extract the ZIP. Double-click Launch Aether Studio.cmd to open the scene
preview, or Play Orb Rush.cmd to play the game with WASD.
Use a Windows display session and a Direct3D 12-capable GPU.
Close the preview window to exit.

This preview draws the Lantern GLB with opaque base color, metallic-roughness, normal,
and emissive maps using the authored camera, HDR environment, and floor visibility.
The Studio Small 08 panorama is by Sergej Majboroda, via Poly Haven, CC0-1.0.
See assets/scenes/photoreal-studio/ASSETS.md for the source and license.

Microsoft's Lantern is from Khronos Group glTF Sample Assets.
The asset is CC0-1.0. See assets/scenes/photoreal-studio/Lantern-LICENSE.md.
Source: https://github.com/KhronosGroup/glTF-Sample-Assets/tree/e124e8d8d7330a5372bc2b4d00d39a4a9d7997ea/Models/Lantern
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path, help="release dx12_present.exe")
    parser.add_argument("output_directory", type=Path)
    options = parser.parse_args()
    files = {"AetherStudio.exe": options.executable, **{
        asset: ROOT / asset for asset in ("LICENSE-MIT", "LICENSE-APACHE")
    }}
    for scene_file in (
        "scenes/photoreal_studio.json",
        "scenes/photoreal-studio/Lantern.glb",
        "scenes/photoreal-studio/Lantern-LICENSE.md",
        "scenes/photoreal-studio/studio_small_08_2k.hdr",
        "scenes/photoreal-studio/ground-visibility.r8",
        "scenes/photoreal-studio/ASSETS.md",
    ):
        files[f"assets/{scene_file}"] = ROOT / "public" / scene_file
    for path in files.values():
        if not path.is_file():
            parser.error(f"missing required file: {path}")

    output = options.output_directory / f"{NAME}.zip"
    output.parent.mkdir(parents=True, exist_ok=True)
    with ZipFile(output, "x", ZIP_DEFLATED) as archive:
        for name, path in files.items():
            archive.write(path, f"{NAME}/{name}")
        for title, scene in [("Launch Aether Studio", "studio"), ("Play Orb Rush", "orb-rush")]:
            launcher = LAUNCHER.format(scene=scene).replace("\n", "\r\n")
            archive.writestr(f"{NAME}/{title}.cmd", launcher)
        archive.writestr(f"{NAME}/README.txt", README.replace("\\n", "\\r\\n"))
    print(output)


if __name__ == "__main__":
    main()
