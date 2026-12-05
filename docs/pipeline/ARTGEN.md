# Art generation

`aether-artgen` turns a prompt or a concept image into a PBR material an agent can import. The crate is `crates/aether-artgen`. It does not cook, and it does not edit `asset_cook.rs`.

```text
aether-artgen material --from <image|prompt> [--style <profile>] --out <dir> [--json]
        [--seed <n>] [--size <px>] [--name <stem>] [--convention opengl|directx]
        [--provider procedural|grok|gemini] [--meters <m>] [--density <px/m>]
```

No arguments, or `--help`, prints that usage and exits 0.

`--from` is a PNG or PPM path when that file exists. A missing path with an image suffix is exit 2. Anything else is a prompt. JPEG is rejected: the lockfile has `png`, and no JPEG decoder.

## Exit codes

| code | when |
|---|---|
| 0 | The material was written and the diagnostic report has no errors. Warnings are allowed. |
| 1 | The report has an error: the image could not be read, the style JSON is bad, or `aether-validate` found an error. |
| 2 | Usage or IO: unknown flag, missing `--from` or `--out`, path missing, or a write failed. |

`--json` prints one `aether.artgen.v1` document. `report` is [`aether.diag.v1`](../diag/README.md). Field order is the struct order. `palette_deviation_before` and `palette_deviation_after` are `null` when no palette was applied.

## What it writes

| file | role |
|---|---|
| `T_<stem>.png` and `.ppm` | sRGB albedo. Sidecar preset `ui_texture`, `color_space` `srgb`. |
| `T_<stem>_N.png` and `.ppm` | Tangent normal. Preset `normal_map`, `srgb` false, `color_space` `linear`. |
| `T_<stem>_ORM.png` and `.ppm` | glTF ORM. R ambient occlusion, G roughness, B metallic, A 1. Preset `texture` with `srgb` false. |
| `T_<stem>_H.png` and `.ppm` | Height, linear. |
| `M_<stem>.mtl` | Wavefront material. Preset `material`. This is the file `aether-validate` treats as a material. |
| `M_<stem>.artgen.json` | `aether.material.v1`: map paths, ORM layout, mip hints, texel density. |
| `*.aether.meta` | Written with `AssetRegistry::write_meta_file` and `merge_caller_settings`. The asset id is `AssetId::deterministic_from_path`. |

Names match the validate pattern `^(SM\|SK\|T\|M\|A\|VO)_[A-Za-z0-9_]+$`.

OpenGL (the default) matches the visbuffer: `local = encoded * 2 - 1`, green is +bitangent, and `flip_green` is false so import does not flip it. DirectX stores `255 - green` and sets `flip_green` true and `channel_convention` `unreal`, which is the import flag that flips the source back to that OpenGL normal.

Mip hints follow cook, they do not write the chain. Level count is `min(floor(log2(max_side)) + 1, 12)`. Albedo mips are marked sRGB (cook averages those in linear). Normal, ORM, and height are linear (cook averages those in encoded space). The filter name is `box`, the 2×2 box `downsample_rgba8_mip` already runs.

Texel density: when `--size` is omitted, the side is the power of two of `--density` times `--meters`, clamped to 4..=2048. 2048 is the default `aether-validate` texture budget. `--size` wins.

## Derivation

1. Delight divides out a wrapped low-frequency luminance so a baked light ramp collapses, then the byte mean is fitted into 60..=200 (the validate albedo window is 30..=240).
2. Height is the high-frequency part of that luminance, biased to 0.5.
3. Normals are a Sobel of the height (`/ 8` so a unit ramp is slope 1), times `--` strength, wrapped so the map tiles.
4. AO is a horizon march of that height, eight directions.
5. Roughness tracks the high-frequency amplitude inside the style range, plus a seeded 8% variation so a flat source is not `AE-VAL-0304`. Metal is 0 or 255: low chroma and high luma, or the style override snapped at 0.5.
6. Tiling writes the same blend onto both sides of each edge, so the seam error is the mean absolute difference of those edges. `hist` then restores the pre-blend mean and standard deviation. shortcut: that is an affine match, not a full histogram CDF.

`tile_score` at or above 0.04 is `AE-ART-0101`.

## Style profile

`aether.artbible.v1`:

```json
{
  "name": "neon-yard",
  "palette": [[20, 220, 180], [40, 40, 80], [240, 200, 80]],
  "roughness": [0.35, 0.85],
  "metallic": 0,
  "normal_strength": 3.0,
  "max_deviation": 0.2,
  "tile": "offset",
  "normal_convention": "opengl"
}
```

Each texel moves to the nearest palette color and keeps a fraction of its high-frequency luma. Deviation is the mean distance to that palette, divided by the longest RGB distance. Above `max_deviation` the report carries `AE-ART-0102` (a warning; exit stays 0).

## Providers

`ImageProvider::generate(prompt, size, seed)`.

| name | when |
|---|---|
| `procedural` | Default. Tileable value noise. The prompt sets the hue. No network. |
| `grok` | `--features http`. `POST https://api.x.ai/v1/images/generations`. Key `XAI_API_KEY` or `GROK_API_KEY`. Model env `AETHER_ARTGEN_GROK_MODEL` (default `grok-2-image`). |
| `gemini` | `--features http`. Gemini `generateContent`. Key `GEMINI_API_KEY` or `GOOGLE_API_KEY`. Model env `AETHER_ARTGEN_GEMINI_MODEL` (default `gemini-2.5-flash-image`). |

The feature is off by default, and the default tests do not open a socket. A missing key returns before any request. The locked `ureq` has no TLS backend, so a live HTTPS call fails until a TLS feature that is already in `Cargo.lock` exists.

The prompt sent to a remote provider is the user text plus `seed:<n>`. A remote model may ignore the seed.

## Codes

`AE-ART` lives in `ART_CODES` in `crates/aether-diag/src/codes.rs`.

| code | severity | when |
|---|---|---|
| `AE-ART-0001` | error | Decode, generate, or unknown provider. |
| `AE-ART-0002` | error | Style JSON could not be parsed. |
| `AE-ART-0101` | warning | Seam error ≥ 0.04. |
| `AE-ART-0102` | warning | Palette deviation above the profile max. |
| `AE-ART-0103` | info | Delight ran. |
| `AE-ART-0201` | info | Roughness and metalness were estimated. |

After the write, the CLI runs `aether_validate::validate_project` on `--out` and appends that report. An unreferenced `M_<stem>.mtl` is `AE-VAL-0501` (warning) until a mesh `mtllib` points at it. That warning does not fail the exit code.

## MCP tool (not wired)

Do not add this to `mcp_schemas.rs` here. Proposed tool for the lead:

```json
{
  "name": "artgen_material",
  "description": "Derive a game-ready PBR material (albedo, OpenGL or DirectX normal, glTF ORM, height) plus .aether.meta sidecars from a prompt or image.",
  "inputSchema": {
    "type": "object",
    "properties": {
      "from": { "type": "string", "description": "Prompt, or a png/ppm path." },
      "style": { "type": "string", "description": "Path to an aether.artbible.v1 profile." },
      "out": { "type": "string", "description": "Output directory." },
      "seed": { "type": "integer" },
      "size": { "type": "integer", "description": "Square side in pixels. Caps at 2048." },
      "name": { "type": "string", "description": "Stem. Files are T_<stem> and M_<stem>." },
      "convention": { "type": "string", "enum": ["opengl", "directx"] },
      "provider": { "type": "string", "enum": ["procedural", "grok", "gemini"] },
      "meters": { "type": "number" },
      "density": { "type": "number", "description": "Texels per meter when size is omitted." }
    },
    "required": ["from", "out"]
  }
}
```

The result should be the `aether.artgen.v1` document above. `grok` and `gemini` stay unavailable until the binary is built with the `http` feature.
