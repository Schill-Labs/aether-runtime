# Texture compression (wp/tex)

Status of each item, with evidence. Codecs live in `crates/aether-render/src/tex_codec/`
(`bc7.rs`, `astc.rs`, `mod.rs` for BC1/BC4/BC5 and the mip container, `testimg.rs`, `tests.rs`).
Encoder version string: `tex-codec/2`.

| # | Item | Status |
|---|------|--------|
| 1 | BC5 for normal maps | Done on the CPU-decode path |
| 2 | Multi-mode BC7 (1, 3, 5, 6, 7) with fast/normal/slow | Done |
| 3 | ASTC LDR encoder and decoder, per-target selection | ASTC done; ETC2 not done |
| 4 | 3x BC7 throughput | Not met (about 1.0 to 1.2x) |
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
Not done: ETC2.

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
