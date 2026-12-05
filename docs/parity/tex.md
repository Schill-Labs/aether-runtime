# Texture compression (wp/tex)

Status of each item, with evidence. Codecs live in `crates/aether-render/src/tex_codec/`
(`bc7.rs`, `astc.rs`, `mod.rs` for BC1/BC4/BC5 and the mip container, `testimg.rs`, `tests.rs`).
Encoder version string: `tex-codec/2`.

| # | Item | Status |
|---|------|--------|
| 1 | BC5 for normal maps | Done on the CPU-decode path |
| 2 | Multi-mode BC7 (1, 3, 5, 6, 7) with fast/normal/slow | Done |
| 3 | ASTC LDR encoder and decoder, per-target selection | ASTC done; ETC2/EAC done in round 2 |
| 4 | 3x BC7 throughput | Not met (about 1.2x to 1.6x with the AVX2 kernels) |
| 5 | KTX2 passthrough | Done |
| 6 | Deterministic output, DDC key | Done |

## 1. BC5 normals
The cook picks BC5 (or ASTC 4x4 "normal" on ASTC targets) for textures whose stem looks like a
normal map, and renormalises each mip. The pak loader decodes every `textures/*.{bc7,bc1,bc4,bc5,astc*}`
entry and rebuilds Z from XY. Test: `loads_cooked_mip_blobs_of_every_texture_format_and_rebuilds_normal_z`
(player) and `normal_maps_cook_bc5_and_decode_with_z_rebuilt` (cook).
Not done: there is no GPU BC5 upload and no shader-side Z reconstruction; the loader expands to RGBA8.

## 2. Multi-mode BC7
Modes 1, 3, 5, 6, 7 are encoded, pruned partition search, lowest error wins. A full all-mode decoder
is used for tests. `--texture-quality fast|normal|slow` selects the preset.
Check: `cargo run --release -p aether-render --example tex_quality` prints PSNR per image against the
mode-6-only legacy output. Tests assert Normal and Fast are never worse than legacy on the 8 procedural
images (gradient, noise, two-colour edges, edges with gradients, alpha cut-out, soft alpha, normal-like,
photo-like) and strictly better on edge and cut-out images.

## 3. ASTC LDR
Encoder: 4x4, 6x6, 8x8 (and other footprints via the same code), single partition, CEM 0/4/8/12,
full trit/quint ISE, bilinear weight grids, void-extent. An independent decoder (basisu oracle) in the
cook test decodes the output identically. PSNR thresholds per footprint are asserted in `tex_codec/tests.rs`.
Quest 3 and Vision Pro targets now cook (previously refused); auto format is ASTC 6x6, normals ASTC 4x4.
`--texture-format auto|bc7|bc1|bc5|astc4x4|astc6x6|astc8x8` overrides.
ETC2: see round 2.

## 4. Throughput
Cold cook, synthetic set (`aether-cook synth --output <dir> --mb 400`, then
`aether-cook --input <dir> --output <out> --no-cache --force`; baseline with `AETHER_COOK_LEGACY_BC7=1`).
Two runs each, wall MB/s: legacy 57.6 and 108.2; normal 120.9 and 104.2; fast 87.5 and 111.7.
Machine is shared so wall times are noisy; `cook_cpu_sum` is 42.0 to 44.6 s legacy, 39.7 to 40.1 s normal.
So normal (multi-mode, better PSNR) is about equal to or slightly faster than the legacy single-mode
encoder. The mip chain generator was also rewritten (no clones, LUT sRGB), and the mode-6 core is about
2x faster per call. The 3x target is not met; it would need batch/SIMD encoding.

## 5. KTX2 passthrough
Compressed KTX2 inputs (BCn or ASTC, with mips, no supercompression) whose format family matches the
target are packed as-is, and the manifest records `passthrough`. Test: `compressed_ktx2_is_packed_without_reencoding`.

## 6. Determinism and cache key
`texture_cook_is_byte_identical_over_three_runs` cooks three times and compares bytes. The DDC key
includes `tex_codec` (encoder version), `tex_quality` and `tex_format`; `COOKER_VERSION` is `pipeline-4`.
Test: `texture_settings_are_part_of_the_cache_key`.

## Tests run
aether-render lib 192 passed (single thread), tex_codec 14, aether-pak 12, cook tests, aether-player
tests, workspace clippy with `-D warnings` clean. `Cargo.lock` unchanged.

## Round 2

### GPU upload of cooked blocks (done)
`RenderTextureAsset` carries `compressed: Option<Arc<CompressedTexture>>` (all mips). The pak loader keeps the
cooked blocks and no longer expands to RGBA8 (`CookedTextureData.rgba` is empty when `compressed` is set).
`aether-render/src/compressed_tex.rs` maps formats to wgpu: BC1, BC5, BC7 (with `TEXTURE_COMPRESSION_BC`),
ASTC colour (with `TEXTURE_COMPRESSION_ASTC`), ETC2 RGB/RGBA and EAC RG (with `TEXTURE_COMPRESSION_ETC2`),
and `bindless.rs` uploads every mip with `queue.write_texture`. The CPU decode (`cpu_rgba`) is the fallback
when the feature is missing, the base size is not a whole number of blocks, or the mips are not a clean
chain; BC4, EAC R and ASTC normals always decode (hardware would return `(r,0,0)` / `(l,l,l,a)`).
The ray-shadow and reference path-tracer snapshot consumers decode on demand.
BC5 normals: the three material shaders (forward PBR, bindless PBR, visibility buffer) call
`aether_rebuild_encoded_normal`, which rebuilds `z = sqrt(1 - x^2 - y^2)` when the sampled B is below 0.02.
No valid tangent-space normal has B near 0, so RGBA normals pass through unchanged; this is a value check rather
than a per-texture flag.
Tests: `gpu_upload_of_bc7_and_bc5_matches_the_cpu_decode_on_every_mip` (real adapter, 32x32 with all 6 mips,
BC7 within 2 and BC5 XYZ within 3 of the CPU decode, Z rebuilt by the shader helper),
`upload_takes_the_fallback_when_the_feature_is_absent_or_the_size_is_unsuitable`,
`gpu_format_requires_the_matching_feature`.
Not done: BC6H stays on its own HDR environment path; ASTC normals and BC4 are decoded on the CPU.
ASTC 6x6 on power-of-two textures falls back to decode because the base size is not a multiple of 6.

VRAM and load, synthetic set (90 textures, 471 MB of source), `tex_load_bench` example:

| | before | after |
|---|---|---|
| texture VRAM (all mips) | 1173 MiB (RGBA8 + mips, computed) | 293 MiB (BC7 blocks, 4.0x smaller) |
| load incl. level-0 decode | about 13.2 s | 9.4 s (the 3.8 s decode is skipped) |

The "before" VRAM is computed (RGBA8 level 0 plus a full chain), not read back from a GPU.

### Streaming layout and budget (done)
Cooked mip blobs are now `[MIP2 magic][count]` plus a table of `(width, height, offset, len)` rows and the
data, all smallest mip first, so a runtime can read the header and the tail first (`parse_mip_table`).
`parse_mip_blob` still reads v1 blobs and returns largest first. The renderer had no budget hook for regular
textures (only the meshlet streaming budget and the VTex page budget), so `apply_texture_budget` drops top mips
of the largest textures until the total fits; the player applies it when `AETHER_TEXTURE_BUDGET_MB` is set.
Test: `mip_blob_is_smallest_first_with_offsets_and_still_reads_v1`,
`the_budget_drops_top_mips_of_the_biggest_textures_first`.
Not done: a real incremental loader that reads low mips from the pak before the rest (the pak reader returns
whole entries).

### ETC2 / EAC (done, with one caveat)
`tex_codec/etc2.rs`: ETC2 RGB8, ETC2 RGBA8 (EAC alpha) and EAC R11 / RG11 decoder for every colour mode
(individual, differential, T, H, planar) and an encoder that emits individual, differential and planar blocks.
`--target android_gles` (also `android`, `gles`) and `--texture-format etc2` cook ETC2 (RGB8 for opaque
images, RGBA8 otherwise) and EAC RG for normals; KTX2 passthrough accepts ETC2/EAC formats.
Round trip PSNR (96x96 procedural images, normal quality): gradient 48.1 dB, photo-like 34.3, two-colour
edges 26.2, white noise 13.1, alpha cut-out RGBA 25.6, EAC RG normal XY 49.9, EAC R gradient 50.8.
Caveat: there is no independent ETC2 decoder in the tree, so T, H and planar decoding follow the Khronos
layout but are checked only by self-consistency (the encoder's planar blocks) and by hand-computed individual
and EAC blocks; the encoder never emits T or H.

### BC7 throughput (not met)
Added AVX2 and SSE2 kernels (runtime detection, scalar fallback) for the two hot loops: nearest of all 16 palette
entries per texel, and the fixed-index error used to screen p-bit combinations. They are tested bit-identical
to the scalar code on 8000 and 3000 random cases and the encoder output is deterministic. The assignment now
searches all 16 entries (the old one searched a window), so error is never higher.
`cargo run --release -p aether-render --example tex_quality -- --bench` runs one thread over 32768 fixed blocks,
5 runs, median and spread. This machine was shared and noisy (spreads of 10 to 150 percent), so within a run the
Normal preset ran at 1.2x to 1.6x the legacy mode-6 encoder (about 1.0 to 1.3 million blocks/s for Normal on
AVX2, 0.6 to 1.06 million for legacy; scalar-only Normal is 0.73 to 0.75 million).
Not done: batched structure-of-arrays encoding of many blocks per call and a vectorised endpoint fit, which is
where the rest of the time goes; the cook already parallelises mips and 96-row bands deterministically.
`AETHER_TEX_SIMD=scalar|sse2` forces a slower kernel for benchmarks.
