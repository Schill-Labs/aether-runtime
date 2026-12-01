//! Pure-Rust from-scratch baseline/sequential JPEG decoder (`SOF0` / `SOF1`).
//! Supports 1-component grayscale and 3-component YCbCr (4:4:4, 4:2:2, 4:2:0, 4:4:0),
//! 8-bit and 16-bit DQT tables, restart markers (`DRI`/`RSTn`), and zero external dependencies.

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10,
    17, 24, 32, 25, 18, 11, 4, 5,
    12, 19, 26, 33, 40, 48, 41, 34,
    27, 20, 13, 6, 7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36,
    29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46,
    53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Clone)]
struct HuffTable {
    /// For each bit length `len` in 1..=16: `(min_code, max_code, val_offset)`
    /// `max_code` is -1 when no codes of that length exist.
    min_code: [i32; 17],
    max_code: [i32; 17],
    val_offset: [usize; 17],
    values: Vec<u8>,
    /// Fast 8-bit peek LUT: `(symbol, bit_len)` where `bit_len == 0` means fall back to slow path.
    fast_sym: [u8; 256],
    fast_len: [u8; 256],
}

impl Default for HuffTable {
    fn default() -> Self {
        Self {
            min_code: [0; 17],
            max_code: [-1; 17],
            val_offset: [0; 17],
            values: Vec::new(),
            fast_sym: [0; 256],
            fast_len: [0; 256],
        }
    }
}

impl HuffTable {
    fn build(counts: &[u8; 16], values: Vec<u8>) -> Self {
        let mut table = Self {
            min_code: [0; 17],
            max_code: [-1; 17],
            val_offset: [0; 17],
            values,
            fast_sym: [0; 256],
            fast_len: [0; 256],
        };
        let mut code = 0i32;
        let mut offset = 0usize;
        for len in 1..=16 {
            let count = counts[len - 1] as usize;
            if count > 0 {
                table.val_offset[len] = offset;
                table.min_code[len] = code;
                let max_c = code + count as i32 - 1;
                table.max_code[len] = max_c;
                if len <= 8 {
                    let shift = 8 - len;
                    for i in 0..count {
                        let c = (code as usize + i) << shift;
                        let sym = table.values[offset + i];
                        for fill in 0..(1usize << shift) {
                            let idx = c | fill;
                            if idx < 256 {
                                table.fast_sym[idx] = sym;
                                table.fast_len[idx] = len as u8;
                            }
                        }
                    }
                }
                offset += count;
                code += count as i32;
            }
            code <<= 1;
        }
        table
    }
}

#[derive(Clone, Copy)]
struct ComponentInfo {
    id: u8,
    h_samp: usize,
    v_samp: usize,
    q_table: usize,
    dc_table: usize,
    ac_table: usize,
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u32,
    bits_left: u8,
    marker_hit: Option<u8>,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos,
            bit_buf: 0,
            bits_left: 0,
            marker_hit: None,
        }
    }

    #[inline(always)]
    fn next_entropy_byte(&mut self) -> u8 {
        if self.marker_hit.is_some() {
            return 0;
        }
        while self.pos < self.data.len() {
            let b = self.data[self.pos];
            self.pos += 1;
            if b != 0xFF {
                return b;
            }
            while self.pos < self.data.len() && self.data[self.pos] == 0xFF {
                self.pos += 1;
            }
            if self.pos >= self.data.len() {
                self.marker_hit = Some(0xD9);
                return 0;
            }
            let next = self.data[self.pos];
            self.pos += 1;
            if next == 0x00 {
                return 0xFF;
            }
            self.marker_hit = Some(next);
            return 0;
        }
        0
    }

    #[inline(always)]
    fn ensure_bits(&mut self, n: u8) {
        while self.bits_left < n {
            let byte = self.next_entropy_byte() as u32;
            self.bit_buf = (self.bit_buf << 8) | byte;
            self.bits_left += 8;
        }
    }

    #[inline(always)]
    fn read_bits(&mut self, n: u8) -> u16 {
        if n == 0 {
            return 0;
        }
        self.ensure_bits(n);
        self.bits_left -= n;
        ((self.bit_buf >> self.bits_left) & ((1u32 << n) - 1)) as u16
    }

    #[inline(always)]
    fn decode_huff(&mut self, table: &HuffTable) -> Result<u8, String> {
        self.ensure_bits(8);
        let peek8 = ((self.bit_buf >> (self.bits_left - 8)) & 0xFF) as usize;
        let fast_len = table.fast_len[peek8];
        if fast_len != 0 {
            self.bits_left -= fast_len;
            return Ok(table.fast_sym[peek8]);
        }
        let mut code = ((self.bit_buf >> (self.bits_left - 8)) & 0xFF) as i32;
        self.bits_left -= 8;
        for len in 9..=16 {
            self.ensure_bits(1);
            self.bits_left -= 1;
            code = (code << 1) | (((self.bit_buf >> self.bits_left) & 1) as i32);
            let max_c = table.max_code[len];
            if max_c >= 0 && code <= max_c {
                let idx = table.val_offset[len] + (code - table.min_code[len]) as usize;
                return table
                    .values
                    .get(idx)
                    .copied()
                    .ok_or_else(|| "JPEG Huffman value index out of range".into());
            }
        }
        Err("invalid JPEG Huffman code".into())
    }

    fn consume_restart(&mut self) -> Result<(), String> {
        self.bit_buf = 0;
        self.bits_left = 0;
        if let Some(m) = self.marker_hit.take() {
            if (0xD0..=0xD7).contains(&m) || m == 0xD9 {
                return Ok(());
            }
        }
        while self.pos + 1 < self.data.len() {
            if self.data[self.pos] == 0xFF {
                let mut p = self.pos + 1;
                while p < self.data.len() && self.data[p] == 0xFF {
                    p += 1;
                }
                if p < self.data.len() {
                    let m = self.data[p];
                    if (0xD0..=0xD7).contains(&m) || m == 0xD9 {
                        self.pos = p + 1;
                        return Ok(());
                    }
                    if m == 0x00 {
                        self.pos = p + 1;
                        continue;
                    }
                }
            }
            self.pos += 1;
        }
        Ok(())
    }
}

#[inline(always)]
fn receive_extend(bits: u16, cat: u8) -> i32 {
    if cat == 0 {
        return 0;
    }
    let thresh = 1i32 << (cat - 1);
    let val = bits as i32;
    if val < thresh {
        val - (1i32 << cat) + 1
    } else {
        val
    }
}

struct IdctTable([[f32; 8]; 8]);

fn build_idct_table() -> IdctTable {
    let mut c = [[0.0f32; 8]; 8];
    let inv_sqrt2 = std::f32::consts::FRAC_1_SQRT_2;
    for u in 0..8 {
        let cu = if u == 0 { inv_sqrt2 } else { 1.0 };
        for x in 0..8 {
            c[u][x] = 0.5 * cu * (((2 * x + 1) * u) as f32 * std::f32::consts::PI / 16.0).cos();
        }
    }
    IdctTable(c)
}

#[inline]
fn idct_block(coeffs: &[f32; 64], table: &IdctTable, out: &mut [f32; 64]) {
    let mut tmp = [0.0f32; 64];
    for row in 0..8 {
        let base = row * 8;
        let c0 = coeffs[base];
        let c1 = coeffs[base + 1];
        let c2 = coeffs[base + 2];
        let c3 = coeffs[base + 3];
        let c4 = coeffs[base + 4];
        let c5 = coeffs[base + 5];
        let c6 = coeffs[base + 6];
        let c7 = coeffs[base + 7];
        // Fast zero-tail skip for sparse AC rows
        if c1 == 0.0 && c2 == 0.0 && c3 == 0.0 && c4 == 0.0 && c5 == 0.0 && c6 == 0.0 && c7 == 0.0 {
            let dc = c0 * table.0[0][0];
            tmp[base..base + 8].fill(dc);
            continue;
        }
        for x in 0..8 {
            tmp[base + x] = c0 * table.0[0][x]
                + c1 * table.0[1][x]
                + c2 * table.0[2][x]
                + c3 * table.0[3][x]
                + c4 * table.0[4][x]
                + c5 * table.0[5][x]
                + c6 * table.0[6][x]
                + c7 * table.0[7][x];
        }
    }
    for col in 0..8 {
        for y in 0..8 {
            let mut sum = 0.0f32;
            for u in 0..8 {
                sum += tmp[u * 8 + col] * table.0[u][y];
            }
            out[y * 8 + col] = (sum + 128.0).clamp(0.0, 255.0);
        }
    }
}

/// Decode a baseline or extended sequential JPEG byte buffer into `(width, height, rgba8)`.
pub fn decode_jpeg_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return Err("missing JPEG SOI marker".into());
    }
    let mut pos = 2usize;
    let mut q_tables = [[1u16; 64]; 4];
    let mut dc_tables = [HuffTable::default(), HuffTable::default(), HuffTable::default(), HuffTable::default()];
    let mut ac_tables = [HuffTable::default(), HuffTable::default(), HuffTable::default(), HuffTable::default()];
    let mut width = 0usize;
    let mut height = 0usize;
    let mut components: Vec<ComponentInfo> = Vec::new();
    let mut restart_interval = 0usize;

    while pos < bytes.len() {
        while pos < bytes.len() && bytes[pos] != 0xFF {
            pos += 1;
        }
        while pos < bytes.len() && bytes[pos] == 0xFF {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let marker = bytes[pos];
        pos += 1;
        if marker == 0xD9 {
            return Err("unexpected EOI before SOS in JPEG".into());
        }
        if marker == 0x00 || (0xD0..=0xD8).contains(&marker) || marker == 0x01 {
            continue;
        }
        if pos + 2 > bytes.len() {
            return Err("truncated JPEG marker length".into());
        }
        let seg_len = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        if seg_len < 2 || pos + seg_len > bytes.len() {
            return Err(format!("invalid JPEG marker 0x{marker:02X} length {seg_len}"));
        }
        let payload = &bytes[pos + 2..pos + seg_len];
        pos += seg_len;

        match marker {
            0xDB => {
                // DQT
                let mut i = 0usize;
                while i < payload.len() {
                    let pq_tq = payload[i];
                    i += 1;
                    let pq = (pq_tq >> 4) as usize;
                    let tq = (pq_tq & 0x0F) as usize;
                    if tq >= 4 {
                        return Err("invalid DQT table index".into());
                    }
                    if pq == 0 {
                        if i + 64 > payload.len() {
                            return Err("truncated 8-bit DQT".into());
                        }
                        for k in 0..64 {
                            q_tables[tq][k] = payload[i + k] as u16;
                        }
                        i += 64;
                    } else if pq == 1 {
                        if i + 128 > payload.len() {
                            return Err("truncated 16-bit DQT".into());
                        }
                        for k in 0..64 {
                            q_tables[tq][k] = u16::from_be_bytes([payload[i + k * 2], payload[i + k * 2 + 1]]);
                        }
                        i += 128;
                    } else {
                        return Err("unsupported DQT precision".into());
                    }
                }
            }
            0xC4 => {
                // DHT
                let mut i = 0usize;
                while i < payload.len() {
                    let tc_th = payload[i];
                    i += 1;
                    let tc = (tc_th >> 4) as usize;
                    let th = (tc_th & 0x0F) as usize;
                    if tc > 1 || th >= 4 || i + 16 > payload.len() {
                        return Err("invalid DHT header".into());
                    }
                    let mut counts = [0u8; 16];
                    counts.copy_from_slice(&payload[i..i + 16]);
                    i += 16;
                    let total: usize = counts.iter().map(|&c| c as usize).sum();
                    if i + total > payload.len() {
                        return Err("truncated DHT symbol list".into());
                    }
                    let values = payload[i..i + total].to_vec();
                    i += total;
                    let huff = HuffTable::build(&counts, values);
                    if tc == 0 {
                        dc_tables[th] = huff;
                    } else {
                        ac_tables[th] = huff;
                    }
                }
            }
            0xDD => {
                if payload.len() >= 2 {
                    restart_interval = u16::from_be_bytes([payload[0], payload[1]]) as usize;
                }
            }
            0xC0 | 0xC1 => {
                if payload.len() < 6 {
                    return Err("truncated SOF marker".into());
                }
                let precision = payload[0];
                if precision != 8 {
                    return Err(format!("unsupported JPEG precision {precision}-bit"));
                }
                height = u16::from_be_bytes([payload[1], payload[2]]) as usize;
                width = u16::from_be_bytes([payload[3], payload[4]]) as usize;
                let ncomp = payload[5] as usize;
                if !matches!(ncomp, 1 | 3) || payload.len() < 6 + ncomp * 3 || width == 0 || height == 0 {
                    return Err("unsupported JPEG SOF component count or dimensions".into());
                }
                components.clear();
                for c in 0..ncomp {
                    let off = 6 + c * 3;
                    let id = payload[off];
                    let hv = payload[off + 1];
                    let tq = payload[off + 2] as usize;
                    let h = ((hv >> 4) as usize).max(1);
                    let v = ((hv & 0x0F) as usize).max(1);
                    if tq >= 4 {
                        return Err("invalid component Q-table index".into());
                    }
                    components.push(ComponentInfo {
                        id,
                        h_samp: h,
                        v_samp: v,
                        q_table: tq,
                        dc_table: 0,
                        ac_table: 0,
                    });
                }
            }
            0xC2 => {
                return Err("progressive JPEG (SOF2) is not supported by pure-Rust baseline decoder".into());
            }
            0xDA => {
                // SOS
                if components.is_empty() || payload.is_empty() {
                    return Err("SOS before SOF0 in JPEG".into());
                }
                let ns = payload[0] as usize;
                if ns != components.len() || payload.len() < 1 + ns * 2 + 3 {
                    return Err("non-interleaved or truncated SOS in JPEG".into());
                }
                for s in 0..ns {
                    let cs = payload[1 + s * 2];
                    let td_ta = payload[2 + s * 2];
                    let comp = components
                        .iter_mut()
                        .find(|c| c.id == cs)
                        .ok_or("SOS references unknown component")?;
                    comp.dc_table = ((td_ta >> 4) as usize).min(3);
                    comp.ac_table = ((td_ta & 0x0F) as usize).min(3);
                }

                // Decode entropy scan cleanly into component planes.
                let max_h = components.iter().map(|c| c.h_samp).max().unwrap_or(1);
                let max_v = components.iter().map(|c| c.v_samp).max().unwrap_or(1);
                let mcu_w = 8 * max_h;
                let mcu_h = 8 * max_v;
                let mcus_x = width.div_ceil(mcu_w);
                let mcus_y = height.div_ceil(mcu_h);

                let mut planes: Vec<Vec<f32>> = components
                    .iter()
                    .map(|c| vec![128.0f32; (mcus_x * c.h_samp * 8) * (mcus_y * c.v_samp * 8)])
                    .collect();

                let idct_table = build_idct_table();
                let mut reader = BitReader::new(bytes, pos);
                let mut dc_pred = vec![0i32; components.len()];
                let mut mcus_done = 0usize;
                let total_mcus = mcus_x * mcus_y;

                for my in 0..mcus_y {
                    for mx in 0..mcus_x {
                        if restart_interval > 0 && mcus_done > 0 && mcus_done % restart_interval == 0 {
                            reader.consume_restart()?;
                            dc_pred.fill(0);
                        }
                        for (ci, comp) in components.iter().enumerate() {
                            let plane_w = mcus_x * comp.h_samp * 8;
                            let dc_tab = &dc_tables[comp.dc_table];
                            let ac_tab = &ac_tables[comp.ac_table];
                            let qt = &q_tables[comp.q_table];

                            for v in 0..comp.v_samp {
                                for h in 0..comp.h_samp {
                                    let mut dequant = [0.0f32; 64];
                                    let dc_cat = reader.decode_huff(dc_tab)?;
                                    let dc_bits = reader.read_bits(dc_cat);
                                    dc_pred[ci] += receive_extend(dc_bits, dc_cat);
                                    dequant[0] = (dc_pred[ci] * qt[0] as i32) as f32;

                                    let mut k = 1usize;
                                    while k < 64 {
                                        let rs = reader.decode_huff(ac_tab)?;
                                        if rs == 0x00 {
                                            break;
                                        }
                                        if rs == 0xF0 {
                                            k += 16;
                                            continue;
                                        }
                                        let run = (rs >> 4) as usize;
                                        let cat = rs & 0x0F;
                                        k += run;
                                        if k >= 64 {
                                            return Err("JPEG AC coefficient overflow".into());
                                        }
                                        let ac_bits = reader.read_bits(cat);
                                        let ac_val = receive_extend(ac_bits, cat);
                                        dequant[ZIGZAG[k]] = (ac_val * qt[k] as i32) as f32;
                                        k += 1;
                                    }

                                    let mut block = [0.0f32; 64];
                                    idct_block(&dequant, &idct_table, &mut block);

                                    let bx = (mx * comp.h_samp + h) * 8;
                                    let by = (my * comp.v_samp + v) * 8;
                                    for py in 0..8 {
                                        let dst_row = (by + py) * plane_w + bx;
                                        planes[ci][dst_row..dst_row + 8]
                                            .copy_from_slice(&block[py * 8..py * 8 + 8]);
                                    }
                                }
                            }
                        }
                        mcus_done += 1;
                        if mcus_done == total_mcus {
                            break;
                        }
                    }
                }

                let mut rgba = vec![255u8; width * height * 4];
                if components.len() == 1 {
                    let plane_w = mcus_x * components[0].h_samp * 8;
                    for y in 0..height {
                        for x in 0..width {
                            let luma = planes[0][y * plane_w + x].round().clamp(0.0, 255.0) as u8;
                            let o = (y * width + x) * 4;
                            rgba[o] = luma;
                            rgba[o + 1] = luma;
                            rgba[o + 2] = luma;
                            rgba[o + 3] = 255;
                        }
                    }
                } else {
                    let pw0 = mcus_x * components[0].h_samp * 8;
                    let pw1 = mcus_x * components[1].h_samp * 8;
                    let pw2 = mcus_x * components[2].h_samp * 8;
                    let (h0, v0) = (components[0].h_samp, components[0].v_samp);
                    let (h1, v1) = (components[1].h_samp, components[1].v_samp);
                    let (h2, v2) = (components[2].h_samp, components[2].v_samp);

                    for y in 0..height {
                        let y0 = (y * v0) / max_v;
                        let y1 = (y * v1) / max_v;
                        let y2 = (y * v2) / max_v;
                        for x in 0..width {
                            let x0 = (x * h0) / max_h;
                            let x1 = (x * h1) / max_h;
                            let x2 = (x * h2) / max_h;
                            let yy = planes[0][y0 * pw0 + x0];
                            let cb = planes[1][y1 * pw1 + x1] - 128.0;
                            let cr = planes[2][y2 * pw2 + x2] - 128.0;
                            let r = (yy + 1.402 * cr).round().clamp(0.0, 255.0) as u8;
                            let g = (yy - 0.344136 * cb - 0.714136 * cr).round().clamp(0.0, 255.0) as u8;
                            let b = (yy + 1.772 * cb).round().clamp(0.0, 255.0) as u8;
                            let o = (y * width + x) * 4;
                            rgba[o] = r;
                            rgba[o + 1] = g;
                            rgba[o + 2] = b;
                            rgba[o + 3] = 255;
                        }
                    }
                }

                return Ok((width as u32, height as u32, rgba));
            }
            _ => {}
        }
    }

    Err("no SOS entropy scan found in JPEG".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn decodes_minimal_synthetic_grayscale_baseline_jpeg() {
        // Minimal valid 8x8 uniform-quantized grayscale SOF0 JPEG (all-zero AC, DC=+2 -> ~132 luma)
        let mut jpg: Vec<u8> = vec![
            0xFF, 0xD8, // SOI
            0xFF, 0xDB, 0x00, 0x43, 0x00, // DQT id=0 8-bit
        ];
        jpg.extend_from_slice(&[16u8; 64]);
        jpg.extend_from_slice(&[
            0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x08, 0x00, 0x08, 0x01, 0x01, 0x11, 0x00, // SOF0 8x8 1-comp
            0xFF, 0xC4, 0x00, 0x15, 0x00, // DHT DC id=0: length-2 codes for cat=0 (`00`) and cat=2 (`01`)
            0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x02,
            0xFF, 0xC4, 0x00, 0x14, 0x10, // DHT AC id=0: length-1 code `0` -> EOB (0x00)
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00,
            0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00, // SOS
            // DC cat=2 (`01`) + val=`10` (+2 * q0(=16) => +32 / 8 = +4 + 128 = 132) + EOB (`0`) -> 0b01_10_0_111 = 0x67
            0x67,
            0xFF, 0xD9, // EOI
        ]);
        let (w, h, rgba) = decode_jpeg_rgba(&jpg).unwrap();
        assert_eq!((w, h), (8, 8));
        assert_eq!(rgba.len(), 256);
        assert!(rgba.chunks_exact(4).all(|px| px == [132, 132, 132, 255]));
    }

    #[test]
    fn decodes_all_65_sponza_jpegs_in_pure_rust() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../evidence/sponza-source");
        if !dir.is_dir() {
            return;
        }
        let mut count = 0usize;
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("jpg") {
                let bytes = std::fs::read(&p).unwrap();
                let (w, h, rgba) = decode_jpeg_rgba(&bytes)
                    .unwrap_or_else(|e| panic!("failed {}: {e}", p.display()));
                assert!(w > 0 && h > 0);
                assert_eq!(rgba.len(), (w * h * 4) as usize);
                count += 1;
            }
        }
        assert_eq!(count, 65);
    }
}
