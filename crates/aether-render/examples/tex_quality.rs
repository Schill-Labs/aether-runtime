//! Prints PSNR and encode speed of the texture codecs on procedural images.
//! Run: cargo run --release -p aether-render --example tex_quality
use aether_render::asset_cook::{compress_rgba_to_bc7_mode6, decode_bc7_mode6};
use aether_render::tex_codec::testimg::{psnr, test_images};
use aether_render::tex_codec::{decode_level, encode_level, TexFormat, TexQuality};
use std::time::Instant;

fn main() {
    let size = 512usize;
    let imgs = test_images(size);
    let mb = (size * size * 4) as f64 / 1e6;
    println!("| image | mode6 PSNR | fast | normal | slow |");
    println!("|---|---|---|---|---|");
    let (mut t_old, mut t_fast, mut t_norm, mut t_slow) = (0.0, 0.0, 0.0, 0.0);
    for (name, img) in &imgs {
        let t = Instant::now();
        let old = compress_rgba_to_bc7_mode6(size as u32, size as u32, img);
        t_old += t.elapsed().as_secs_f64();
        let p_old = psnr(img, &decode_bc7_mode6(size as u32, size as u32, &old), 4);
        let mut row = format!("| {name} | {p_old:.2} |");
        for (q, acc) in [(TexQuality::Fast, &mut t_fast), (TexQuality::Normal, &mut t_norm), (TexQuality::Slow, &mut t_slow)] {
            let t = Instant::now();
            let enc = encode_level(TexFormat::Bc7, q, size as u32, size as u32, img);
            *acc += t.elapsed().as_secs_f64();
            let p = psnr(img, &decode_level(TexFormat::Bc7, size as u32, size as u32, &enc), 4);
            row += &format!(" {p:.2} |");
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
