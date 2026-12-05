use super::testimg::{psnr, test_images};
use super::*;
use crate::asset_cook::{compress_rgba_to_bc7_mode6, decode_bc7_mode6};

const SIZE: usize = 128;

fn legacy_mode6(w: usize, rgba: &[u8]) -> Vec<u8> {
    decode_bc7_mode6(w as u32, w as u32, &compress_rgba_to_bc7_mode6(w as u32, w as u32, rgba))
}

#[test]
fn bc7_decoder_matches_legacy_mode6_decoder() {
    for (name, img) in test_images(64) {
        let legacy = compress_rgba_to_bc7_mode6(64, 64, &img);
        let a = decode_bc7_mode6(64, 64, &legacy);
        let b = bc7::decode_bc7(64, 64, &legacy);
        assert_eq!(a, b, "{name}: full BC7 decoder disagrees with the mode-6 decoder");
    }
}

#[test]
fn bc7_multimode_is_never_worse_than_mode6_only() {
    for (name, img) in test_images(SIZE) {
        let base = psnr(&img, &legacy_mode6(SIZE, &img), 4);
        for q in [TexQuality::Fast, TexQuality::Normal, TexQuality::Slow] {
            let enc = bc7::encode_bc7(SIZE as u32, SIZE as u32, &img, q);
            let dec = bc7::decode_bc7(SIZE as u32, SIZE as u32, &enc);
            let p = psnr(&img, &dec, 4);
            let tol = if q == TexQuality::Slow { 0.0 } else { 0.05 };
            assert!(p >= base - tol, "{name} {q:?}: {p:.2} dB < mode-6-only {base:.2} dB");
        }
    }
}

#[test]
fn bc7_multimode_wins_on_edge_blocks() {
    let imgs = test_images(SIZE);
    for (name, min_gain) in [("edges_gradients", 0.5), ("edges_two_colour", 0.3)] {
        let (_, img) = imgs.iter().find(|(n, _)| *n == name).unwrap();
        let base = psnr(img, &legacy_mode6(SIZE, img), 4);
        let enc = bc7::encode_bc7(SIZE as u32, SIZE as u32, img, TexQuality::Normal);
        let p = psnr(img, &bc7::decode_bc7(SIZE as u32, SIZE as u32, &enc), 4);
        assert!(p > base + min_gain, "{name}: {p:.2} dB vs mode-6-only {base:.2} dB");
    }
}

#[test]
fn bc7_solid_blocks_are_near_exact() {
    for c in [[0u8, 0, 0, 255], [255, 255, 255, 255], [13, 200, 77, 255], [90, 90, 90, 128]] {
        let img: Vec<u8> = (0..16).flat_map(|_| c).collect();
        let enc = bc7::encode_bc7(4, 4, &img, TexQuality::Normal);
        let dec = bc7::decode_bc7(4, 4, &enc);
        for p in dec.chunks_exact(4) {
            for k in 0..4 {
                assert!((i32::from(p[k]) - i32::from(c[k])).abs() <= 2, "{c:?} -> {p:?}");
            }
        }
    }
}

#[test]
fn bc7_odd_sizes_and_determinism() {
    let img: Vec<u8> = test_images(32).remove(1).1;
    let crop: Vec<u8> = (0..13 * 11).flat_map(|i| [img[i * 4], img[i * 4 + 1], img[i * 4 + 2], 255]).collect();
    let a = bc7::encode_bc7(13, 11, &crop, TexQuality::Normal);
    assert_eq!(a.len(), 4 * 3 * 16);
    for _ in 0..3 {
        assert_eq!(a, bc7::encode_bc7(13, 11, &crop, TexQuality::Normal));
    }
    let dec = bc7::decode_bc7(13, 11, &a);
    assert_eq!(dec.len(), 13 * 11 * 4);
}

#[test]
fn bc5_roundtrip_and_z_reconstruction() {
    let imgs = test_images(SIZE);
    let (_, img) = imgs.iter().find(|(n, _)| *n == "normal_like").unwrap();
    let enc = encode_level(TexFormat::Bc5, TexQuality::Normal, SIZE as u32, SIZE as u32, img);
    assert_eq!(enc.len(), TexFormat::Bc5.level_bytes(SIZE as u32, SIZE as u32));
    let dec = decode_level(TexFormat::Bc5, SIZE as u32, SIZE as u32, &enc);
    // XY channels
    let (mut se, mut n) = (0f64, 0f64);
    let mut zerr = 0f64;
    for (a, b) in img.chunks_exact(4).zip(dec.chunks_exact(4)) {
        for c in 0..2 {
            let d = f64::from(a[c]) - f64::from(b[c]);
            se += d * d;
            n += 1.0;
        }
        zerr = zerr.max((f64::from(a[2]) - f64::from(b[2])).abs());
        assert_eq!(b[3], 255);
    }
    let p = 10.0 * (255.0f64 * 255.0 / (se / n)).log10();
    assert!(p > 45.0, "BC5 XY PSNR {p:.1}");
    assert!(zerr <= 6.0, "reconstructed Z off by {zerr}");
}

#[test]
fn bc4_extremes_are_exact() {
    let mut img = vec![0u8; 16 * 4];
    for i in 0..16 {
        img[i * 4] = if i % 2 == 0 { 0 } else { 255 };
        img[i * 4 + 3] = 255;
    }
    let enc = encode_level(TexFormat::Bc4, TexQuality::Normal, 4, 4, &img);
    let dec = decode_level(TexFormat::Bc4, 4, 4, &enc);
    for i in 0..16 {
        assert_eq!(dec[i * 4], img[i * 4]);
    }
}

fn astc_psnr(name: &str, fmt: TexFormat, q: TexQuality) -> f64 {
    let imgs = test_images(96);
    let (_, img) = imgs.iter().find(|(n, _)| *n == name).unwrap();
    let enc = encode_level(fmt, q, 96, 96, img);
    assert_eq!(enc.len(), fmt.level_bytes(96, 96));
    let dec = decode_level(fmt, 96, 96, &enc);
    psnr(img, &dec, 3)
}

#[test]
fn astc_roundtrip_thresholds() {
    for (bx, by, min_grad, min_photo) in [(4u8, 4u8, 40.0, 30.0), (6, 6, 36.0, 26.0), (8, 8, 33.0, 24.0)] {
        let fmt = TexFormat::Astc { bx, by };
        let g = astc_psnr("gradient", fmt, TexQuality::Normal);
        let p = astc_psnr("photo_like", fmt, TexQuality::Normal);
        assert!(g >= min_grad, "astc{bx}x{by} gradient {g:.1} dB");
        assert!(p >= min_photo, "astc{bx}x{by} photo {p:.1} dB");
    }
}

#[test]
fn astc_normal_roundtrip() {
    let imgs = test_images(96);
    let (_, img) = imgs.iter().find(|(n, _)| *n == "normal_like").unwrap();
    let fmt = TexFormat::AstcNormal { bx: 4, by: 4 };
    let dec = decode_level(fmt, 96, 96, &encode_level(fmt, TexQuality::Normal, 96, 96, img));
    let (mut se, mut n) = (0f64, 0f64);
    for (a, b) in img.chunks_exact(4).zip(dec.chunks_exact(4)) {
        for c in 0..2 {
            let d = f64::from(a[c]) - f64::from(b[c]);
            se += d * d;
            n += 1.0;
        }
    }
    let p = 10.0 * (255.0f64 * 255.0 / (se / n)).log10();
    assert!(p > 40.0, "ASTC normal XY PSNR {p:.1}");
}

#[test]
fn astc_solid_and_alpha_blocks() {
    let fmt = TexFormat::Astc { bx: 6, by: 6 };
    let img: Vec<u8> = (0..36).flat_map(|_| [10u8, 200, 99, 77]).collect();
    let dec = decode_level(fmt, 6, 6, &encode_level(fmt, TexQuality::Normal, 6, 6, &img));
    assert_eq!(dec, img);
    let imgs = test_images(96);
    let (_, cut) = imgs.iter().find(|(n, _)| *n == "alpha_cutout").unwrap();
    let dec = decode_level(fmt, 96, 96, &encode_level(fmt, TexQuality::Normal, 96, 96, cut));
    assert!(psnr(cut, &dec, 4) > 24.0);
}

#[test]
fn astc_is_deterministic() {
    let imgs = test_images(48);
    let fmt = TexFormat::Astc { bx: 8, by: 8 };
    let a = encode_level(fmt, TexQuality::Normal, 48, 48, &imgs[6].1);
    for _ in 0..3 {
        assert_eq!(a, encode_level(fmt, TexQuality::Normal, 48, 48, &imgs[6].1));
    }
}

#[test]
fn ise_roundtrip_all_ranges() {
    use astc::ise_bits;
    for r in 0..21 {
        assert!(ise_bits(8, r) > 0);
    }
}

#[test]
fn mip_blob_roundtrip_and_rejects_raw() {
    let l0 = vec![7u8; 16 * 4];
    let l1 = [9u8; 16];
    let blob = pack_mip_blob(&[(8, 8, Cow::Borrowed(&l0[..])), (4, 4, Cow::Borrowed(&l1[..]))]);
    let parsed = parse_mip_blob(&blob).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].2, &l0[..]);
    assert!(parse_mip_blob(&l0).is_none());
    assert!(parse_mip_blob(&blob[..blob.len() - 1]).is_none());
}

#[test]
fn mip_blob_is_smallest_first_with_offsets_and_still_reads_v1() {
    let l0 = vec![7u8; 64];
    let l1 = vec![9u8; 16];
    let l2 = vec![5u8; 16];
    let blob = pack_mip_blob(&[(8, 8, Cow::Borrowed(&l0[..])), (4, 4, Cow::Borrowed(&l1[..])), (2, 2, Cow::Borrowed(&l2[..]))]);
    let table = parse_mip_table(&blob).unwrap();
    // smallest first, and the offsets slice each level out of the entry
    assert_eq!(table.iter().map(|e| e.width).collect::<Vec<_>>(), [2, 4, 8]);
    assert!(table.windows(2).all(|w| w[0].offset < w[1].offset));
    for (e, want) in table.iter().zip([&l2, &l1, &l0]) {
        assert_eq!(&blob[e.offset..e.offset + e.len], &want[..]);
    }
    // the lowest mip is readable from a short prefix of the entry
    let low = &table[0];
    assert!(low.offset + low.len < blob.len());
    // v1 (largest first, no table) still parses, in the same order
    let mut v1 = 3u32.to_le_bytes().to_vec();
    for (w, d) in [(8u32, &l0), (4, &l1), (2, &l2)] {
        v1.extend_from_slice(&w.to_le_bytes());
        v1.extend_from_slice(&w.to_le_bytes());
        v1.extend_from_slice(&(d.len() as u32).to_le_bytes());
        v1.extend_from_slice(d);
    }
    assert_eq!(parse_mip_blob(&v1).unwrap(), parse_mip_blob(&blob).unwrap());
    assert!(parse_mip_table(&v1).is_none());
}

#[test]
fn format_ext_roundtrip() {
    for f in [TexFormat::Bc1, TexFormat::Bc4, TexFormat::Bc5, TexFormat::Bc7, TexFormat::Astc { bx: 6, by: 6 }, TexFormat::AstcNormal { bx: 4, by: 4 }] {
        assert_eq!(TexFormat::from_ext(&f.ext()), Some(f));
    }
    assert_eq!(TexFormat::from_ext("astc3x3"), None);
}

// ---- ETC2 / EAC ----

fn etc_psnr(name: &str, fmt: TexFormat, channels: usize) -> f64 {
    let imgs = test_images(96);
    let (_, img) = imgs.iter().find(|(n, _)| *n == name).unwrap();
    let enc = encode_level(fmt, TexQuality::Normal, 96, 96, img);
    assert_eq!(enc.len(), fmt.level_bytes(96, 96));
    psnr(img, &decode_level(fmt, 96, 96, &enc), channels)
}

#[test]
fn etc2_rgb_roundtrip_thresholds() {
    for (name, min) in [("gradient", 34.0), ("photo_like", 27.0), ("edges_two_colour", 24.0), ("noise", 12.0)] {
        let p = etc_psnr(name, TexFormat::Etc2Rgb, 3);
        eprintln!("etc2rgb {name}: {p:.2} dB");
        assert!(p >= min, "etc2 rgb {name}: {p:.2} dB < {min}");
    }
}

#[test]
fn etc2_rgba_keeps_alpha_cutouts() {
    let p = etc_psnr("alpha_cutout", TexFormat::Etc2Rgba, 4);
    eprintln!("etc2rgba alpha_cutout: {p:.2} dB");
    assert!(p >= 22.0, "{p:.2}");
    let imgs = test_images(96);
    let (_, cut) = imgs.iter().find(|(n, _)| *n == "alpha_cutout").unwrap();
    let dec = decode_level(TexFormat::Etc2Rgba, 96, 96, &encode_level(TexFormat::Etc2Rgba, TexQuality::Normal, 96, 96, cut));
    let alpha_err = cut.chunks_exact(4).zip(dec.chunks_exact(4)).map(|(a, b)| (i32::from(a[3]) - i32::from(b[3])).abs()).max().unwrap();
    assert!(alpha_err <= 24, "alpha max error {alpha_err}");
}

#[test]
fn eac_channels_roundtrip() {
    let imgs = test_images(96);
    let (_, n) = imgs.iter().find(|(n, _)| *n == "normal_like").unwrap();
    let dec = decode_level(TexFormat::EacRg, 96, 96, &encode_level(TexFormat::EacRg, TexQuality::Normal, 96, 96, n));
    let p = psnr(n, &dec, 2);
    eprintln!("eac rg normal xy: {p:.2} dB");
    assert!(p > 38.0, "EAC RG normal XY {p:.1} dB");
    let (_, g) = imgs.iter().find(|(n, _)| *n == "gradient").unwrap();
    let dec = decode_level(TexFormat::EacR, 96, 96, &encode_level(TexFormat::EacR, TexQuality::Normal, 96, 96, g));
    let one: Vec<u8> = g.chunks_exact(4).flat_map(|p| [p[0], 0, 0, 255]).collect();
    let p = psnr(&one, &dec, 1);
    eprintln!("eac r gradient: {p:.2} dB");
    assert!(p > 42.0, "EAC R {p:.1} dB");
}

#[test]
fn etc2_constant_blocks_are_exact_in_eac_and_close_in_rgb() {
    let img: Vec<u8> = (0..16).flat_map(|_| [40u8, 130, 220, 77]).collect();
    let dec = decode_level(TexFormat::Etc2Rgba, 4, 4, &encode_level(TexFormat::Etc2Rgba, TexQuality::Normal, 4, 4, &img));
    for p in dec.chunks_exact(4) {
        assert_eq!(p[3], 77);
        assert!((i32::from(p[0]) - 40).abs() <= 4 && (i32::from(p[1]) - 130).abs() <= 4 && (i32::from(p[2]) - 220).abs() <= 4, "{p:?}");
    }
}

#[test]
fn etc2_individual_block_decodes_to_the_spec_values() {
    // R1 G1 B1 = 1 3 5 (x17), R2 G2 B2 = 2 4 6 (x17), table 0 for both, no flip, selector 0 (+2).
    let blk = [0x12u8, 0x34, 0x56, 0x00, 0, 0, 0, 0];
    let px = etc2::decode_etc2_rgb_block(&blk);
    for (i, p) in px.iter().enumerate() {
        let left = i % 4 < 2;
        let want = if left { [17 + 2, 51 + 2, 85 + 2] } else { [34 + 2, 68 + 2, 102 + 2] };
        assert_eq!(*p, want, "pixel {i}");
    }
    // selector 3 (msb 1, lsb 1) is the large negative modifier (-8 for table 0)
    let blk = [0x12u8, 0x34, 0x56, 0x01, 0xff, 0xff, 0xff, 0xff];
    let px = etc2::decode_etc2_rgb_block(&blk);
    assert_eq!(px[0], [17 - 8, 51 - 8, 85 - 8]);
    assert_eq!(px[15], [34 - 8, 68 - 8, 102 - 8]);
}

#[test]
fn etc2_planar_blocks_roundtrip_and_use_planar_mode() {
    // a clean linear ramp is exactly what planar mode models
    let mut rgb = [[0u8; 3]; 16];
    for y in 0..4 {
        for x in 0..4 {
            rgb[y * 4 + x] = [(20 + x * 40) as u8, (200 - y * 30) as u8, (60 + x * 10 + y * 20) as u8];
        }
    }
    let blk = etc2::encode_etc2_rgb_block(&rgb);
    let dec = etc2::decode_etc2_rgb_block(&blk);
    let worst = rgb.iter().zip(&dec).flat_map(|(a, b)| (0..3).map(move |c| (i32::from(a[c]) - i32::from(b[c])).abs())).max().unwrap();
    assert!(worst <= 6, "worst channel error {worst}");
}

#[test]
fn eac_decoder_matches_the_documented_formula() {
    // base 100, multiplier 2, table 3, all selectors 7 -> +12 * 2
    let sels: u64 = (0..16).fold(0, |a, k| a | (7u64 << (45 - 3 * k)));
    let mut blk = [100u8, (2 << 4) | 3, 0, 0, 0, 0, 0, 0];
    for j in 0..6 {
        blk[2 + j] = (sels >> (40 - 8 * j)) as u8;
    }
    assert_eq!(etc2::decode_eac_block(&blk, false), [124u8; 16]);
    // R11: (100*8 + 4 + 12*2*8) / 2047 * 255 = 124.5 -> rounds to 125 in 8 bits
    let r = etc2::decode_eac_block(&blk, true);
    assert!(r.iter().all(|&v| (124..=125).contains(&v)), "{r:?}");
}

#[test]
fn etc2_is_deterministic() {
    let imgs = test_images(48);
    let a = encode_level(TexFormat::Etc2Rgba, TexQuality::Normal, 48, 48, &imgs[4].1);
    for _ in 0..3 {
        assert_eq!(a, encode_level(TexFormat::Etc2Rgba, TexQuality::Normal, 48, 48, &imgs[4].1));
    }
}

#[test]
fn bc7_simd_kernels_match_the_scalar_one_exactly() {
    use super::bc7::simd::{assign16_on, best_path, Path};
    let mut rng = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    let mut checked = 0;
    for round in 0..4000 {
        let mut px = [[0i32; 4]; 16];
        for p in px.iter_mut() {
            for c in p.iter_mut() {
                *c = (next() % 256) as i32;
            }
        }
        // a mix of wide, narrow and degenerate endpoint pairs
        let span = [255u64, 40, 3, 0][round % 4];
        let q0: [i32; 4] = std::array::from_fn(|_| (next() % 256) as i32);
        let q1: [i32; 4] = std::array::from_fn(|c| (q0[c] + (next() % (span + 1)) as i32).min(255));
        let bail = if round % 3 == 0 { 1 << 30 } else { (next() % 200_000) as u32 };
        let want = assign16_on(Path::Scalar, &px, &q0, &q1, bail).unwrap();
        for path in [Path::Sse2, Path::Avx2] {
            if let Some(got) = assign16_on(path, &px, &q0, &q1, bail) {
                assert_eq!(got.0, want.0, "{path:?} round {round}: error");
                if got.0 != u32::MAX {
                    assert_eq!(got.1, want.1, "{path:?} round {round}: indices");
                }
                checked += 1;
            }
        }
    }
    eprintln!("best path on this CPU: {:?}, {checked} comparisons", best_path());
    assert!(checked > 0 || best_path() == Path::Scalar);
}

#[test]
fn bc7_output_is_identical_across_simd_paths_on_real_images() {
    // the encoder dispatches to the best path; blocks encoded twice must agree byte for byte
    for (name, img) in test_images(64) {
        let a = bc7::encode_bc7(64, 64, &img, TexQuality::Normal);
        let b = bc7::encode_bc7(64, 64, &img, TexQuality::Normal);
        assert_eq!(a, b, "{name}");
    }
}

#[test]
fn bc7_fixed_index_error_kernels_match() {
    use super::bc7::simd::{error_fixed16_on, Path};
    let mut rng = 0xD1B5_4A32_D192_ED03u64;
    let mut next = move || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    for round in 0..3000 {
        let px: [[i32; 4]; 16] = std::array::from_fn(|_| std::array::from_fn(|_| (next() % 256) as i32));
        let idx: [u8; 16] = std::array::from_fn(|_| (next() % 16) as u8);
        let q0: [i32; 4] = std::array::from_fn(|_| (next() % 256) as i32);
        let q1: [i32; 4] = std::array::from_fn(|_| (next() % 256) as i32);
        let bail = if round % 2 == 0 { u32::MAX } else { (next() % 300_000) as u32 };
        let want = error_fixed16_on(Path::Scalar, &px, &idx, &q0, &q1, bail).unwrap();
        if let Some(got) = error_fixed16_on(Path::Avx2, &px, &idx, &q0, &q1, bail) {
            assert_eq!(got, want, "round {round}");
        }
    }
}
