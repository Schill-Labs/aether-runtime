//! RGBA8 buffers plus the PNG and PPM codecs validate and cook already accept.
//!
//! JPEG is not decoded: the lockfile has `png` and `image`, but no JPEG decoder
//! is built. Export PNG.

use std::io::Cursor;

/// One RGBA8 image. Row 0 is the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl RgbaImage {
    pub fn new(width: u32, height: u32) -> Self {
        let n = (width as usize) * (height as usize) * 4;
        Self {
            width,
            height,
            rgba: vec![0; n],
        }
    }

    pub fn px(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) as usize) * 4;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }

    pub fn set(&mut self, x: u32, y: u32, px: [u8; 4]) {
        let i = ((y * self.width + x) as usize) * 4;
        self.rgba[i..i + 4].copy_from_slice(&px);
    }

    pub fn pixels(&self) -> &[[u8; 4]] {
        self.rgba.as_chunks().0
    }

    pub fn pixels_mut(&mut self) -> &mut [[u8; 4]] {
        self.rgba.as_chunks_mut().0
    }
}

/// Box-filter resize. Each destination pixel averages the source rectangle it covers.
pub fn resize(src: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    if src.width == width && src.height == height {
        return src.clone();
    }
    let mut dst = RgbaImage::new(width, height);
    for y in 0..height {
        let y0 = y * src.height / height;
        let y1 = ((y + 1) * src.height / height).max(y0 + 1).min(src.height);
        for x in 0..width {
            let x0 = x * src.width / width;
            let x1 = ((x + 1) * src.width / width).max(x0 + 1).min(src.width);
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let p = src.px(sx, sy);
                    for (a, c) in acc.iter_mut().zip(p) {
                        *a += u32::from(c);
                    }
                    n += 1;
                }
            }
            dst.set(
                x,
                y,
                [
                    (acc[0] / n) as u8,
                    (acc[1] / n) as u8,
                    (acc[2] / n) as u8,
                    (acc[3] / n) as u8,
                ],
            );
        }
    }
    dst
}

pub fn encode_ppm(img: &RgbaImage) -> Vec<u8> {
    let mut out = format!("P6\n{} {}\n255\n", img.width, img.height).into_bytes();
    out.reserve(img.rgba.len() / 4 * 3);
    for px in img.pixels() {
        out.extend_from_slice(&px[..3]);
    }
    out
}

pub fn encode_png(img: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    let mut encoder = png::Encoder::new(&mut buf, img.width, img.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|err| format!("png encode: {err}"))?;
    writer
        .write_image_data(&img.rgba)
        .map_err(|err| format!("png encode: {err}"))?;
    drop(writer);
    Ok(buf)
}

pub fn decode_image(bytes: &[u8]) -> Result<RgbaImage, String> {
    if bytes.starts_with(b"P6") || bytes.starts_with(b"P3") {
        return decode_ppm(bytes);
    }
    if bytes.len() >= 8 && bytes[..8] == [137, 80, 78, 71, 13, 10, 26, 10] {
        return decode_png(bytes);
    }
    if bytes.len() >= 3 && bytes[..3] == [0xff, 0xd8, 0xff] {
        return Err("jpeg is not decoded; export png".into());
    }
    Err("image is not a png or ppm".into())
}

fn decode_png(bytes: &[u8]) -> Result<RgbaImage, String> {
    let decoder = png::Decoder::new(Cursor::new(bytes));
    let mut reader = decoder
        .read_info()
        .map_err(|err| format!("png decode: {err}"))?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|err| format!("png decode: {err}"))?;
    let width = info.width;
    let height = info.height;
    let data = &buf[..info.buffer_size()];
    let rgba = match reader.info().color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(data.len() / 3 * 4);
            for px in data.as_chunks::<3>().0 {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(data.len() * 4);
            for g in data {
                out.extend_from_slice(&[*g, *g, *g, 255]);
            }
            out
        }
        other => return Err(format!("png color type {other:?} is not rgb")),
    };
    if rgba.len() != (width as usize) * (height as usize) * 4 {
        return Err("png rgba size does not match the header".into());
    }
    Ok(RgbaImage {
        width,
        height,
        rgba,
    })
}

fn decode_ppm(bytes: &[u8]) -> Result<RgbaImage, String> {
    let mut i = 0;
    let magic = ppm_token(bytes, &mut i)?;
    let width: u32 = ppm_token(bytes, &mut i)?
        .parse()
        .map_err(|_| "bad ppm width".to_string())?;
    let height: u32 = ppm_token(bytes, &mut i)?
        .parse()
        .map_err(|_| "bad ppm height".to_string())?;
    let maxval: u32 = ppm_token(bytes, &mut i)?
        .parse()
        .map_err(|_| "bad ppm maxval".to_string())?;
    if width == 0 || height == 0 || maxval == 0 || maxval > 255 {
        return Err("ppm size or maxval is out of range".into());
    }
    let count = width as usize * height as usize;
    let mut rgba = vec![255u8; count * 4];
    if magic == "P6" {
        if i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes.len() < i + count * 3 {
            return Err("truncated ppm".into());
        }
        for (n, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let s = i + n * 3;
            px[0] = scale_sample(u32::from(bytes[s]), maxval);
            px[1] = scale_sample(u32::from(bytes[s + 1]), maxval);
            px[2] = scale_sample(u32::from(bytes[s + 2]), maxval);
        }
    } else if magic == "P3" {
        for px in rgba.as_chunks_mut::<4>().0 {
            for channel in px.iter_mut().take(3) {
                let sample: u32 = ppm_token(bytes, &mut i)?
                    .parse()
                    .map_err(|_| "bad ppm sample".to_string())?;
                *channel = scale_sample(sample, maxval);
            }
        }
    } else {
        return Err(format!("unsupported ppm magic {magic}"));
    }
    Ok(RgbaImage {
        width,
        height,
        rgba,
    })
}

fn scale_sample(sample: u32, maxval: u32) -> u8 {
    if maxval == 255 {
        sample.min(255) as u8
    } else {
        (sample.min(maxval) * 255 / maxval) as u8
    }
}

fn ppm_token(bytes: &[u8], i: &mut usize) -> Result<String, String> {
    loop {
        while *i < bytes.len() && bytes[*i].is_ascii_whitespace() {
            *i += 1;
        }
        if *i < bytes.len() && bytes[*i] == b'#' {
            while *i < bytes.len() && bytes[*i] != b'\n' {
                *i += 1;
            }
            continue;
        }
        break;
    }
    let start = *i;
    while *i < bytes.len() && !bytes[*i].is_ascii_whitespace() && bytes[*i] != b'#' {
        *i += 1;
    }
    if start == *i {
        return Err("truncated ppm".into());
    }
    String::from_utf8(bytes[start..*i].to_vec()).map_err(|_| "ppm is not utf-8".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ppm_and_png_roundtrip() {
        let mut img = RgbaImage::new(2, 2);
        img.set(0, 0, [10, 20, 30, 255]);
        img.set(1, 0, [40, 50, 60, 255]);
        img.set(0, 1, [70, 80, 90, 255]);
        img.set(1, 1, [100, 110, 120, 255]);
        let ppm = decode_image(&encode_ppm(&img)).unwrap();
        assert_eq!(ppm.px(1, 1), [100, 110, 120, 255]);
        let png = decode_image(&encode_png(&img).unwrap()).unwrap();
        assert_eq!(png.rgba, img.rgba);
    }
}
