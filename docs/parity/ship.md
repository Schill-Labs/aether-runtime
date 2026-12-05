# WP9 Build, cook and ship

Branch `wp/ship`. Numbers are from this Windows PC (16 threads), shipping-profile `aether-cook`, a 471 MB synthetic set made by `aether-cook synth --output <dir> --mb 400` (100 assets: 54 PNG textures, 12 WAV, 6+ OBJ). Reproduce: `aether-cook synth`, then `aether-cook --input <dir> --output <out> --cache-dir <ddc>`.

| id | status | evidence |
|---|---|---|
| build.cooking | real | `aether-cook.rs` run_cook; parallel rayon pipeline, ordered pak write; 19 tests in `aether_cook/tests.rs` |
| req.incremental_cook | real | key = importer version + settings hash + source sha + dependency shas (`derived_key`); `incremental_*` tests; warm run 52 ms, one-asset recook 0.9 to 3.3 s |
| build.ddc / asset.ddc_local | real | `aether-pak/src/ddc.rs`: sha256 keys, atomic rename, size-bounded LRU, no daemon, corrupt blobs dropped as misses (12 pak/ddc tests) |
| build.headless_server_strip | real | `--target server` strips textures and audio, emits `collision/*.acol`; `aether-server` crate has no wgpu/render/audio deps |
| req.lean_server | real | `aether-server.exe` 1.7 MB (release player of other branches: 15.4 MB), peak working set 10.9 MB, `package --smoke` boot + 5 ticks in 671 ms |
| build.symbols | real | `[profile.shipping]` line-tables-only, split PDB; `package` writes `<name>-symbols/` and a symbols zip; exe has no embedded symbols |
| build.crash_reporter / tools.crash_reporter | real (Windows), partial elsewhere | `aether-crash`: panic hook + SEH filter, local json+txt report, offline PDB symbolication (`aether-cook symbolicate`); tests `probe.rs` (panic, access violation, PDB). ELF/Mach-O symbol files are not symbolicated. No upload by default; upload sits behind the `CrashUploader` trait and the sentry SDK is now behind the off-by-default `vendor-sentry` feature of aether-host |
| build.asset_encryption | real | v3 pak per-entry ChaCha20-Poly1305 with sealed TOC; the `native_export_standalone` plaintext-under-encrypted-header bug is fixed (`standalone_export_encryption_is_real_not_a_header_flag`) |
| build.configurations | real | `--config debug/development/test/shipping`, profiles `development`, `test-config`, `shipping`; `dev-tools` feature gates dev flags in the player |
| build.installers | partial | `package --zip` produces a runnable folder/zip with sha256 manifest. No MSI/AppImage/NSIS installer |
| plat.linux | partial | `linux_window.rs` (Xlib via dlopen + wgpu Xlib surface, input mapped to RawInputEvent). Not compiled here: no Linux target installed. CI job `player-linux` in `ship.yml` compiles it; offline play only |
| plat.steam_deck | partial | Linux player path only; not run on a Deck or under Proton |

## Cook numbers (471 MB input)

| run | wall | throughput |
|---|---|---|
| cold, DDC on (before: audit 66 MB/s) | 5.9 s | 80 MB/s |
| cold, no cache | 4.3 s | 109 MB/s |
| warm (nothing changed) | 52 ms | ~9 GB/s equivalent |
| DDC hit, output wiped | 1.4 s | 333 MB/s |
| one source changed | 0.9 s (small set) to 3.3 s (471 MB set) | 1 asset cooked, rest from cache |
| `--target server` | 0.9 s | 43 MB of input read, pak 5.9 MB |

Bottleneck: `cook_cpu_sum` is 44 to 59 s of CPU for 471 MB, nearly all BC7 mode-6 encoding plus mip generation (about 10 MB/s per core). Wall time is already near-linear over the cores (about 12x). Fixes made: a deadlock when the consumer's compression used the global rayon pool (hung on sets over ~200 MB), banded parallel BC7, a palette-window search in the BC7 encoder, an sRGB lookup table in mip generation, ffmpeg spawn per audio file disabled by default, fsync of the pak removed by default (cost 1 to 14 s). The 500 MB/s target is not met: it needs a faster encoder (SIMD or GPU), which is the wp/tex package. DDC writes cost about 1.5 s wall on a cold run.

## Exposed for other crates (aether-render `asset_cook.rs`, already `pub`)

`compress_rgba_to_bc7_mode6`, `compress_rgba_to_bc1`, `generate_mip_chain_rgba8`, `simplify_mesh_lod`, `cook_mesh_lods`, `cook_audio_bytes`, `decode_bc7_mode6`.

## DDC key seam

`derived_key(&AssetMeta, &source_sha, &dep_sha)` in `aether-cook.rs`. When `cloud/import-presets` lands, replace the local `AssetMeta` with the `.aether.meta` type; this is the only caller.

## Known gaps

No ASTC encoder, so Quest3/VisionPro targets are refused. Pak streaming is mmap with per-entry reads (no async streaming layer). Linux window loop unverified by compilation here.
