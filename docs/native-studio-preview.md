# Native Windows studio preview

Run the existing Direct3D 12 presentation host with the studio scene.

```powershell
cargo run --locked -p aether-host --example dx12_present -- --studio
```

The preview loads the studio manifest and Lantern GLB from `assets` beside the
executable, or from the checkout's `public` directory for development.
Use `--studio-assets DIR` with `--studio` to select a different asset directory.
Close the window to exit. `--frames COUNT` bounds automated runs.

The presentation is 1280 x 720. It uses the browser fixture's 40-degree vertical
field of view, eye, target, and model transform. The importer applies the glTF
node hierarchy to the body, chain, and lamp. All three authored primitives use
the same material and occupy one indexed draw. Three shared GPU textures supply
base color, metallic-roughness, and emissive data. The authored Radiance HDR
lights the model with cosine-weighted diffuse irradiance and GGX-prefiltered
reflections. Fresnel weights the reflected light before tone mapping. The
browser scene also uses a normal map and baked ground visibility.

## Portable package

```powershell
$env:CARGO_TARGET_DIR = 'target/studio-portable'
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release --locked -p aether-host --example dx12_present
python scripts/package-native-studio.py target/studio-portable/release/examples/dx12_present.exe evidence/portable
```

Extract `AetherStudio-Windows-x64.zip`. Double-click
`Launch Aether Studio.cmd` for the Lantern scene or `Play Orb Rush.cmd`
for the DX12 game. The archive includes the Windows x64 executable, manifest,
Lantern GLB, the HDR panorama, and attribution. Orb Rush uses WASD to move.

The same executable can open the
[Vulkan ray-shadow game](native-ray-shadows.md) using CLI flags.

## MikeTest verification

```powershell
cargo test --locked -p aether-host --lib
cargo test --locked -p aether-host --example dx12_present
cargo run --locked -p aether-host --example textured_studio -- vulkan evidence/studio-full/vulkan
cargo run --locked -p aether-host --example textured_studio -- dx12 evidence/studio-full/dx12
```

The scene test checks transformed vertices and index ranges for each primitive.
A 240-present preview ran on MikeTest's RTX 5060 Ti in its Windows desktop
session. Before mipmap generation, the full fixture produced 62,287 changed RGB
pixels against a white map and 62,283 against constant UVs on both Vulkan and
DX12 at 1280 x 720. The threshold was at least three codes in one channel.
The headless images, desktop capture, and receipts are under
`evidence/aether-native-studio-full` on MikeTest.


The package built from `96db926` ran from a fresh extraction with spaces
in the path and with the temporary directory as its working directory.
The Studio and Orb Rush launchers opened their DX12 windows. The explicit
12° finite-sun command opened Orb Rush on Vulkan. Each presented 240 frames
at 1280 x 720 on the RTX 5060 Ti and exited with code 0. The Studio receipt
records three authored Lantern textures bound to its indexed draw.

The archive is `releases/windows/96db926/AetherStudio-Windows-x64.zip` on
MikeTest. SHA-256
`793f075f8ecbab5345b622d460fb371f06eb11693e7fa776f3f767947fbb50cc`.
The static CRT build's import table contains Windows system DLLs. Its live
module lists record Windows and installed GPU-driver DLLs. The launch and
dependency receipts are under `evidence/aether-native-studio-materials-package`.

## Native HDR environment verification

```powershell
cargo run --release --locked -p aether-host --example dx12_present -- --studio --environment-yaw-deg 60
cargo run --release --locked -p aether-host --example textured_studio -- vulkan evidence/hdr/vulkan --hdr
cargo run --release --locked -p aether-host --example textured_studio -- dx12 evidence/hdr/dx12 --hdr
```

The renderer loads the 2048 x 1024 Radiance panorama in linear light. It
builds a 32-pixel diffuse cube and a reflection cube with eight mips starting at
128 pixels per face. Rotation and intensity change shader sampling without
rebaking the cubes. Studio uses the manifest intensity and a solid backdrop.

Both RTX 5060 Ti backends passed independent +Z, yaw +90°, north, and south
color controls. They reproduced known 2.0 linear radiance, uniform diffuse and
rough-reflection energy, and half intensity within three 8-bit codes. At
1280 x 720, +60° changed 58,602 Vulkan pixels and 58,584 DX12 pixels by at
least three codes. Zero intensity changed 61,773 and 61,775 respectively.
The native DX12 window also presented 180 frames with the authored map and
+60° in its receipt.

| API | Analytic median GPU frame | HDR median GPU frame | Analytic P95 | HDR P95 |
| --- | ---: | ---: | ---: | ---: |
| Vulkan | 0.0271 ms | 0.0271 ms | 0.0362 ms | 0.0360 ms |
| Direct3D 12 | 0.0241 ms | 0.0248 ms | 0.0251 ms | 0.0257 ms |

These timestamps cover the fixed Studio draw and post pass. Each case has three
120-frame runs after 30 warm-up frames. Panorama import and GPU convolution
occur before timing. MikeTest retains both backends' reports and PNGs under
`evidence/aether-native-hdr-ibl`.
