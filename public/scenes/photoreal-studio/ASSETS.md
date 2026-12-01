# Photoreal studio assets

The scene uses [the documented asset transform, camera, and lighting values](../photoreal_studio.json).
Aether renders the equirectangular HDRI at its authored yaw using Three.js image-based lighting.
The fixed exposure is 1. The baseline uses Three.js ACES Filmic, SMAA, and a solid backdrop.
The matte floor receives the HDRI and this fixture has no analytical lights.
A 256-by-256 static ambient occlusion map accounts for the Lantern blocking the HDR environment.
The bake projects the imported opaque triangles along 1,024 directions importance sampled using the HDR luminance and the Lambert cosine.
The renderer loads the baked linear R8 texels and scales the floor's indirect lighting in its PBR material.
The model material, including its emission, is unaffected in PNG and linear HDR captures.

Recreate the texture and metadata with `node scripts/bake-photoreal-ground.mjs` using Node.js 22.18 or later.
Pass `--check` to verify the current texture against the original asset hashes, scene transforms, floor dimensions, and sample count.
Build the app with `npm run build` and run `node scripts/capture-photoreal-studio.mjs <evidence-dir>` with hardware-accelerated Chrome to record the 1280-by-720 display and HDR frames.

## Lantern

Microsoft's Lantern from the Khronos Group glTF Sample Assets.
The asset is CC0-1.0. [Upstream licensing and trademark terms](Lantern-LICENSE.md).

- [Pinned GLB](https://raw.githubusercontent.com/KhronosGroup/glTF-Sample-Assets/e124e8d8d7330a5372bc2b4d00d39a4a9d7997ea/Models/Lantern/glTF-Binary/Lantern.glb)
- SHA-256: a79458c4b02d695187a952f23a63b8bf278e7bc3d316a3c2a314f2d6974181f1

## Studio Small 08

Sergej Majboroda's original 2K Radiance HDR image from Poly Haven, CC0-1.0.
[Asset page](https://polyhaven.com/a/studio_small_08) and [license](https://polyhaven.com/license).

- [2K HDR download](https://dl.polyhaven.org/file/ph-assets/HDRIs/hdr/2k/studio_small_08_2k.hdr)
- SHA-256: 6e677b7421f4a14f0844dece04243c4ab3f4bf1a05bf4bb79e29368b3ecc7746
