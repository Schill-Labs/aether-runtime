# Classic Sponza preview

The test level uses the classic Crytek Sponza interior from the Khronos glTF Sample Assets collection.
The glTF preserves authored orientation, scale, UVs, MikkTSpace tangents, texture bindings, and masked materials.
The source has no cameras or lights. Aether supplies the entrance camera, traversal, and a daylight courtyard lighting preset.

Run these commands from the engine root.

    npm ci
    npm run build
    node scripts/prepare-sponza.mjs
    npm run preview -- --host 127.0.0.1 --outDir target/sponza-preview

[Open the local Sponza preview](http://127.0.0.1:3847/?scene=sponza).
The prepared preview also lists the scene through the agent API. Fly through it with the normal keyboard, mouse, or controller controls.

Preparation copies the built app into the ignored target/sponza-preview directory and verifies every third-party file against scripts/sponza-assets.json.
Pass a local directory with previously downloaded originals as the first argument to reuse it as a cache.
The regular dist and Apple bundles exclude the preview assets.

## Attribution

Crytek, © 2016, with the original Sponza by Marko Dabrovic, the revised atrium by Frank Meinl, OBJ fixes by Morgan McGuire, and PBR textures by Alexandre Pestana.
See the [pinned Khronos model and credits](https://github.com/KhronosGroup/glTF-Sample-Assets/tree/e124e8d8d7330a5372bc2b4d00d39a4a9d7997ea/Models/Sponza) and [Crytek's sample page](https://www.cryengine.com/marketplace/product/crytek/sponza-sample-scene).
The model and textures are covered by the [CRYENGINE Limited License Agreement](https://www.cryengine.com/ce-terms).
Khronos licenses the model metadata as CC BY 4.0. The prepared copy includes its upstream README and notices.

## GPU traversal

Run against the prepared directory with hardware-accelerated Chrome.

    node scripts/bench-browser.mjs <evidence-directory> target/sponza-preview --sponza
