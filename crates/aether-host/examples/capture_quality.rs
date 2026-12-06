//! Print the capture-quality gate inputs (`gates_pass` and the numbers behind it) for a PNG,
//! at its native size and box-downsampled by 2 and 4.
//!
//! Used to show that the gate is resolution dependent: `edge_energy` is a mean per-pixel
//! luma step, so the same picture rendered at a higher resolution has a lower value and can
//! fall under the gate's `0.25` floor even when nothing about the image quality changed.
//!
//! ```text
//! cargo run --release -p aether-host --example capture_quality -- frame.png
//! ```

use aether_render::measure_capture_quality;
use std::fs::File;

fn load(path: &str) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = png::Decoder::new(std::io::BufReader::new(
        File::open(path).map_err(|e| format!("open {path}: {e}"))?,
    ));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let data = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data
            .as_chunks::<3>().0.iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        _ => return Err("expected an RGB or RGBA PNG".into()),
    };
    Ok((info.width, info.height, rgba))
}

fn downsample(w: u32, h: u32, rgba: &[u8], k: u32) -> (u32, u32, Vec<u8>) {
    let (nw, nh) = (w / k, h / k);
    let mut out = Vec::with_capacity((nw * nh * 4) as usize);
    for y in 0..nh {
        for x in 0..nw {
            let mut acc = [0u32; 3];
            for dy in 0..k {
                for dx in 0..k {
                    let i = (((y * k + dy) * w + x * k + dx) * 4) as usize;
                    for c in 0..3 {
                        acc[c] += u32::from(rgba[i + c]);
                    }
                }
            }
            let n = k * k;
            out.extend_from_slice(&[(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8, 255]);
        }
    }
    (nw, nh, out)
}

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: capture_quality <frame.png>");
        std::process::exit(2);
    };
    let (w, h, rgba) = match load(&path) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("capture_quality: {e}");
            std::process::exit(2);
        }
    };
    println!("size        unique  mean_luma  luma_var  hotspot   edge     gates_pass");
    for k in [1u32, 2, 4] {
        let (cw, ch, px) = if k == 1 {
            (w, h, rgba.clone())
        } else {
            downsample(w, h, &rgba, k)
        };
        let q = measure_capture_quality(&px, cw, ch);
        println!(
            "{cw:>4}x{ch:<5} {:>6}  {:>9.2}  {:>8.2}  {:>7.4}  {:>7.3}  {}",
            q.unique_rgb_bins,
            q.mean_luma,
            q.luma_variance,
            q.specular_hotspot_ratio,
            q.edge_energy,
            q.gates_pass
        );
    }
}
