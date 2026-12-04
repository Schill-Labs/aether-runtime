//! Image-quality fixture for EnvRadiance + MirrorDepth + BounceField.
//! `--capture image.pam` writes the actual lossless RGBA8 frame.
//! `--reference-rgba reference.rgba` compares against supplied 256×256 raw RGBA8
//! pixels, top-to-bottom, using RGB PSNR in the encoded color space.

use aether_render::{PhotorealFeatures, RenderBackend, Renderer};
use serde_json::json;
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Write};
use std::time::Instant;

const WIDTH: u32 = 256;
const HEIGHT: u32 = 256;

fn main() -> Result<(), Box<dyn Error>> {
    let mut capture = None;
    let mut reference = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--bench") => {}
            Some("--capture") => capture = Some(args.next().ok_or("--capture requires a path")?),
            Some("--reference-rgba") => {
                reference = Some(args.next().ok_or("--reference-rgba requires a path")?);
            }
            _ => return Err(format!("unknown argument {arg:?}").into()),
        }
    }

    let expected_bytes = WIDTH as usize * HEIGHT as usize * 4;
    let reference = reference.map(fs::read).transpose()?;
    if let Some(bytes) = &reference {
        if bytes.len() != expected_bytes {
            return Err(format!(
                "{WIDTH}×{HEIGHT} raw RGBA8 reference requires {expected_bytes} bytes"
            )
            .into());
        }
    }

    println!(
        "aether-render photoreal_measure: hint={}",
        Renderer::adapter_info_hint()
    );
    let mut r = pollster::block_on(Renderer::open(WIDTH, HEIGHT, false));
    let t0 = Instant::now();
    let (_, q, stats) = pollster::block_on(r.measure_photoreal())?;
    let ms = t0.elapsed().as_secs_f64() * 1000.0;

    println!(
        "aether-render photoreal_measure: backend={:?} gpu={} ibl={} ssr={} bounce={} features={:?}",
        stats.backend,
        stats.gpu,
        stats.ibl,
        stats.ssr,
        stats.bounce_field,
        r.features()
    );
    println!(
        "aether-render photoreal_measure: capture {WIDTH}x{HEIGHT} unique_rgb={} mean_luma={:.2} luma_var={:.2} hotspot={:.4} edge={:.3} gates_pass={} measure_ms={:.2}",
        q.unique_rgb_bins,
        q.mean_luma,
        q.luma_variance,
        q.specular_hotspot_ratio,
        q.edge_energy,
        q.gates_pass,
        ms
    );
    if stats.backend == RenderBackend::Stub {
        if capture.is_some() || reference.is_some() {
            return Err("wgpu adapter required for image evidence".into());
        }
        println!("aether-render photoreal_measure: image evidence skipped (no wgpu adapter)");
        return Ok(());
    }

    if capture.is_some() || reference.is_some() {
        let pixels = pollster::block_on(r.capture_rgba())?;
        assert_eq!(pixels.len(), expected_bytes);
        if let Some(path) = capture {
            let mut writer =
                BufWriter::new(OpenOptions::new().write(true).create_new(true).open(path)?);
            write!(writer, "P7\nWIDTH {WIDTH}\nHEIGHT {HEIGHT}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n")?;
            writer.write_all(&pixels)?;
            writer.flush()?;
        }
        if let Some(reference) = reference {
            let mse = rgb_mse(&pixels, &reference);
            println!(
                "{}",
                json!({
                    "reference_kind": "supplied_raw_rgba8",
                    "width": WIDTH, "height": HEIGHT,
                    "rgb_mse": mse,
                    "rgb_exact_match": mse == 0.0,
                    "rgb_psnr_db": (mse > 0.0).then(|| 10.0 * (255.0_f64.powi(2) / mse).log10()),
                })
            );
        }
    }

    assert!(q.gates_pass, "wgpu fixture capture must pass image gates");
    assert_eq!(r.features(), PhotorealFeatures::SHIPPED);
    Ok(())
}

fn rgb_mse(image: &[u8], reference: &[u8]) -> f64 {
    let mut squared_error = 0.0;
    for (pixel, target) in image.as_chunks::<4>().0.iter().zip(reference.as_chunks::<4>().0.iter()) {
        for channel in 0..3 {
            let delta = f64::from(pixel[channel]) - f64::from(target[channel]);
            squared_error += delta * delta;
        }
    }
    squared_error / (image.len() / 4 * 3) as f64
}
