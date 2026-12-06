//! Prints PSNR and encode speed of the texture codecs on procedural images.
//! Run: cargo run --release -p aether-render --example tex_quality
use aether_render::asset_cook::{compress_rgba_to_bc7_mode6, decode_bc7_mode6};
use aether_render::tex_codec::testimg::{psnr, test_images};
use aether_render::tex_codec::{decode_level, encode_level, TexFormat, TexQuality};
use std::time::Instant;

fn block_cmp(size: usize, img: &[u8], a: &[u8], b: &[u8]) -> (usize, usize, f64, f64) {
    let (mut worse, mut better, mut dw, mut db) = (0, 0, 0f64, 0f64);
    for by in 0..size / 4 {
        for bx in 0..size / 4 {
            let (mut ea, mut eb) = (0i64, 0i64);
            for y in 0..4 {
                for x in 0..4 {
                    let i = ((by * 4 + y) * size + bx * 4 + x) * 4;
                    for c in 0..4 {
                        let d1 = i64::from(img[i + c]) - i64::from(a[i + c]);
                        let d2 = i64::from(img[i + c]) - i64::from(b[i + c]);
                        ea += d1 * d1;
                        eb += d2 * d2;
                    }
                }
            }
            if eb > ea {
                worse += 1;
                dw += (eb - ea) as f64;
            } else if eb < ea {
                better += 1;
                db += (ea - eb) as f64;
            }
        }
    }
    (worse, better, dw, db)
}

fn main() {
    if std::env::args().any(|a| a == "--cmp") {
        let size = 256usize;
        for (name, img) in &test_images(size) {
            let old = decode_bc7_mode6(size as u32, size as u32, &compress_rgba_to_bc7_mode6(size as u32, size as u32, img));
            for q in [TexQuality::Fast, TexQuality::Normal] {
                let enc = encode_level(TexFormat::Bc7, q, size as u32, size as u32, img);
                let dec = decode_level(TexFormat::Bc7, size as u32, size as u32, &enc);
                println!("{name} {q:?}: worse/better blocks, SSE lost/gained = {:?}", block_cmp(size, img, &old, &dec));
            }
        }
        return;
    }
    if std::env::args().any(|a| a == "--bench") {
        // Quiet micro-benchmark: one thread, fixed data, blocks per second, 5 runs.
        let size = 256usize;
        let imgs = test_images(size);
        let blocks = imgs.len() * (size / 4) * (size / 4);
        println!("fixed set: {} images of {size}x{size} = {blocks} blocks, single thread, 5 runs", imgs.len());
        let run = |label: &str, f: &dyn Fn(&[u8]) -> usize| {
            let mut rates: Vec<f64> = (0..5)
                .map(|_| {
                    let t = Instant::now();
                    let mut sink = 0usize;
                    for (_, img) in &imgs {
                        sink = sink.wrapping_add(f(img));
                    }
                    std::hint::black_box(sink);
                    blocks as f64 / t.elapsed().as_secs_f64()
                })
                .collect();
            rates.sort_by(|a, b| a.total_cmp(b));
            println!(
                "{label:<10} median {:>8.0} blocks/s  (min {:.0}, max {:.0}, spread {:.1}%)",
                rates[2],
                rates[0],
                rates[4],
                (rates[4] - rates[0]) / rates[2] * 100.0
            );
        };
        let s32 = size as u32;
        run("legacy", &|img| compress_rgba_to_bc7_mode6(s32, s32, img).len());
        for q in [TexQuality::Fast, TexQuality::Normal, TexQuality::Slow] {
            run(&format!("{q:?}").to_lowercase(), &|img| encode_level(TexFormat::Bc7, q, s32, s32, img).len());
        }
        return;
    }
    let size = 512usize;
    let imgs = test_images(size);
    let mb = (size * size * 4) as f64 / 1e6;
    println!("| image | mode6 PSNR (MB/s) | fast | normal | slow |");
    println!("|---|---|---|---|---|");
    let (mut t_old, mut t_fast, mut t_norm, mut t_slow) = (0.0, 0.0, 0.0, 0.0);
    for (name, img) in &imgs {
        let t = Instant::now();
        let old = compress_rgba_to_bc7_mode6(size as u32, size as u32, img);
        let dt = t.elapsed().as_secs_f64();
        t_old += dt;
        let p_old = psnr(img, &decode_bc7_mode6(size as u32, size as u32, &old), 4);
        let mut row = format!("| {name} | {p_old:.2} ({:.0}) |", mb / dt);
        for (q, acc) in [(TexQuality::Fast, &mut t_fast), (TexQuality::Normal, &mut t_norm), (TexQuality::Slow, &mut t_slow)] {
            let t = Instant::now();
            let enc = encode_level(TexFormat::Bc7, q, size as u32, size as u32, img);
            let dt = t.elapsed().as_secs_f64();
            *acc += dt;
            let p = psnr(img, &decode_level(TexFormat::Bc7, size as u32, size as u32, &enc), 4);
            row += &format!(" {p:.2} ({:.0}) |", mb / dt);
        }
        println!("{row}");
    }
    let total = mb * imgs.len() as f64;
    println!("\nBC7 single-thread speed (RGBA8 input MB/s): mode6-only {:.1}, fast {:.1}, normal {:.1}, slow {:.1}", total / t_old, total / t_fast, total / t_norm, total / t_slow);
    println!("\n| image | astc4x4 | astc6x6 | astc8x8 | bc5 (xy) |");
    println!("|---|---|---|---|---|");
    for (name, img) in &imgs {
        let mut row = format!("| {name} |");
        for f in [TexFormat::Astc { bx: 4, by: 4 }, TexFormat::Astc { bx: 6, by: 6 }, TexFormat::Astc { bx: 8, by: 8 }, TexFormat::Bc5] {
            let enc = encode_level(f, TexQuality::Normal, size as u32, size as u32, img);
            let dec = decode_level(f, size as u32, size as u32, &enc);
            row += &format!(" {:.2} |", psnr(img, &dec, if f == TexFormat::Bc5 { 2 } else { 4 }));
        }
        println!("{row}");
    }
}
