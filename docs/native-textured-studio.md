# Native studio base color

See the [native studio preview](native-studio-preview.md) for the full Lantern and Windows launcher.

The native indexed PBR pass accepts an optional opaque base-color map per draw.
It multiplies the existing linear base-color factor by sampled sRGB RGB.
Each draw without a map samples a shared white texture. A supplied map requires
one finite UV per vertex and exactly four bytes per texel.

The fixture uses the browser studio's Lantern GLB, including its authored node
transforms, manifest model transform, and camera. The native shader uses sRGB
base-color and emissive maps, plus linear metallic-roughness data. It multiplies
the green roughness and blue metallic channels by the authored factors. The
emissive sample multiplies the linear emissive factor before tone mapping.
Absent maps multiply by one, and repeated uses of the same source and transfer
function reuse a single upload. The
[native studio preview](native-studio-preview.md) also loads the authored HDR.
The browser studio additionally uses baked ground visibility.

The transfer functions and channel assignments follow the
[glTF 2.0 material specification](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#materials).

Material mipmaps are generated on the GPU when a texture is uploaded. Each level integrates its source footprint in linear light, including fractional source texels for odd dimensions. The hardware regression reduces a 5 by 3 sRGB texture to one pixel. Its differently colored outer edges survive and the middle-gray channel stays at its input intensity.

## Reproduce on a hardware adapter

```powershell
cargo test --locked -p aether-render --lib texture_requires_exact_uv_and_pixel_counts
cargo test --locked -p aether-render --lib odd_srgb_mip_preserves_linear_edge_energy -- --ignored
cargo test --locked -p aether-host --lib lantern_parts_keep_authored_transforms_and_share_the_color_map
cargo run --locked -p aether-host --example textured_studio -- vulkan evidence/studio-check/vulkan
cargo run --locked -p aether-host --example textured_studio -- dx12 evidence/studio-check/dx12
```

The first test used the Lantern body before mipmap generation was added. MikeTest's
RTX 5060 Ti rendered it at 640 x 360 on Vulkan and DX12 with NVIDIA driver 596.49. In each run, 14,043 RGB pixels changed by at least three codes versus the
white fallback and 14,041 versus constant UVs. The missing map matched the old
indexed path byte-for-byte. Missing UVs were rejected without changing the
previous draw. Zeroing texture alpha left the opaque capture identical.

The evidence directories contain both PNGs and the adapter receipt for each API.
Both base-color PNGs have SHA-256
`c38cbb4716125512cf8ac1526f3fbd12537d8206329b4c8ade1f4cf34ada1244`.
The source [studio manifest](../public/scenes/photoreal_studio.json) identifies the
fixture and its [glTF material rules](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#materials)
define the base-color transfer function and opaque alpha.

## Authored material verification

At 1280 x 720, the RTX 5060 Ti Vulkan and DX12 probes each found 61,642
RGB pixels at least three codes different when replacing the metallic-roughness
map with neutral white. Setting the emissive map to black changed 2,839 pixels.
Linear G/B and sRGB emissive controls agreed with direct material factors
within that threshold. The probes also check white fallback, missing UV
rejection, opaque alpha, and one upload per shared source and transfer function.

Reports and five captures per API are in `evidence/aether-native-lantern-materials`
on MikeTest.


## Tangent-space normal mapping

The native Studio imports the Lantern's signed tangent at each vertex, samples
its normal map as linear RGB, and applies the author's scale to tangent-space
X and Y. The same shading normal drives direct and environment lighting. The
geometric normal still controls the ray origin and surface orientation.
The scale and UV rules follow the
[glTF normal texture schema](https://raw.githubusercontent.com/KhronosGroup/glTF/main/specification/2.0/schema/material.normalTextureInfo.schema.json).

```powershell
cargo run --release --locked -p aether-host --example textured_studio -- vulkan evidence/normal/vulkan --normal
cargo run --release --locked -p aether-host --example textured_studio -- dx12 evidence/normal/dx12 --normal
```

Both MikeTest RTX 5060 Ti backends matched the independently calculated
geometric normals exactly in four pixel controls. The controls cover positive
and negative tangent handedness, a rotated and scaled frame, and zero strength.
The real 2048 x 2048 map changed 13,842 Vulkan pixels and 13,781 Direct3D 12
pixels at a threshold of three 8-bit codes when tested against geometric
normals on the same 1280 x 720 view. Native DX12 Studio presented 180 frames
with 4,145 authored tangents and four GPU texture uploads. The Vulkan
finite-sun ray-query fixture also passed.

Each API recorded 360 frame timestamps with the authored normal map and HDR
enabled. MikeTest preserves the images, reports, and timestamp rows under
`evidence/aether-native-normal-maps`.
