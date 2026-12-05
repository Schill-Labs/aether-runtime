# Binary FBX

Headless and cloud runs read binary FBX in-process. `crates/aether-fbx` parses the Kaydara node record for versions 7.1 through 7.7 (file versions 7100–7700). Versions below 7500 use 32-bit offsets. 7500 and newer use 64-bit offsets. Array encoding `0` is raw little-endian. Encoding `1` is a zlib wrapper, inflated with `flate2` (already in `Cargo.lock`).

ASCII FBX stays on the existing scanner in `asset_import`. USD still goes through headless Blender.

## What comes out

`aether_fbx::parse` returns an `FbxScene`:

- Mesh geometry is triangulated. One vertex is emitted per polygon corner so hard normals and extra UV sets stay attached to the corner that authored them. A static mesh is baked into scene space with the model's world transform (parent chain, pre/post rotation, pivots, and `InheritType`). A skinned mesh stays mesh-local so inverse binds match the bind pose.
- Normals, UV sets, and tangents (xyz plus handedness) when those layers exist. A missing normal layer is filled with smooth normals. Tangents are omitted when the file has none.
- Polygon material indices, and the same index on each triangle of that polygon.
- Model hierarchy with the FBX local formula `T * Roff * Rp * Rpre * R * Rpost^-1 * Rp^-1 * Soff * Sp * S * Sp^-1`. Pre- and post-rotation are XYZ. `Lcl Rotation` uses `RotationOrder` 0–5 (XYZ, XZY, YZX, YXZ, ZXY, ZYX). Order 6 (spherical) is evaluated as XYZ. `InheritType` is `0` RrSs (parent scale before the child rotation), `1` RSrs (full matrix product), or `2` Rrs (parent scale does not affect the child). The default is RrSs.
- Phong and Lambert materials. Phong shininess becomes roughness `sqrt(2 / (shininess + 2))`. Metallic is specular luminance times the reflection or specular factor. Lambert is roughness 1 and metallic 0. Texture nodes contribute a file path (`RelativeFilename`, else `FileName`). The file is not opened.
- Skin clusters: control-point indices, authored weights, and bind matrices. The scene also builds a joint list (limb, root, and null ancestors) with inverse-bind matrices so rest skinning is identity in mesh-local space. At most four influences are kept, then renormalized.
- Animation stacks sampled at the union of their key times. Cubic keys use the key values and ignore tangent handles. A later layer replaces the same node and property.

## Units and up axis

`UnitScaleFactor` is centimetres per file unit. Positions, pivots, and translations are multiplied by `UnitScaleFactor / 100`, so a Mixamo file (factor 1, centimetres) comes out in metres. Factor 100 is already metres.

`UpAxis` / `UpAxisSign` rotate the file into Y-up, right-handed, without flipping the hand:

| file up | positive sign maps `(x, y, z)` to |
|---|---|
| Y | `(x, y, z)` |
| Z | `(x, z, -y)` |
| X | `(-y, x, z)` |

A negative sign flips that up axis and one other axis so the determinant stays +1. The same basis converts directions and conjugates node and bind matrices. `FrontAxis` and `CoordAxis` are not read; X stays X when Z-up becomes Y-up.

`import_asset` does not apply the project preset's up axis to `fbx_binary` scenes, because this reader already emitted Y-up metres. A sidecar that says Z-up is recorded as `fbx_preset_up_axis_skipped` and does not rotate the mesh again. Preset scale still applies. Other formats still go through `apply_up_axis`.

## Import hook

For a file that starts with `Kaydara FBX Binary`, `asset_import` tries `aether-fbx` first. `FbxError::Unsupported` (anything outside 7.1–7.7) falls back to headless Blender. Truncation, a bad node, or a zlib failure returns `AE-IMP-0610`, `AE-IMP-0611`, or `AE-IMP-0613` and does not launch Blender. Those four codes live in the `FBX_BINARY_CODES` block in `aether-diag`. A file with no mesh still reports `AE-IMP-0602`.

The host copies those vertices onto `ImportedPart`. A translated or rotated static mesh lands where the DCC placed it. Skinned joints and clips are copied, and the skinned vertices stay in mesh-local bind space.

## Not in this reader

NURBS, lines, and blend shapes are skipped. Embedded media is not decoded. Rotation order 6 (spherical) is evaluated as XYZ. Layer blend weights are last-wins, not additive. USD is unchanged.
