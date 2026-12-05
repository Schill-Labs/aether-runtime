//! Compare two PNG files with the pure-Rust metrics in `aether_core::image_diff`.
//!
//! ```text
//! cargo run --release -p aether-host --example image_diff -- a.png b.png \
//!     [--json] [--min-ssim 0.98] [--max-delta-e 2.0]
//! ```
//!
//! Prints mean absolute error, PSNR, luma SSIM and CIE76 Lab delta E (mean / p99 / max).
//! The delta E figure is a colour difference, not FLIP. Exit code 1 when a `--min-ssim` or
//! `--max-delta-e` (mean delta E) threshold fails, 2 on usage or decode errors.

use aether_core::image_diff::{compare_images, RgbaImage};
use std::fs::File;
use std::path::Path;

fn load(path: &Path) -> Result<(usize, usize, Vec<u8>), String> {
    let file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("decode {}: {e}", path.display()))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("decode {}: {e}", path.display()))?;
    let (w, h) = (info.width as usize, info.height as usize);
    let data = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data
            .as_chunks::<3>().0.iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => data
            .as_chunks::<2>().0.iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Indexed => return Err("indexed PNG not expanded".into()),
    };
    Ok((w, h, rgba))
}

fn run() -> Result<bool, String> {
    let mut paths = Vec::new();
    let mut json = false;
    let mut min_ssim: Option<f64> = None;
    let mut max_de: Option<f64> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut num = |name: &str| -> Result<f64, String> {
            args.next()
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| format!("{name} needs a number"))
        };
        match a.as_str() {
            "--json" => json = true,
            "--min-ssim" => min_ssim = Some(num("--min-ssim")?),
            "--max-delta-e" => max_de = Some(num("--max-delta-e")?),
            _ => paths.push(a),
        }
    }
    if paths.len() != 2 {
        return Err("usage: image_diff <a.png> <b.png> [--json] [--min-ssim X] [--max-delta-e X]".into());
    }
    let (wa, ha, da) = load(Path::new(&paths[0]))?;
    let (wb, hb, db) = load(Path::new(&paths[1]))?;
    let report = compare_images(
        &RgbaImage { width: wa, height: ha, rgba: &da },
        &RgbaImage { width: wb, height: hb, rgba: &db },
    )?;
    let mut ok = true;
    if let Some(t) = min_ssim {
        ok &= report.ssim >= t;
    }
    if let Some(t) = max_de {
        ok &= report.lab_delta_e76.mean <= t;
    }
    if json {
        let mut v = report.to_json();
        v["pass"] = serde_json::json!(ok);
        println!("{}", serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?);
    } else {
        println!("size            {}x{}", report.width, report.height);
        println!("mean abs error  {:.4} (0-255)", report.mean_abs_error);
        println!("PSNR            {:.3} dB", report.psnr_db);
        println!("SSIM (luma)     {:.5}", report.ssim);
        println!(
            "Lab dE76        mean {:.4}  p99 {:.4}  max {:.4}  (colour difference, not FLIP)",
            report.lab_delta_e76.mean, report.lab_delta_e76.p99, report.lab_delta_e76.max
        );
        println!("{}", if ok { "PASS" } else { "FAIL" });
    }
    Ok(ok)
}

fn main() {
    match run() {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(e) => {
            eprintln!("image_diff: {e}");
            std::process::exit(2);
        }
    }
}
