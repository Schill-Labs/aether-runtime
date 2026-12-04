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
        if self.pos < self.data.len() {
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
        debug_assert!(n <= 16);
        let n = n.min(16);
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
        debug_assert!(n <= 16);
        if n > 16 {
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
    debug_assert!(cat <= 15);
    if cat > 15 {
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
    for (u, row) in c.iter_mut().enumerate() {
        let cu = if u == 0 { inv_sqrt2 } else { 1.0 };
        for (x, dst) in row.iter_mut().enumerate() {
            *dst = 0.5 * cu * (((2 * x + 1) * u) as f32 * std::f32::consts::PI / 16.0).cos();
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
                let _ = crate::asset_import::validate_image_dimensions(
                    "JPEG",
                    width as u32,
                    height as u32,
                    4,
                )?;
                components.clear();
                for c in 0..ncomp {
                    let off = 6 + c * 3;
                    let id = payload[off];
                    let hv = payload[off + 1];
                    let tq = payload[off + 2] as usize;
                    let h = (hv >> 4) as usize;
                    let v = (hv & 0x0F) as usize;
                    if !(1..=4).contains(&h) || !(1..=4).contains(&v) {
                        return Err(format!(
                            "invalid JPEG component sampling factor h={h}, v={v} (expected 1..=4)"
                        ));
                    }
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

                if pos >= bytes.len() {
                    return Err("empty SOS entropy scan in JPEG".into());
                }

                // Decode entropy scan cleanly into component planes.
                let max_h = components.iter().map(|c| c.h_samp).max().unwrap_or(0);
                let max_v = components.iter().map(|c| c.v_samp).max().unwrap_or(0);
                if max_h == 0 || max_v == 0 {
                    return Err("invalid JPEG sampling factors (max_h or max_v is 0)".into());
                }
                let mcu_w = 8usize
                    .checked_mul(max_h)
                    .ok_or("JPEG MCU width overflow")?;
                let mcu_h = 8usize
                    .checked_mul(max_v)
                    .ok_or("JPEG MCU height overflow")?;
                let mcus_x = width.div_ceil(mcu_w);
                let mcus_y = height.div_ceil(mcu_h);
                let total_mcus = mcus_x
                    .checked_mul(mcus_y)
                    .ok_or("JPEG total MCU count overflow")?;

                let mut total_plane_bytes = 0usize;
                let mut plane_samples = Vec::with_capacity(components.len());
                let mut blocks_per_mcu = 0usize;
                for c in &components {
                    let pw = mcus_x
                        .checked_mul(c.h_samp)
                        .and_then(|v| v.checked_mul(8))
                        .ok_or("JPEG plane width overflow")?;
                    let ph = mcus_y
                        .checked_mul(c.v_samp)
                        .and_then(|v| v.checked_mul(8))
                        .ok_or("JPEG plane height overflow")?;
                    let samples = pw
                        .checked_mul(ph)
                        .ok_or("JPEG plane sample count overflow")?;
                    let plane_bytes = samples
                        .checked_mul(std::mem::size_of::<f32>())
                        .ok_or("JPEG plane byte size overflow")?;
                    total_plane_bytes = total_plane_bytes
                        .checked_add(plane_bytes)
                        .ok_or("JPEG total plane byte size overflow")?;
                    plane_samples.push(samples);
                    let comp_blocks = c
                        .h_samp
                        .checked_mul(c.v_samp)
                        .ok_or("JPEG component block count overflow")?;
                    blocks_per_mcu = blocks_per_mcu
                        .checked_add(comp_blocks)
                        .ok_or("JPEG MCU block count overflow")?;
                }
                if total_plane_bytes > crate::asset_import::MAX_DECODED_IMAGE_BYTES {
                    return Err(format!(
                        "JPEG decode error: component planes require {total_plane_bytes} bytes, exceeding cap {}",
                        crate::asset_import::MAX_DECODED_IMAGE_BYTES
                    ));
                }
                // Every 8x8 block in baseline/sequential JPEG requires at least 2 bits (DC + AC EOB),
                // so a scan with far fewer than total_blocks / 8 bytes is truncated/malformed.
                let total_blocks = total_mcus.saturating_mul(blocks_per_mcu);
                let remaining_scan_bytes = bytes.len() - pos;
                if remaining_scan_bytes < total_blocks / 8 {
                    return Err(format!(
                        "truncated JPEG entropy scan ({remaining_scan_bytes} bytes for {total_blocks} blocks)"
                    ));
                }

                let mut planes: Vec<Vec<f32>> = plane_samples
                    .into_iter()
                    .map(|samples| vec![128.0f32; samples])
                    .collect();

                let idct_table = build_idct_table();
                let mut reader = BitReader::new(bytes, pos);
                let mut dc_pred = vec![0i32; components.len()];
                let mut mcus_done = 0usize;

                for my in 0..mcus_y {
                    for mx in 0..mcus_x {
                        if restart_interval > 0
                            && mcus_done > 0
                            && mcus_done.is_multiple_of(restart_interval)
                        {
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
                                    if dc_cat > 15 {
                                        return Err(format!("invalid JPEG DC category {dc_cat}"));
                                    }
                                    let dc_bits = reader.read_bits(dc_cat);
                                    dc_pred[ci] = dc_pred[ci]
                                        .wrapping_add(receive_extend(dc_bits, dc_cat));
                                    dequant[0] = (dc_pred[ci].wrapping_mul(qt[0] as i32)) as f32;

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
                                        debug_assert!(cat <= 15);
                                        if cat > 15 {
                                            return Err(format!("invalid JPEG AC category {cat}"));
                                        }
                                        k += run;
                                        if k >= 64 {
                                            return Err("JPEG AC coefficient overflow".into());
                                        }
                                        let ac_bits = reader.read_bits(cat);
                                        let ac_val = receive_extend(ac_bits, cat);
                                        dequant[ZIGZAG[k]] =
                                            (ac_val.wrapping_mul(qt[k] as i32)) as f32;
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

// ============================================================================
// Pure-Rust Fast Baseline 4:2:0 YCbCr JPEG Encoder (Zero Dependencies)
// ============================================================================

const STD_LUMA_QUANT: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61,
    12, 12, 14, 19, 26, 58, 60, 55,
    14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62,
    18, 22, 37, 56, 68, 109, 103, 77,
    24, 35, 55, 64, 81, 104, 113, 92,
    49, 64, 78, 87, 103, 121, 120, 101,
    72, 92, 95, 98, 112, 100, 103, 99,
];

const STD_CHROMA_QUANT: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99,
    18, 21, 26, 66, 99, 99, 99, 99,
    24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
];

const STD_DC_LUM_NRCODES: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const STD_DC_LUM_VALUES: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const STD_DC_CHR_NRCODES: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const STD_DC_CHR_VALUES: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

const STD_AC_LUM_NRCODES: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125];
const STD_AC_LUM_VALUES: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xA1, 0x08, 0x23, 0x42, 0xB1, 0xC1, 0x15, 0x52, 0xD1, 0xF0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0A, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2A, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7,
    0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3, 0xC4, 0xC5,
    0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xE1, 0xE2,
    0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8,
    0xF9, 0xFA,
];

const STD_AC_CHR_NRCODES: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 119];
const STD_AC_CHR_VALUES: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71,
    0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xA1, 0xB1, 0xC1, 0x09, 0x23, 0x33, 0x52, 0xF0,
    0x15, 0x62, 0x72, 0xD1, 0x0A, 0x16, 0x24, 0x34, 0xE1, 0x25, 0xF1, 0x17, 0x18, 0x19, 0x1A, 0x26,
    0x27, 0x28, 0x29, 0x2A, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
    0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
    0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
    0x88, 0x89, 0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5,
    0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3,
    0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA,
    0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8,
    0xF9, 0xFA,
];

fn build_enc_huff(counts: &[u8; 16], values: &[u8]) -> [(u16, u8); 256] {
    let mut lut = [(0u16, 0u8); 256];
    let mut code = 0u32;
    let mut idx = 0usize;
    for len in 1..=16u8 {
        let n = counts[(len - 1) as usize] as usize;
        for _ in 0..n {
            if idx < values.len() {
                lut[values[idx] as usize] = (code as u16, len);
                idx += 1;
            }
            code += 1;
        }
        code <<= 1;
    }
    lut
}

fn scale_quant_table(base: &[u8; 64], quality: u8) -> [u8; 64] {
    let q = quality.clamp(10, 98) as u32;
    let scale = if q < 50 { 5000 / q } else { 200 - q * 2 };
    let mut out = [1u8; 64];
    for i in 0..64 {
        let v = (base[i] as u32 * scale + 50) / 100;
        out[i] = v.clamp(1, 255) as u8;
    }
    out
}

fn build_dct_basis() -> [[f32; 8]; 8] {
    let mut t = [[0.0f32; 8]; 8];
    let inv_sqrt2 = std::f32::consts::FRAC_1_SQRT_2;
    for (u, row) in t.iter_mut().enumerate() {
        let alpha = if u == 0 { inv_sqrt2 } else { 1.0 };
        for (x, dst) in row.iter_mut().enumerate() {
            *dst = 0.5 * alpha * (((2 * x + 1) * u) as f32 * std::f32::consts::PI / 16.0).cos();
        }
    }
    t
}

#[inline]
fn forward_dct_quant_zigzag(
    block: &[f32; 64],
    basis: &[[f32; 8]; 8],
    inv_quant: &[f32; 64],
) -> [i16; 64] {
    let mut tmp = [0.0f32; 64];
    // Row 1D DCT
    for y in 0..8 {
        let row = y * 8;
        let r0 = block[row];
        let r1 = block[row + 1];
        let r2 = block[row + 2];
        let r3 = block[row + 3];
        let r4 = block[row + 4];
        let r5 = block[row + 5];
        let r6 = block[row + 6];
        let r7 = block[row + 7];
        for u in 0..8 {
            let b = &basis[u];
            tmp[row + u] = r0 * b[0]
                + r1 * b[1]
                + r2 * b[2]
                + r3 * b[3]
                + r4 * b[4]
                + r5 * b[5]
                + r6 * b[6]
                + r7 * b[7];
        }
    }
    // Column 1D DCT -> quantize directly in natural order, then zigzag
    let mut nat = [0i16; 64];
    for u in 0..8 {
        let c0 = tmp[u];
        let c1 = tmp[8 + u];
        let c2 = tmp[16 + u];
        let c3 = tmp[24 + u];
        let c4 = tmp[32 + u];
        let c5 = tmp[40 + u];
        let c6 = tmp[48 + u];
        let c7 = tmp[56 + u];
        for (v, b) in basis.iter().enumerate() {
            let sum = c0 * b[0]
                + c1 * b[1]
                + c2 * b[2]
                + c3 * b[3]
                + c4 * b[4]
                + c5 * b[5]
                + c6 * b[6]
                + c7 * b[7];
            let idx = v * 8 + u;
            nat[idx] = (sum * inv_quant[idx]).round().clamp(-2047.0, 2047.0) as i16;
        }
    }
    let mut zz = [0i16; 64];
    for i in 0..64 {
        zz[i] = nat[ZIGZAG[i]];
    }
    zz
}

struct JpegBitWriter {
    buf: Vec<u8>,
    bit_buf: u64,
    bit_count: u32,
}

impl JpegBitWriter {
    fn new(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
            bit_buf: 0,
            bit_count: 0,
        }
    }

    #[inline]
    fn write_bits(&mut self, bits: u16, len: u8) {
        if len == 0 {
            return;
        }
        self.bit_buf = (self.bit_buf << len) | (bits as u64 & ((1u64 << len) - 1));
        self.bit_count += len as u32;
        while self.bit_count >= 8 {
            self.bit_count -= 8;
            let byte = ((self.bit_buf >> self.bit_count) & 0xFF) as u8;
            self.buf.push(byte);
            if byte == 0xFF {
                self.buf.push(0x00);
            }
        }
    }

    fn flush_pad(&mut self) {
        if self.bit_count > 0 {
            let pad = (8 - self.bit_count) as u8;
            self.write_bits((1u16 << pad) - 1, pad);
        }
    }
}

#[inline]
fn encode_vlc(val: i16) -> (u8, u16) {
    if val == 0 {
        return (0, 0);
    }
    let abs = val.unsigned_abs();
    let cat = (16 - abs.leading_zeros()) as u8;
    let bits = if val > 0 {
        val as u16
    } else {
        ((1i32 << cat) - 1 + val as i32) as u16
    };
    (cat, bits)
}

#[inline]
fn write_block_entropy(
    bw: &mut JpegBitWriter,
    zz: &[i16; 64],
    prev_dc: &mut i16,
    dc_lut: &[(u16, u8); 256],
    ac_lut: &[(u16, u8); 256],
) {
    let diff = zz[0] - *prev_dc;
    *prev_dc = zz[0];
    let (dc_cat, dc_bits) = encode_vlc(diff);
    let (hcode, hlen) = dc_lut[dc_cat as usize];
    bw.write_bits(hcode, hlen);
    bw.write_bits(dc_bits, dc_cat);

    let mut last_nz = 63usize;
    while last_nz > 0 && zz[last_nz] == 0 {
        last_nz -= 1;
    }
    if last_nz == 0 {
        let (eob_c, eob_l) = ac_lut[0x00];
        bw.write_bits(eob_c, eob_l);
        return;
    }

    let mut run = 0u8;
    for &coef in &zz[1..=last_nz] {
        if coef == 0 {
            run += 1;
            if run == 16 {
                let (zrl_c, zrl_l) = ac_lut[0xF0];
                bw.write_bits(zrl_c, zrl_l);
                run = 0;
            }
        } else {
            let (cat, bits) = encode_vlc(coef);
            let sym = ((run << 4) | cat) as usize;
            let (ac_c, ac_l) = ac_lut[sym];
            bw.write_bits(ac_c, ac_l);
            bw.write_bits(bits, cat);
            run = 0;
        }
    }
    if last_nz < 63 {
        let (eob_c, eob_l) = ac_lut[0x00];
        bw.write_bits(eob_c, eob_l);
    }
}

fn push_dht(out: &mut Vec<u8>, tc_th: u8, counts: &[u8; 16], values: &[u8]) {
    let len = (2 + 1 + 16 + values.len()) as u16;
    out.extend_from_slice(&[0xFF, 0xC4, (len >> 8) as u8, (len & 0xFF) as u8, tc_th]);
    out.extend_from_slice(counts);
    out.extend_from_slice(values);
}

/// Fast, zero-dependency pure-Rust Baseline 4:2:0 YCbCr JPEG encoder for ultra-low-latency viewport streaming.
pub fn encode_jpeg_rgba(rgba: &[u8], width: u32, height: u32, quality: u8) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return Vec::new();
    }

    let q_luma = scale_quant_table(&STD_LUMA_QUANT, quality);
    let q_chroma = scale_quant_table(&STD_CHROMA_QUANT, quality);
    let mut inv_q_luma = [0.0f32; 64];
    let mut inv_q_chroma = [0.0f32; 64];
    for i in 0..64 {
        inv_q_luma[i] = 1.0 / (q_luma[i] as f32);
        inv_q_chroma[i] = 1.0 / (q_chroma[i] as f32);
    }

    let dc_lum = build_enc_huff(&STD_DC_LUM_NRCODES, &STD_DC_LUM_VALUES);
    let dc_chr = build_enc_huff(&STD_DC_CHR_NRCODES, &STD_DC_CHR_VALUES);
    let ac_lum = build_enc_huff(&STD_AC_LUM_NRCODES, &STD_AC_LUM_VALUES);
    let ac_chr = build_enc_huff(&STD_AC_CHR_NRCODES, &STD_AC_CHR_VALUES);
    let basis = build_dct_basis();

    let mut bw = JpegBitWriter::new((w * h / 6).max(4096));

    // SOI + APP0 (JFIF 1.01)
    bw.buf.extend_from_slice(&[
        0xFF, 0xD8,
        0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00,
    ]);

    // DQT 0 (Luma) & DQT 1 (Chroma) in zigzag order
    bw.buf.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, 0x00]);
    for &zi in &ZIGZAG {
        bw.buf.push(q_luma[zi]);
    }
    bw.buf.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, 0x01]);
    for &zi in &ZIGZAG {
        bw.buf.push(q_chroma[zi]);
    }

    // SOF0 (Baseline DCT, 3 components, Y=2x2, Cb=1x1, Cr=1x1)
    bw.buf.extend_from_slice(&[
        0xFF, 0xC0, 0x00, 0x11, 0x08,
        (height >> 8) as u8, (height & 0xFF) as u8,
        (width >> 8) as u8, (width & 0xFF) as u8,
        0x03,
        0x01, 0x22, 0x00, // Y:  h=2, v=2, q=0
        0x02, 0x11, 0x01, // Cb: h=1, v=1, q=1
        0x03, 0x11, 0x01, // Cr: h=1, v=1, q=1
    ]);

    // DHT (DC0, AC0, DC1, AC1)
    push_dht(&mut bw.buf, 0x00, &STD_DC_LUM_NRCODES, &STD_DC_LUM_VALUES);
    push_dht(&mut bw.buf, 0x10, &STD_AC_LUM_NRCODES, &STD_AC_LUM_VALUES);
    push_dht(&mut bw.buf, 0x01, &STD_DC_CHR_NRCODES, &STD_DC_CHR_VALUES);
    push_dht(&mut bw.buf, 0x11, &STD_AC_CHR_NRCODES, &STD_AC_CHR_VALUES);

    // SOS
    bw.buf.extend_from_slice(&[
        0xFF, 0xDA, 0x00, 0x0C, 0x03,
        0x01, 0x00,
        0x02, 0x11,
        0x03, 0x11,
        0x00, 0x3F, 0x00,
    ]);

    let mut prev_y = 0i16;
    let mut prev_cb = 0i16;
    let mut prev_cr = 0i16;
    let mut y_blocks = [[0.0f32; 64]; 4];
    let mut cb_block = [0.0f32; 64];
    let mut cr_block = [0.0f32; 64];

    let max_x = w - 1;
    let max_y = h - 1;
    for mcu_y in (0..h).step_by(16) {
        for mcu_x in (0..w).step_by(16) {
            for cy in 0..8usize {
                let sy0 = (mcu_y + cy * 2).min(max_y);
                let sy1 = (mcu_y + cy * 2 + 1).min(max_y);
                let row0 = sy0 * w;
                let row1 = sy1 * w;
                let by_top = (cy & 3) * 2;
                let b_row = if cy < 4 { 0 } else { 2 };
                for cx in 0..8usize {
                    let sx0 = (mcu_x + cx * 2).min(max_x);
                    let sx1 = (mcu_x + cx * 2 + 1).min(max_x);
                    let p00 = (row0 + sx0) * 4;
                    let p01 = (row0 + sx1) * 4;
                    let p10 = (row1 + sx0) * 4;
                    let p11 = (row1 + sx1) * 4;

                    let r00 = rgba[p00] as f32;
                    let g00 = rgba[p00 + 1] as f32;
                    let b00 = rgba[p00 + 2] as f32;
                    let r01 = rgba[p01] as f32;
                    let g01 = rgba[p01 + 1] as f32;
                    let b01 = rgba[p01 + 2] as f32;
                    let r10 = rgba[p10] as f32;
                    let g10 = rgba[p10 + 1] as f32;
                    let b10 = rgba[p10 + 2] as f32;
                    let r11 = rgba[p11] as f32;
                    let g11 = rgba[p11 + 1] as f32;
                    let b11 = rgba[p11 + 2] as f32;

                    let b_idx = b_row + if cx < 4 { 0 } else { 1 };
                    let bx = (cx & 3) * 2;
                    let i00 = by_top * 8 + bx;
                    y_blocks[b_idx][i00] = 0.299 * r00 + 0.587 * g00 + 0.114 * b00 - 128.0;
                    y_blocks[b_idx][i00 + 1] = 0.299 * r01 + 0.587 * g01 + 0.114 * b01 - 128.0;
                    y_blocks[b_idx][i00 + 8] = 0.299 * r10 + 0.587 * g10 + 0.114 * b10 - 128.0;
                    y_blocks[b_idx][i00 + 9] = 0.299 * r11 + 0.587 * g11 + 0.114 * b11 - 128.0;

                    let r_avg = 0.25 * (r00 + r01 + r10 + r11);
                    let g_avg = 0.25 * (g00 + g01 + g10 + g11);
                    let b_avg = 0.25 * (b00 + b01 + b10 + b11);
                    let c_idx = cy * 8 + cx;
                    cb_block[c_idx] = -0.168736 * r_avg - 0.331264 * g_avg + 0.5 * b_avg;
                    cr_block[c_idx] = 0.5 * r_avg - 0.418688 * g_avg - 0.081312 * b_avg;
                }
            }

            for yb in &y_blocks {
                let zz = forward_dct_quant_zigzag(yb, &basis, &inv_q_luma);
                write_block_entropy(&mut bw, &zz, &mut prev_y, &dc_lum, &ac_lum);
            }
            let zz_cb = forward_dct_quant_zigzag(&cb_block, &basis, &inv_q_chroma);
            write_block_entropy(&mut bw, &zz_cb, &mut prev_cb, &dc_chr, &ac_chr);
            let zz_cr = forward_dct_quant_zigzag(&cr_block, &basis, &inv_q_chroma);
            write_block_entropy(&mut bw, &zz_cr, &mut prev_cr, &dc_chr, &ac_chr);
        }
    }

    bw.flush_pad();
    bw.buf.extend_from_slice(&[0xFF, 0xD9]);
    bw.buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn encode_and_decode_jpeg_roundtrip_high_psnr() {
        for (w, h) in [(133u32, 79u32), (1280u32, 720u32)] {
            let mut src = vec![0u8; (w * h * 4) as usize];
            for y in 0..h {
                for x in 0..w {
                    let i = ((y * w + x) * 4) as usize;
                    let r = ((x * 255) / w.max(1)) as u8;
                    let g = ((y * 255) / h.max(1)) as u8;
                    let b = (((x + y) * 127) / (w + h).max(1)) as u8;
                    src[i] = r;
                    src[i + 1] = g;
                    src[i + 2] = b;
                    src[i + 3] = 255;
                }
            }
            let jpg = encode_jpeg_rgba(&src, w, h, 84);
            assert!(jpg.starts_with(&[0xFF, 0xD8]));
            assert!(jpg.ends_with(&[0xFF, 0xD9]));
            if w == 1280 {
                assert!(
                    jpg.len() < (w * h * 3) as usize / 15,
                    "expected >15x compression on 720p gradient, got {} bytes",
                    jpg.len()
                );
            }
            let (dw, dh, dec) = decode_jpeg_rgba(&jpg).expect("decode roundtrip");
            assert_eq!((dw, dh), (w, h));
            let mut mse = 0.0f64;
            let pixels = (w * h) as usize;
            for i in 0..pixels {
                for c in 0..3 {
                    let d = src[i * 4 + c] as f64 - dec[i * 4 + c] as f64;
                    mse += d * d;
                }
            }
            mse /= (pixels * 3) as f64;
            let psnr = if mse < 1e-6 { 99.0 } else { 10.0 * (255.0_f64 * 255.0 / mse).log10() };
            assert!(psnr > 30.0, "expected PSNR > 30 dB for {w}x{h}, got {psnr:.2} dB");
        }
    }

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
        assert!(rgba.as_chunks::<4>().0.iter().all(|px| *px == [132, 132, 132, 255]));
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
        if count == 0 {
            return;
        }
        assert_eq!(count, 65);
    }

    #[test]
    fn rejects_crafted_sampling_factors_and_multi_gb_planes_without_oom_t5() {
        // 1) 37B JPEG: SOF0 16384x16384 ncomp=3 h_samp=15, v_samp=15 + SOS + EOI
        let evil_samp15: &[u8] = &[
            0xFF, 0xD8,
            0xFF, 0xC0, 0x00, 0x11, 0x08, 0x40, 0x00, 0x40, 0x00, 0x03,
            0x01, 0xFF, 0x00,
            0x02, 0xFF, 0x00,
            0x03, 0xFF, 0x00,
            0xFF, 0xDA, 0x00, 0x0C, 0x03, 0x01, 0x00, 0x02, 0x11, 0x03, 0x11, 0x00, 0x3F, 0x00,
            0xFF, 0xD9,
        ];
        assert_eq!(evil_samp15.len(), 37);
        let err15 = decode_jpeg_rgba(evil_samp15).unwrap_err();
        assert!(
            err15.contains("sampling factor"),
            "expected sampling factor error, got: {err15}"
        );

        // 2) 37B JPEG: SOF0 16384x16384 ncomp=3 h_samp=1, v_samp=1 (3 GiB total f32 planes > 1 GiB cap)
        let evil_3gb_planes: &[u8] = &[
            0xFF, 0xD8,
            0xFF, 0xC0, 0x00, 0x11, 0x08, 0x40, 0x00, 0x40, 0x00, 0x03,
            0x01, 0x11, 0x00,
            0x02, 0x11, 0x00,
            0x03, 0x11, 0x00,
            0xFF, 0xDA, 0x00, 0x0C, 0x03, 0x01, 0x00, 0x02, 0x11, 0x03, 0x11, 0x00, 0x3F, 0x00,
            0xFF, 0xD9,
        ];
        let err3gb = decode_jpeg_rgba(evil_3gb_planes).unwrap_err();
        assert!(
            err3gb.contains("exceeding cap"),
            "expected plane cap error, got: {err3gb}"
        );

        // 3) h_samp=0 / v_samp=0 rejected
        let evil_samp0: &[u8] = &[
            0xFF, 0xD8,
            0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x08, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00,
            0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00,
            0xFF, 0xD9,
        ];
        assert!(decode_jpeg_rgba(evil_samp0).is_err());

        // 4) Empty SOS scan (no trailing entropy bytes or EOI after SOS header)
        let evil_empty_sos: &[u8] = &[
            0xFF, 0xD8,
            0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x08, 0x00, 0x08, 0x01, 0x01, 0x11, 0x00,
            0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00,
        ];
        let err_empty = decode_jpeg_rgba(evil_empty_sos).unwrap_err();
        assert!(err_empty.contains("empty SOS"), "{err_empty}");
    }

    #[test]
    fn rejects_crafted_dc_category_without_hang_t5() {
        let build_142b = |dc_counts: [u8; 16], dc_cat: u8| -> Vec<u8> {
            let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xDB, 0x00, 0x43, 0x00];
            jpg.extend_from_slice(&[16u8; 64]);
            jpg.extend_from_slice(&[
                0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x08, 0x00, 0x08, 0x01, 0x01, 0x11, 0x00,
                0xFF, 0xC4, 0x00, 0x14, 0x00,
            ]);
            jpg.extend_from_slice(&dc_counts);
            jpg.push(dc_cat);
            jpg.extend_from_slice(&[0xFF, 0xC4, 0x00, 0x14, 0x10]);
            let mut ac_counts = [0u8; 16];
            ac_counts[0] = 1;
            jpg.extend_from_slice(&ac_counts);
            jpg.push(0x00);
            jpg.extend_from_slice(&[
                0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00,
                0x00, 0x00,
                0xFF, 0xD9,
            ]);
            assert_eq!(jpg.len(), 142);
            jpg
        };

        let mut c2 = [0u8; 16];
        c2[1] = 1;
        let mut c8 = [0u8; 16];
        c8[7] = 1;
        let mut c1 = [0u8; 16];
        c1[0] = 1;

        for (label, counts, cat) in [
            ("dc_cat=255 (2-bit code)", c2, 255u8),
            ("dc_cat=249 (8-bit code)", c8, 249u8),
            ("dc_cat=32 (1-bit code)", c1, 32u8),
        ] {
            let jpg = build_142b(counts, cat);
            let t0 = std::time::Instant::now();
            let err = decode_jpeg_rgba(&jpg)
                .unwrap_err();
            assert!(
                err.contains(&format!("invalid JPEG DC category {cat}")),
                "{label}: unexpected error {err}"
            );
            assert!(
                t0.elapsed().as_secs_f32() < 1.0,
                "{label}: took too long ({:?})",
                t0.elapsed()
            );
        }
    }
}
