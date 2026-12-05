# Native USD Import (`aether-usd`)

Headless and cloud runs can import `.usd`, `.usda` (ASCII text), and `.usdc` (Crate binary) assets in-process via the pure-Rust workspace crate [`crates/aether-usd`](../crates/aether-usd), without requiring Blender.

`crates/aether-host/src/asset_import.rs` tries the native reader first on `"usd" | "usda" | "usdc"` and falls back to `transcode_via_blender` only when native parsing or extraction fails.

## Supported Features

### 1. USDA (Text) Parser
- `#usda 1.0` layer header and layer metadata: `upAxis`, `metersPerUnit`, `defaultPrim`, `subLayers` (with layer offsets), `startTimeCode`, `endTimeCode`, `timeCodesPerSecond`, `framesPerSecond`.
- Prim hierarchy: `def`, `over`, `class` specifiers; typed and untyped prims (`Xform`, `Mesh`, `Scope`, `Material`, `Shader`, `GeomSubset`, `SkelRoot`, `Skeleton`, `SkelAnimation`, etc.); `active = false` deactivation; `kind`.
- Attributes: scalar, tuple, 4x4 matrix, string/token/asset, typed arrays (`[]`), value blocks (`None`), attribute metadata (`interpolation`, `elementSize`), `.connect` paths, and `.timeSamples`.
- Relationships (`rel material:binding`, `material:binding:preview`, `material:binding:full`, `skel:skeleton`, `skel:animationSource`) including list-editing ops (`prepend`, `append`, `add`, `delete`, `reorder`).
- Transform ops (`xformOpOrder`): `xformOp:translate`, `xformOp:scale`, `xformOp:rotateX/Y/Z`, all six `xformOp:rotateXYZ..ZYX` Euler triples (applying the first named axis most locally per `UsdGeomXformOp`), `xformOp:orient` (`(real, i, j, k)` quaternion), `xformOp:transform` (row-vector `matrix4d`), `!invert!` prefixes, and `!resetXformStack!`.

### 2. Stage Composition (Basic LIVRPS)
- `subLayers` merged strongest-first under the root layer.
- Prim-level `variantSets` / `variants` selection, `inherits`, `references`, `payload` / `payloads`, and `specializes` with strongest-opinion-wins merging.
- Local file references (`@file.usda@`, `@file.usda@</PrimPath>`) and internal references (`</PrimPath>`), including defaultPrim fallback when no target prim path is specified.
- Internal SdfPath remapping when grafting a referenced subtree onto a mount prim path so internal material bindings and shader connections stay intact.
- Cycle and recursion-depth guards (`MAX_COMPOSITION_DEPTH = 32`).

### 3. Mesh Extraction
- `points`, `faceVertexCounts`, `faceVertexIndices`.
- N-gon triangulation via projected ear-clipping (handles both convex and concave polygons) with fan fallback for degenerate faces.
- `orientation = "leftHanded"` winding reversal and negative-determinant transform winding correction so output triangles are CCW right-handed.
- `doubleSided` flag.
- `normals` / `primvars:normals` (with optional `:indices`) across `constant`, `uniform`, `varying`, `vertex`, and `faceVarying` interpolations; smooth area-weighted normals synthesized per control point when unauthored.
- `primvars:st` (plus fallbacks `st0`, `UVMap`, `uv`, `map1`) with optional `:indices` across all interpolation modes. Vertices split only where seams differ.
- `primvars:displayColor` and `primvars:displayOpacity` (used as fallback material color/opacity when no `UsdPreviewSurface` material is bound).
- `GeomSubset` (`elementType = "face"`) material splits: each material-bound subset produces its own tightly indexed mesh part alongside any unbound default faces.

### 4. `UsdPreviewSurface` & `UsdUVTexture` Materials
- Resolves `material:binding:preview`, `material:binding`, and `material:binding:full` (with hierarchical inheritance down the prim tree).
- Extracts `diffuseColor`, `metallic`, `roughness`, `emissiveColor`, `opacity`, `opacityThreshold` (`alpha_cutoff`), `normal`, and `occlusion`.
- Follows `.connect` chains to `UsdUVTexture` (`inputs:file`) preserving the authoring layer's directory for relative path resolution and the connected output channel (`rgb`, `r`, `g`, `b`, `a`).
- In `aether-host`, decodes referenced local images with `decode_images_batch`, packs separate/ORM metallic, roughness, and occlusion textures into Aether's glTF-layout `metallic_roughness` RGBA slot (`R=occlusion, G=roughness, B=metallic`), folds separate opacity maps into base-color alpha, computes tangents when normal maps are present, and flips USD bottom-left `(s, t)` UVs to wgpu/glTF top-left `[s, 1.0 - t]`.

### 5. `UsdSkel` (Best-Effort)
- Extracts `SkelRoot` / `Skeleton` (`joints`, `bindTransforms`, `restTransforms`), mesh skinning primvars (`primvars:skel:jointIndices`, `primvars:skel:jointWeights`, `elementSize`, `primvars:skel:geomBindTransform`, top-4 influences renormalized), and `SkelAnimation` time-sampled `translations`, `rotations`, and `scales` clips.

### 6. Units & Coordinate Convention
- Output matches Aether's glTF / native FBX convention: **Y-up, right-handed, metres**.
- `metersPerUnit`: uses authored layer metadata, defaulting to `0.01` (centimetres) per OpenUSD `UsdGeomGetStageMetersPerUnit` when omitted.
- `upAxis`:
  - `"Y"` (default): `(x, y, z) -> (x, y, z)`
  - `"Z"`: `(x, y, z) -> (x, z, -y)` (`det = +1`)
  - `"X"`: `(x, y, z) -> (-y, x, z)` (`det = +1`)
- `aether-usd` returns authored USD `(s, t)` UVs; `aether-host/src/asset_import/usd_native.rs` flips V (`1.0 - t`) to match glTF/OBJ/wgpu top-left texture coordinates.

### 7. USDC (Crate Binary) Reader
- Pure-Rust reader for `PXR-USDC` crate versions `0.4.0` through `0.10.x` (no C++ OpenUSD SDK).
- Parses the 88-byte bootstrap header, TOC, `TOKENS`, `STRINGS`, `FIELDS`, `FIELDSETS`, `PATHS` (compressed tree with jump table), and `SPECS` sections.
- Supports `TfFastCompression` LZ4 (single-block and multi-chunk via `lz4_flex`), `Usd_IntegerCompression` (32-bit and 64-bit delta + 2-bit code streams), inlined and external `ValueRep` scalars/vectors/quaternions/matrices/arrays, `ListOp` headers, `TimeSamples`, and compressed floating-point arrays (`'i'` integral and `'t'` lookup-table encodings).
- Feeds the exact same `Layer` AST, composition engine, and scene extractor as USDA.

## Known Limits

- **`.usdz` archives**: Not natively supported because no `zip` crate is present in the workspace `Cargo.lock` (returns `UsdError::Unsupported`, allowing host fallback to Blender).
- **Composition edge cases**: Full OpenUSD `Pcp` features such as value clips (`UsdClipsAPI`), relocation arcs (`relocates`), layer time-offset/scale remapping on subLayers/references, and variant selections embedded inside USDC path specs (`{set=val}`) are not implemented.
- **Geometry types**: Only `Mesh` prims (polygon meshes) are triangulated; procedural primitives (`Cube`, `Sphere`, `Cylinder`, `Cone`, `Capsule`), `BasisCurves`, `Points`, `PointInstancer`, `NurbsPatch`, and Catmull-Clark subdivision smoothing (`subdivisionScheme`) are skipped or read as raw control cages.
- **Time-varying geometry & xforms**: Static meshes evaluate xformOps and mesh attributes at `startTimeCode` (or earliest timeSample / default value); vertex animation / morph targets (`BlendShape`) and non-skeletal object animation clips are not exported as runtime tracks.
- **Materials**: Only `UsdPreviewSurface` + `UsdUVTexture` are extracted; MaterialX (`ND_*`), Arnold/RenderMan/MDL shaders, and `UsdTransform2d` UV transform nodes are ignored.
- **USDC**: Crate versions `< 0.4.0` (uncompressed legacy `PATHS`) and exotic field types (`Spline`, `TimeCode` arrays) return `Unsupported` or are skipped; host falls back to Blender if available.
- **Import preset up-axis sidecar**: Like `fbx_binary` in PR #812, native USD already converts `upAxis` to Y-up metres; skipping a redundant Z-up `.aether.meta` preset rotation in `import_presets.rs` is left as a follow-up to avoid merge conflicts with PR #812.
