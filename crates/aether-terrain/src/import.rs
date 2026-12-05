//! 16-bit raw (`.r16`/`.raw`) and 16-bit PNG heightmap import and export.

use crate::heightmap::{HeightTile, TerrainSpec, TileCoord, TiledHeightmap};
use aether_diag::{codes, Diagnostic, Report};
use std::io::Cursor;

/// Byte order for raw 16-bit heightmap payloads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Endianness {
    /// Intel / Windows / Unreal `.r16` default little-endian byte order.
    #[default]
    Little,
    /// Mac / Photoshop / PGM big-endian byte order.
    Big,
}

/// Import a flat `width x height` 16-bit height grid into a `tiles_x x tiles_z` [`TiledHeightmap`].
///
/// When `width == tiles_x * quads + 1` and `height == tiles_z * quads + 1`, samples are copied
/// losslessly 1:1. Otherwise samples are resampled bilinearly across the full grid domain.
pub fn import_u16_grid(
    samples: &[u16],
    width: u32,
    height: u32,
    tiles_x: i32,
    tiles_z: i32,
    spec: TerrainSpec,
) -> Result<TiledHeightmap, Report> {
    let report = spec.validate();
    if !report.ok {
        return Err(report);
    }
    if width < 2 || height < 2 {
        return Err(Report::single(
            Diagnostic::new(
                &codes::TER_HEIGHTMAP_DIM,
                format!("source heightmap dimensions must be >= 2x2 (got {width}x{height})"),
            )
            .with_span("heightmap.dimensions"),
        ));
    }
    if tiles_x <= 0 || tiles_z <= 0 {
        return Err(Report::single(
            Diagnostic::new(
                &codes::TER_HEIGHTMAP_DIM,
                format!("tile grid counts must be positive (got {tiles_x}x{tiles_z})"),
            )
            .with_span("tiles"),
        ));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| {
            Report::single(
                Diagnostic::new(
                    &codes::TER_HEIGHTMAP_DIM,
                    "heightmap dimensions overflow usize",
                )
                .with_span("heightmap.dimensions"),
            )
        })?;
    if samples.len() != expected {
        return Err(Report::single(
            Diagnostic::new(
                &codes::TER_IMPORT_DECODE,
                format!(
                    "heightmap sample count {} does not match {width}x{height} ({expected})",
                    samples.len()
                ),
            )
            .with_span("heightmap.samples"),
        ));
    }

    let q = spec.quads_per_tile();
    let total_w = (tiles_x as u32) * q + 1;
    let total_h = (tiles_z as u32) * q + 1;
    let exact = width == total_w && height == total_h;
    let res = spec.tile_resolution;

    let sample_bilinear = |u: f64, v: f64| -> u16 {
        let fx = (u.clamp(0.0, 1.0) * f64::from(width - 1)).clamp(0.0, f64::from(width - 1));
        let fz = (v.clamp(0.0, 1.0) * f64::from(height - 1)).clamp(0.0, f64::from(height - 1));
        let x0 = (fx.floor() as u32).min(width - 1);
        let z0 = (fz.floor() as u32).min(height - 1);
        let x1 = (x0 + 1).min(width - 1);
        let z1 = (z0 + 1).min(height - 1);
        let tx = fx - f64::from(x0);
        let tz = fz - f64::from(z0);
        let s00 = f64::from(samples[(z0 * width + x0) as usize]);
        let s10 = f64::from(samples[(z0 * width + x1) as usize]);
        let s01 = f64::from(samples[(z1 * width + x0) as usize]);
        let s11 = f64::from(samples[(z1 * width + x1) as usize]);
        let sx0 = s00 + (s10 - s00) * tx;
        let sx1 = s01 + (s11 - s01) * tx;
        (sx0 + (sx1 - sx0) * tz).round().clamp(0.0, 65535.0) as u16
    };

    let mut hm = TiledHeightmap::new(spec)?;
    for tz in 0..tiles_z {
        for tx in 0..tiles_x {
            let coord = TileCoord::new(tx, tz);
            let mut heights = Vec::with_capacity((res as usize) * (res as usize));
            for iz in 0..res {
                let gz = (tz as u32) * q + iz;
                let v = f64::from(gz) / f64::from(total_h - 1);
                for ix in 0..res {
                    let gx = (tx as u32) * q + ix;
                    let raw = if exact {
                        samples[(gz * width + gx) as usize]
                    } else {
                        let u = f64::from(gx) / f64::from(total_w - 1);
                        sample_bilinear(u, v)
                    };
                    heights.push(raw);
                }
            }
            hm.tiles
                .insert(coord, HeightTile::from_u16(coord, res, heights)?);
        }
    }
    Ok(hm)
}

/// Import a raw 16-bit heightmap (`.r16` / `.raw`) into a [`TiledHeightmap`].
pub fn import_raw16(
    bytes: &[u8],
    width: u32,
    height: u32,
    endian: Endianness,
    tiles_x: i32,
    tiles_z: i32,
    spec: TerrainSpec,
) -> Result<TiledHeightmap, Report> {
    let expected_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(2))
        .ok_or_else(|| {
            Report::single(
                Diagnostic::new(&codes::TER_HEIGHTMAP_DIM, "raw16 byte size overflows usize")
                    .with_span("raw16"),
            )
        })?;
    if bytes.len() != expected_bytes {
        return Err(Report::single(
            Diagnostic::new(
                &codes::TER_IMPORT_DECODE,
                format!(
                    "raw16 byte length {} does not match {width}x{height}x2 ({expected_bytes})",
                    bytes.len()
                ),
            )
            .with_span("raw16"),
        ));
    }

    let mut samples = Vec::with_capacity((width as usize) * (height as usize));
    for &[b0, b1] in bytes.as_chunks::<2>().0 {
        let val = match endian {
            Endianness::Little => u16::from_le_bytes([b0, b1]),
            Endianness::Big => u16::from_be_bytes([b0, b1]),
        };
        samples.push(val);
    }
    import_u16_grid(&samples, width, height, tiles_x, tiles_z, spec)
}

/// Export all tiles in `heightmap` as a contiguous raw 16-bit buffer.
///
/// Returns `(bytes, width, height)` matching the full tile bounding grid.
pub fn export_raw16(
    heightmap: &TiledHeightmap,
    endian: Endianness,
) -> Result<(Vec<u8>, u32, u32), Report> {
    let (samples, width, height) = extract_contiguous_u16(heightmap)?;
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for v in samples {
        let pair = match endian {
            Endianness::Little => v.to_le_bytes(),
            Endianness::Big => v.to_be_bytes(),
        };
        bytes.extend_from_slice(&pair);
    }
    Ok((bytes, width, height))
}

/// Import a 16-bit (or 8-bit grayscale) PNG heightmap using the workspace `png` crate.
///
/// Supports `Grayscale` (16-bit lossless or 8-bit expanded to 16-bit) and `GrayscaleAlpha`
/// (taking the luminance channel). Rejects RGB/RGBA/Indexed or corrupt payloads with `AE-TER-0103`.
pub fn import_png16(
    bytes: &[u8],
    tiles_x: i32,
    tiles_z: i32,
    spec: TerrainSpec,
) -> Result<TiledHeightmap, Report> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    // Keep native 16-bit samples; do not strip 16->8!
    decoder.set_transformations(png::Transformations::IDENTITY);
    let mut reader = decoder.read_info().map_err(|e| {
        Report::single(
            Diagnostic::new(
                &codes::TER_IMPORT_DECODE,
                format!("failed to decode PNG header: {e}"),
            )
            .with_span("png16"),
        )
    })?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| {
        Report::single(
            Diagnostic::new(
                &codes::TER_IMPORT_DECODE,
                format!("failed to decode PNG image frame: {e}"),
            )
            .with_span("png16"),
        )
    })?;
    let data = &buf[..info.buffer_size()];
    let pixel_count = (info.width as usize) * (info.height as usize);
    let mut samples = Vec::with_capacity(pixel_count);

    match (info.color_type, info.bit_depth) {
        (png::ColorType::Grayscale, png::BitDepth::Sixteen) => {
            for &[b0, b1] in data.as_chunks::<2>().0 {
                samples.push(u16::from_be_bytes([b0, b1]));
            }
        }
        (png::ColorType::GrayscaleAlpha, png::BitDepth::Sixteen) => {
            for &[b0, b1, _, _] in data.as_chunks::<4>().0 {
                samples.push(u16::from_be_bytes([b0, b1]));
            }
        }
        (png::ColorType::Grayscale, png::BitDepth::Eight) => {
            for &b in data {
                samples.push(u16::from(b) * 257);
            }
        }
        (png::ColorType::GrayscaleAlpha, png::BitDepth::Eight) => {
            for &[gray, _] in data.as_chunks::<2>().0 {
                samples.push(u16::from(gray) * 257);
            }
        }
        (ct, bd) => {
            return Err(Report::single(
                Diagnostic::new(
                    &codes::TER_IMPORT_DECODE,
                    format!(
                        "unsupported PNG heightmap format {ct:?} {bd:?}; expected 16-bit (or 8-bit) Grayscale"
                    ),
                )
                .with_span("png16"),
            ));
        }
    }

    import_u16_grid(&samples, info.width, info.height, tiles_x, tiles_z, spec)
}

/// Export `heightmap` as a lossless 16-bit grayscale PNG byte stream.
pub fn export_png16(heightmap: &TiledHeightmap) -> Result<Vec<u8>, Report> {
    let (samples, width, height) = extract_contiguous_u16(heightmap)?;
    let mut raw_be = Vec::with_capacity(samples.len() * 2);
    for v in samples {
        raw_be.extend_from_slice(&v.to_be_bytes());
    }
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Sixteen);
        let mut writer = encoder.write_header().map_err(|e| {
            Report::single(
                Diagnostic::new(
                    &codes::TER_IMPORT_DECODE,
                    format!("failed to write PNG16 header: {e}"),
                )
                .with_span("png16"),
            )
        })?;
        writer.write_image_data(&raw_be).map_err(|e| {
            Report::single(
                Diagnostic::new(
                    &codes::TER_IMPORT_DECODE,
                    format!("failed to encode PNG16 data: {e}"),
                )
                .with_span("png16"),
            )
        })?;
    }
    Ok(out)
}

fn extract_contiguous_u16(heightmap: &TiledHeightmap) -> Result<(Vec<u16>, u32, u32), Report> {
    let Some((min_c, max_c)) = heightmap.tile_bounds() else {
        return Err(Report::single(
            Diagnostic::new(
                &codes::TER_HEIGHTMAP_DIM,
                "cannot export an empty heightmap with zero tiles",
            )
            .with_span("tiles"),
        ));
    };
    let q = i64::from(heightmap.spec.quads_per_tile());
    let width = ((i64::from(max_c.x - min_c.x + 1)) * q + 1) as u32;
    let height = ((i64::from(max_c.z - min_c.z + 1)) * q + 1) as u32;
    let base_gx = i64::from(min_c.x) * q;
    let base_gz = i64::from(min_c.z) * q;
    let mut out = Vec::with_capacity((width as usize) * (height as usize));
    for gz in 0..i64::from(height) {
        for gx in 0..i64::from(width) {
            let v = heightmap
                .sample_u16_global(base_gx + gx, base_gz + gz)
                .unwrap_or(0);
            out.push(v);
        }
    }
    Ok((out, width, height))
}
