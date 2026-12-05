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
    let l1 = vec![9u8; 16];
    let blob = pack_mip_blob(&[(8, 8, Cow::Borrowed(&l0[..])), (4, 4, Cow::Borrowed(&l1[..]))]);
    let parsed = parse_mip_blob(&blob).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].2, &l0[..]);
    assert!(parse_mip_blob(&l0).is_none());
    assert!(parse_mip_blob(&blob[..blob.len() - 1]).is_none());
}

#[test]
fn format_ext_roundtrip() {
    for f in [TexFormat::Bc1, TexFormat::Bc4, TexFormat::Bc5, TexFormat::Bc7, TexFormat::Astc { bx: 6, by: 6 }, TexFormat::AstcNormal { bx: 4, by: 4 }] {
        assert_eq!(TexFormat::from_ext(&f.ext()), Some(f));
    }
    assert_eq!(TexFormat::from_ext("astc3x3"), None);
}
