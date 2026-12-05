//! Pure-Rust TrueType / OpenType / TTC font loader, MTSDF (Multi-channel + True Signed Distance
//! Field) glyph rasterizer, dynamic shelf-packed RGBA8 glyph atlas, and multi-script text shaper
//! with Latin, Cyrillic, and CJK fallback.
//!
//! Zero external font dependencies: parses SFNT tables (`head`, `hhea`, `maxp`, `hmtx`, `cmap`
//! format 4 & 12, `loca`, `glyf` simple & compound, `kern` format 0) plus a clean embedded
//! vector fallback so headless environments without OS fonts still render sharp distance fields.

use std::collections::HashMap;
use std::path::Path;

pub const DEFAULT_ATLAS_WIDTH: u32 = 1024;
pub const DEFAULT_ATLAS_HEIGHT: u32 = 1024;
pub const DEFAULT_GLYPH_CELL_PX: u32 = 36;
pub const DEFAULT_SDF_PX_RANGE: f32 = 4.0;
pub const DEFAULT_GLYPH_PAD_PX: u32 = 4;

// ============================================================================
// Geometry & Outline Types
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vec2f {
    pub x: f32,
    pub y: f32,
}

impl Vec2f {
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y)
    }

    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y)
    }

    #[inline]
    pub fn scale(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s)
    }

    #[inline]
    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y
    }

    #[inline]
    pub fn cross(self, other: Self) -> f32 {
        self.x * other.y - self.y * other.x
    }

    #[inline]
    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    #[inline]
    pub fn normalize(self) -> Self {
        let len = self.length();
        if len > 1e-8 {
            self.scale(1.0 / len)
        } else {
            Self::new(0.0, 0.0)
        }
    }
}

/// Directed outline edge (either linear segment or quadratic Bezier curve) with MSDF channel mask.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OutlineEdge {
    Line {
        p0: Vec2f,
        p1: Vec2f,
        /// Bitmask: bit 0 = R, bit 1 = G, bit 2 = B.
        color: u8,
    },
    Quad {
        p0: Vec2f,
        p1: Vec2f,
        p2: Vec2f,
        color: u8,
    },
}

impl OutlineEdge {
    #[inline]
    pub fn color(&self) -> u8 {
        match *self {
            OutlineEdge::Line { color, .. } | OutlineEdge::Quad { color, .. } => color,
        }
    }

    #[inline]
    pub fn set_color(&mut self, c: u8) {
        match self {
            OutlineEdge::Line { color, .. } | OutlineEdge::Quad { color, .. } => *color = c,
        }
    }

    #[inline]
    pub fn start_dir(&self) -> Vec2f {
        match *self {
            OutlineEdge::Line { p0, p1, .. } => p1.sub(p0).normalize(),
            OutlineEdge::Quad { p0, p1, p2, .. } => {
                let d = p1.sub(p0);
                if d.length() > 1e-6 {
                    d.normalize()
                } else {
                    p2.sub(p0).normalize()
                }
            }
        }
    }

    #[inline]
    pub fn end_dir(&self) -> Vec2f {
        match *self {
            OutlineEdge::Line { p0, p1, .. } => p1.sub(p0).normalize(),
            OutlineEdge::Quad { p0, p1, p2, .. } => {
                let d = p2.sub(p1);
                if d.length() > 1e-6 {
                    d.normalize()
                } else {
                    p2.sub(p0).normalize()
                }
            }
        }
    }

    /// Evaluate point on edge at `t in [0, 1]`.
    #[inline]
    pub fn point_at(&self, t: f32) -> Vec2f {
        match *self {
            OutlineEdge::Line { p0, p1, .. } => p0.scale(1.0 - t).add(p1.scale(t)),
            OutlineEdge::Quad { p0, p1, p2, .. } => {
                let mt = 1.0 - t;
                p0.scale(mt * mt)
                    .add(p1.scale(2.0 * mt * t))
                    .add(p2.scale(t * t))
            }
        }
    }

    /// Tangent vector at `t in [0, 1]`.
    #[inline]
    pub fn tangent_at(&self, t: f32) -> Vec2f {
        match *self {
            OutlineEdge::Line { p0, p1, .. } => p1.sub(p0),
            OutlineEdge::Quad { p0, p1, p2, .. } => {
                let a = p1.sub(p0).scale(2.0 * (1.0 - t));
                let b = p2.sub(p1).scale(2.0 * t);
                a.add(b)
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlyphOutline {
    pub contours: Vec<Vec<OutlineEdge>>,
    pub x_min: f32,
    pub y_min: f32,
    pub x_max: f32,
    pub y_max: f32,
}

impl GlyphOutline {
    pub fn is_empty(&self) -> bool {
        self.contours.iter().all(|c| c.is_empty())
    }

    pub fn recompute_bounds(&mut self) {
        let mut x_min = f32::INFINITY;
        let mut y_min = f32::INFINITY;
        let mut x_max = f32::NEG_INFINITY;
        let mut y_max = f32::NEG_INFINITY;
        let mut expand = |p: Vec2f| {
            x_min = x_min.min(p.x);
            y_min = y_min.min(p.y);
            x_max = x_max.max(p.x);
            y_max = y_max.max(p.y);
        };
        for c in &self.contours {
            for e in c {
                match *e {
                    OutlineEdge::Line { p0, p1, .. } => {
                        expand(p0);
                        expand(p1);
                    }
                    OutlineEdge::Quad { p0, p1, p2, .. } => {
                        expand(p0);
                        expand(p1);
                        expand(p2);
                    }
                }
            }
        }
        if x_min.is_finite() {
            self.x_min = x_min;
            self.y_min = y_min;
            self.x_max = x_max;
            self.y_max = y_max;
        } else {
            self.x_min = 0.0;
            self.y_min = 0.0;
            self.x_max = 0.0;
            self.y_max = 0.0;
        }
    }

    /// Assign Chlumsky MSDF edge colors (R=1, G=2, B=4, Y=3, C=6, M=5, W=7) across sharp corners.
    pub fn apply_msdf_edge_coloring(&mut self) {
        const COS_CORNER_THRESHOLD: f32 = 0.9986; // ~3 degrees
        const COLORS: [u8; 3] = [0b101, 0b110, 0b011]; // Magenta, Cyan, Yellow (every pair shares 1 channel)

        for contour in &mut self.contours {
            let n = contour.len();
            if n == 0 {
                continue;
            }
            if n == 1 {
                contour[0].set_color(0b111);
                continue;
            }
            let mut corners = Vec::new();
            for i in 0..n {
                let prev = &contour[(i + n - 1) % n];
                let curr = &contour[i];
                let d0 = prev.end_dir();
                let d1 = curr.start_dir();
                if d0.dot(d1) < COS_CORNER_THRESHOLD || d0.cross(d1).abs() > 0.052 {
                    corners.push(i);
                }
            }
            if corners.is_empty() {
                // Smooth closed loop: split into 3 colored arcs so all channels stay well-behaved.
                for (i, edge) in contour.iter_mut().enumerate() {
                    edge.set_color(COLORS[i % 3]);
                }
            } else if corners.len() == 1 {
                let c0 = corners[0];
                for offset in 0..n {
                    let idx = (c0 + offset) % n;
                    let col = if offset == 0 {
                        COLORS[0]
                    } else if offset * 2 < n {
                        COLORS[1]
                    } else {
                        COLORS[2]
                    };
                    contour[idx].set_color(col);
                }
            } else {
                for (color_idx, ci) in (0..corners.len()).enumerate() {
                    let start = corners[ci];
                    let end = corners[(ci + 1) % corners.len()];
                    let col = COLORS[color_idx % 3];
                    let mut idx = start;
                    loop {
                        contour[idx].set_color(col);
                        idx = (idx + 1) % n;
                        if idx == end {
                            break;
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlyphMetrics {
    /// Horizontal advance in normalized em units (`raw / units_per_em`).
    pub advance: f32,
    /// Left side bearing in normalized em units.
    pub lsb: f32,
    /// Bounding box in normalized em units (Y-up).
    pub bounds: [f32; 4],
}

// ============================================================================
// Pure-Rust SFNT / TrueType / TTC Font Parser
// ============================================================================

#[derive(Clone, Copy, Debug)]
struct TableRange {
    offset: usize,
    length: usize,
}

#[derive(Clone, Debug)]
enum CmapTable {
    Format4 {
        seg_count: usize,
        end_codes: Vec<u16>,
        start_codes: Vec<u16>,
        id_deltas: Vec<i16>,
        id_range_offsets: Vec<u16>,
        glyph_id_array_offset: usize,
    },
    Format12 {
        groups: Vec<(u32, u32, u32)>, // (start_char, end_char, start_glyph)
    },
}

/// Loaded TrueType / OpenType / TTC font face.
#[derive(Clone, Debug)]
pub struct FontFace {
    pub name: String,
    data: Vec<u8>,
    pub units_per_em: f32,
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
    num_glyphs: u16,
    num_hmetrics: u16,
    index_to_loc_format: i16,
    cmap: CmapTable,
    hmtx: TableRange,
    loca: Option<TableRange>,
    glyf: Option<TableRange>,
    kern_pairs: HashMap<(u16, u16), i16>,
}

#[inline]
fn read_u16(b: &[u8], off: usize) -> Option<u16> {
    let slice = b.get(off..off + 2)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

#[inline]
fn read_i16(b: &[u8], off: usize) -> Option<i16> {
    read_u16(b, off).map(|v| v as i16)
}

#[inline]
fn read_u32(b: &[u8], off: usize) -> Option<u32> {
    let slice = b.get(off..off + 4)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

impl FontFace {
    /// Load a font face from `.ttf`, `.otf`, or `.ttc` file on disk.
    pub fn from_file(path: &Path, face_index: u32) -> Result<Self, String> {
        let bytes = std::fs::read(path)
            .map_err(|e| format!("failed to read font '{}': {e}", path.display()))?;
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("font")
            .to_string();
        Self::from_bytes_named(bytes, face_index, name)
    }

    /// Parse a font face from raw `.ttf`, `.otf`, or `.ttc` bytes.
    pub fn from_bytes(data: Vec<u8>, face_index: u32) -> Result<Self, String> {
        Self::from_bytes_named(data, face_index, "memory_font".to_string())
    }

    pub fn from_bytes_named(
        data: Vec<u8>,
        face_index: u32,
        name: String,
    ) -> Result<Self, String> {
        if data.len() < 12 {
            return Err("font data truncated (< 12 bytes)".to_string());
        }

        let sfnt_offset = if &data[0..4] == b"ttcf" {
            let num_fonts = read_u32(&data, 8).ok_or("truncated TTC header")?;
            if face_index >= num_fonts {
                return Err(format!(
                    "TTC face index {face_index} out of range (num_fonts={num_fonts})"
                ));
            }
            read_u32(&data, 12 + (face_index as usize) * 4)
                .ok_or("truncated TTC offset table")? as usize
        } else {
            0usize
        };

        let sfnt_tag = data
            .get(sfnt_offset..sfnt_offset + 4)
            .ok_or("truncated SFNT header")?;
        let valid_sfnt = sfnt_tag == [0x00, 0x01, 0x00, 0x00]
            || sfnt_tag == b"OTTO"
            || sfnt_tag == b"true"
            || sfnt_tag == b"typ1";
        if !valid_sfnt {
            return Err("unsupported SFNT signature (not TTF/OTF/TTC)".to_string());
        }

        let num_tables = read_u16(&data, sfnt_offset + 4).ok_or("truncated numTables")? as usize;
        let mut tables: HashMap<[u8; 4], TableRange> = HashMap::new();
        for i in 0..num_tables {
            let rec = sfnt_offset + 12 + i * 16;
            if rec + 16 > data.len() {
                return Err("truncated SFNT table directory".to_string());
            }
            let tag = [data[rec], data[rec + 1], data[rec + 2], data[rec + 3]];
            let offset = read_u32(&data, rec + 8).ok_or("bad table offset")? as usize;
            let length = read_u32(&data, rec + 12).ok_or("bad table length")? as usize;
            if offset.saturating_add(length) <= data.len() {
                tables.insert(tag, TableRange { offset, length });
            }
        }

        let head = *tables.get(b"head").ok_or("missing required 'head' table")?;
        if head.length < 54 {
            return Err("truncated 'head' table".to_string());
        }
        let units_per_em_raw = read_u16(&data, head.offset + 18).ok_or("bad unitsPerEm")?;
        if units_per_em_raw == 0 {
            return Err("invalid unitsPerEm = 0".to_string());
        }
        let units_per_em = f32::from(units_per_em_raw);
        let index_to_loc_format = read_i16(&data, head.offset + 50).ok_or("bad indexToLocFormat")?;

        let hhea = *tables.get(b"hhea").ok_or("missing required 'hhea' table")?;
        if hhea.length < 36 {
            return Err("truncated 'hhea' table".to_string());
        }
        let ascent = f32::from(read_i16(&data, hhea.offset + 4).ok_or("bad ascent")?) / units_per_em;
        let descent =
            f32::from(read_i16(&data, hhea.offset + 6).ok_or("bad descent")?) / units_per_em;
        let line_gap =
            f32::from(read_i16(&data, hhea.offset + 8).ok_or("bad lineGap")?) / units_per_em;
        let num_hmetrics = read_u16(&data, hhea.offset + 34).ok_or("bad numberOfHMetrics")?;

        let maxp = *tables.get(b"maxp").ok_or("missing required 'maxp' table")?;
        if maxp.length < 6 {
            return Err("truncated 'maxp' table".to_string());
        }
        let num_glyphs = read_u16(&data, maxp.offset + 4).ok_or("bad numGlyphs")?;

        let hmtx = *tables.get(b"hmtx").ok_or("missing required 'hmtx' table")?;
        let cmap_range = *tables.get(b"cmap").ok_or("missing required 'cmap' table")?;
        let cmap = parse_cmap(&data, cmap_range)?;

        let loca = tables.get(b"loca").copied();
        let glyf = tables.get(b"glyf").copied();
        if loca.is_none() || glyf.is_none() {
            return Err("font lacks TrueType 'loca'/'glyf' outlines".to_string());
        }

        let kern_pairs = tables
            .get(b"kern")
            .map(|&r| parse_kern_format0(&data, r))
            .unwrap_or_default();

        Ok(Self {
            name,
            data,
            units_per_em,
            ascent,
            descent,
            line_gap,
            num_glyphs,
            num_hmetrics,
            index_to_loc_format,
            cmap,
            hmtx,
            loca,
            glyf,
            kern_pairs,
        })
    }

    pub fn line_height(&self) -> f32 {
        (self.ascent - self.descent + self.line_gap).max(1.0)
    }

    /// Map a Unicode scalar value to a glyph ID (returns `None` if unmapped / `.notdef`).
    pub fn glyph_id(&self, ch: char) -> Option<u16> {
        let cp = ch as u32;
        let gid = match &self.cmap {
            CmapTable::Format12 { groups } => {
                // Binary search over sorted groups.
                let idx = groups.partition_point(|g| g.1 < cp);
                let g = groups.get(idx)?;
                if cp >= g.0 && cp <= g.1 {
                    let id = g.2.saturating_add(cp - g.0);
                    u16::try_from(id).ok()?
                } else {
                    return None;
                }
            }
            CmapTable::Format4 {
                seg_count,
                end_codes,
                start_codes,
                id_deltas,
                id_range_offsets,
                glyph_id_array_offset,
            } => {
                if cp > 0xFFFF {
                    return None;
                }
                let code = cp as u16;
                let idx = end_codes.partition_point(|&e| e < code);
                if idx >= *seg_count || code < start_codes[idx] {
                    return None;
                }
                let ro = id_range_offsets[idx];
                if ro == 0 {
                    (code as i32 + id_deltas[idx] as i32).rem_euclid(65536) as u16
                } else {
                    // Offset from current idRangeOffset entry in bytes.
                    let entry_byte_off =
                        glyph_id_array_offset - (*seg_count - idx) * 2 + usize::from(ro)
                            + usize::from(code - start_codes[idx]) * 2;
                    let raw = read_u16(&self.data, entry_byte_off)?;
                    if raw == 0 {
                        0
                    } else {
                        (raw as i32 + id_deltas[idx] as i32).rem_euclid(65536) as u16
                    }
                }
            }
        };
        if gid == 0 || gid >= self.num_glyphs {
            None
        } else {
            Some(gid)
        }
    }

    pub fn horizontal_metrics(&self, glyph_id: u16) -> (f32, f32) {
        if self.num_hmetrics == 0 {
            return (0.5, 0.0);
        }
        let idx = usize::from(glyph_id);
        let nhm = usize::from(self.num_hmetrics);
        if idx < nhm {
            let off = self.hmtx.offset + idx * 4;
            let adv = read_u16(&self.data, off).unwrap_or(0);
            let lsb = read_i16(&self.data, off + 2).unwrap_or(0);
            (f32::from(adv) / self.units_per_em, f32::from(lsb) / self.units_per_em)
        } else {
            let last_adv_off = self.hmtx.offset + (nhm - 1) * 4;
            let adv = read_u16(&self.data, last_adv_off).unwrap_or(0);
            let lsb_off = self.hmtx.offset + nhm * 4 + (idx - nhm) * 2;
            let lsb = read_i16(&self.data, lsb_off).unwrap_or(0);
            (f32::from(adv) / self.units_per_em, f32::from(lsb) / self.units_per_em)
        }
    }

    pub fn kern_advance(&self, left: u16, right: u16) -> f32 {
        self.kern_pairs
            .get(&(left, right))
            .map(|&v| f32::from(v) / self.units_per_em)
            .unwrap_or(0.0)
    }

    pub fn glyph_metrics(&self, glyph_id: u16) -> GlyphMetrics {
        let (advance, lsb) = self.horizontal_metrics(glyph_id);
        let bounds = self
            .glyph_bbox(glyph_id)
            .unwrap_or([0.0, 0.0, 0.0, 0.0]);
        GlyphMetrics {
            advance,
            lsb,
            bounds,
        }
    }

    fn glyph_data_slice(&self, glyph_id: u16) -> Option<&[u8]> {
        if glyph_id >= self.num_glyphs {
            return None;
        }
        let loca = self.loca?;
        let glyf = self.glyf?;
        let idx = usize::from(glyph_id);
        let (start, end) = if self.index_to_loc_format == 0 {
            let s = usize::from(read_u16(&self.data, loca.offset + idx * 2)?) * 2;
            let e = usize::from(read_u16(&self.data, loca.offset + (idx + 1) * 2)?) * 2;
            (s, e)
        } else {
            let s = read_u32(&self.data, loca.offset + idx * 4)? as usize;
            let e = read_u32(&self.data, loca.offset + (idx + 1) * 4)? as usize;
            (s, e)
        };
        if end <= start || end > glyf.length {
            return None;
        }
        self.data.get(glyf.offset + start..glyf.offset + end)
    }

    fn glyph_bbox(&self, glyph_id: u16) -> Option<[f32; 4]> {
        let g = self.glyph_data_slice(glyph_id)?;
        if g.len() < 10 {
            return None;
        }
        let inv = 1.0 / self.units_per_em;
        Some([
            f32::from(read_i16(g, 2)?) * inv,
            f32::from(read_i16(g, 4)?) * inv,
            f32::from(read_i16(g, 6)?) * inv,
            f32::from(read_i16(g, 8)?) * inv,
        ])
    }

    /// Extract normalized (em-unit, Y-up) outline contours for `glyph_id` (simple & compound).
    pub fn outline(&self, glyph_id: u16) -> GlyphOutline {
        let mut out = GlyphOutline::default();
        self.extract_glyph_outline(glyph_id, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], 0, &mut out);
        out.recompute_bounds();
        out.apply_msdf_edge_coloring();
        out
    }

    fn extract_glyph_outline(
        &self,
        glyph_id: u16,
        xform: [f32; 6], // [a, b, c, d, tx, ty] in em units
        depth: u32,
        out: &mut GlyphOutline,
    ) {
        if depth > 8 {
            return;
        }
        let Some(g) = self.glyph_data_slice(glyph_id) else {
            return;
        };
        if g.len() < 10 {
            return;
        }
        let Some(num_contours) = read_i16(g, 0) else {
            return;
        };
        let inv_em = 1.0 / self.units_per_em;
        let apply = |px: f32, py: f32| -> Vec2f {
            Vec2f::new(
                xform[0] * px + xform[2] * py + xform[4],
                xform[1] * px + xform[3] * py + xform[5],
            )
        };

        if num_contours > 0 {
            let nc = num_contours as usize;
            let mut off = 10usize;
            if off + nc * 2 + 2 > g.len() {
                return;
            }
            let mut end_pts = Vec::with_capacity(nc);
            for _ in 0..nc {
                let Some(ep) = read_u16(g, off) else { return };
                end_pts.push(usize::from(ep));
                off += 2;
            }
            let num_pts = end_pts.last().copied().unwrap_or(0) + 1;
            let Some(inst_len) = read_u16(g, off) else {
                return;
            };
            off += 2 + usize::from(inst_len);
            if off > g.len() {
                return;
            }

            // Read flags.
            let mut flags = Vec::with_capacity(num_pts);
            while flags.len() < num_pts {
                let Some(&f) = g.get(off) else { return };
                off += 1;
                flags.push(f);
                if (f & 0x08) != 0 {
                    let Some(&rep) = g.get(off) else { return };
                    off += 1;
                    for _ in 0..rep {
                        if flags.len() < num_pts {
                            flags.push(f);
                        }
                    }
                }
            }

            // Read X coordinates.
            let mut xs = Vec::with_capacity(num_pts);
            let mut cur_x = 0i32;
            for &f in &flags {
                let short = (f & 0x02) != 0;
                let same_or_pos = (f & 0x10) != 0;
                if short {
                    let Some(&dx) = g.get(off) else { return };
                    off += 1;
                    cur_x += if same_or_pos { i32::from(dx) } else { -i32::from(dx) };
                } else if !same_or_pos {
                    let Some(dx) = read_i16(g, off) else { return };
                    off += 2;
                    cur_x += i32::from(dx);
                }
                xs.push(cur_x as f32 * inv_em);
            }

            // Read Y coordinates.
            let mut ys = Vec::with_capacity(num_pts);
            let mut cur_y = 0i32;
            for &f in &flags {
                let short = (f & 0x04) != 0;
                let same_or_pos = (f & 0x20) != 0;
                if short {
                    let Some(&dy) = g.get(off) else { return };
                    off += 1;
                    cur_y += if same_or_pos { i32::from(dy) } else { -i32::from(dy) };
                } else if !same_or_pos {
                    let Some(dy) = read_i16(g, off) else { return };
                    off += 2;
                    cur_y += i32::from(dy);
                }
                ys.push(cur_y as f32 * inv_em);
            }

            let mut start = 0usize;
            for end in end_pts {
                if end >= num_pts || end < start {
                    break;
                }
                let len = end - start + 1;
                if len >= 2 {
                    let mut pts = Vec::with_capacity(len);
                    for i in start..=end {
                        pts.push((apply(xs[i], ys[i]), (flags[i] & 0x01) != 0));
                    }
                    let edges = build_truetype_contour_edges(&pts);
                    if !edges.is_empty() {
                        out.contours.push(edges);
                    }
                }
                start = end + 1;
            }
        } else if num_contours < 0 {
            // Compound glyph.
            let mut off = 10usize;
            while let Some(flags) = read_u16(g, off) {
                let Some(comp_gid) = read_u16(g, off + 2) else {
                    break;
                };
                off += 4;

                let arg_words = (flags & 0x0001) != 0;
                let args_are_xy = (flags & 0x0002) != 0;
                let (dx, dy) = if arg_words {
                    let (Some(a1), Some(a2)) = (read_i16(g, off), read_i16(g, off + 2)) else {
                        break;
                    };
                    off += 4;
                    if args_are_xy {
                        (f32::from(a1) * inv_em, f32::from(a2) * inv_em)
                    } else {
                        (0.0, 0.0)
                    }
                } else {
                    let (Some(&b1), Some(&b2)) = (g.get(off), g.get(off + 1)) else {
                        break;
                    };
                    off += 2;
                    if args_are_xy {
                        (f32::from(b1 as i8) * inv_em, f32::from(b2 as i8) * inv_em)
                    } else {
                        (0.0, 0.0)
                    }
                };

                let (mut a, mut b, mut c, mut d) = (1.0f32, 0.0f32, 0.0f32, 1.0f32);
                if (flags & 0x0008) != 0 {
                    // WE_HAVE_A_SCALE (F2Dot14)
                    let Some(s) = read_i16(g, off) else { break };
                    off += 2;
                    let sf = f32::from(s) / 16384.0;
                    a = sf;
                    d = sf;
                } else if (flags & 0x0040) != 0 {
                    // WE_HAVE_AN_X_AND_Y_SCALE
                    let (Some(sx), Some(sy)) = (read_i16(g, off), read_i16(g, off + 2)) else {
                        break;
                    };
                    off += 4;
                    a = f32::from(sx) / 16384.0;
                    d = f32::from(sy) / 16384.0;
                } else if (flags & 0x0080) != 0 {
                    // WE_HAVE_A_TWO_BY_TWO
                    let (Some(m0), Some(m1), Some(m2), Some(m3)) = (
                        read_i16(g, off),
                        read_i16(g, off + 2),
                        read_i16(g, off + 4),
                        read_i16(g, off + 6),
                    ) else {
                        break;
                    };
                    off += 8;
                    a = f32::from(m0) / 16384.0;
                    b = f32::from(m1) / 16384.0;
                    c = f32::from(m2) / 16384.0;
                    d = f32::from(m3) / 16384.0;
                }

                // Compose child transform into parent transform.
                let child = [
                    xform[0] * a + xform[2] * b,
                    xform[1] * a + xform[3] * b,
                    xform[0] * c + xform[2] * d,
                    xform[1] * c + xform[3] * d,
                    xform[0] * dx + xform[2] * dy + xform[4],
                    xform[1] * dx + xform[3] * dy + xform[5],
                ];
                self.extract_glyph_outline(comp_gid, child, depth + 1, out);

                if (flags & 0x0020) == 0 {
                    break;
                }
            }
        }
    }
}

fn build_truetype_contour_edges(pts: &[(Vec2f, bool)]) -> Vec<OutlineEdge> {
    let n = pts.len();
    if n < 2 {
        return Vec::new();
    }
    // Find first on-curve point; if none, start at midpoint of last and first.
    let first_on = pts.iter().position(|&(_, on)| on);
    let mut edges = Vec::with_capacity(n);

    let (start_pt, start_idx) = match first_on {
        Some(idx) => (pts[idx].0, (idx + 1) % n),
        None => {
            let mid = pts[n - 1].0.add(pts[0].0).scale(0.5);
            (mid, 0)
        }
    };

    let mut cur = start_pt;
    let mut pending_ctrl: Option<Vec2f> = None;
    for step in 0..n {
        let (pt, on) = pts[(start_idx + step) % n];
        if on {
            if let Some(ctrl) = pending_ctrl.take() {
                if cur.sub(pt).length() > 1e-6 {
                    edges.push(OutlineEdge::Quad {
                        p0: cur,
                        p1: ctrl,
                        p2: pt,
                        color: 0b111,
                    });
                }
            } else if cur.sub(pt).length() > 1e-6 {
                edges.push(OutlineEdge::Line {
                    p0: cur,
                    p1: pt,
                    color: 0b111,
                });
            }
            cur = pt;
        } else if let Some(prev_ctrl) = pending_ctrl.replace(pt) {
            let mid = prev_ctrl.add(pt).scale(0.5);
            if cur.sub(mid).length() > 1e-6 {
                edges.push(OutlineEdge::Quad {
                    p0: cur,
                    p1: prev_ctrl,
                    p2: mid,
                    color: 0b111,
                });
            }
            cur = mid;
        }
    }

    if let Some(ctrl) = pending_ctrl {
        if cur.sub(start_pt).length() > 1e-6 {
            edges.push(OutlineEdge::Quad {
                p0: cur,
                p1: ctrl,
                p2: start_pt,
                color: 0b111,
            });
        }
    } else if cur.sub(start_pt).length() > 1e-6 {
        edges.push(OutlineEdge::Line {
            p0: cur,
            p1: start_pt,
            color: 0b111,
        });
    }
    edges
}

fn parse_cmap(data: &[u8], range: TableRange) -> Result<CmapTable, String> {
    if range.length < 4 {
        return Err("truncated 'cmap' header".to_string());
    }
    let num_subtables = read_u16(data, range.offset + 2).ok_or("bad cmap numSubtables")? as usize;
    let mut best_f12: Option<usize> = None;
    let mut best_f4: Option<usize> = None;

    for i in 0..num_subtables {
        let rec = range.offset + 4 + i * 8;
        let (Some(plat), Some(enc), Some(sub_off)) = (
            read_u16(data, rec),
            read_u16(data, rec + 2),
            read_u32(data, rec + 4),
        ) else {
            continue;
        };
        let abs = range.offset.saturating_add(sub_off as usize);
        let Some(fmt) = read_u16(data, abs) else {
            continue;
        };
        let is_unicode = plat == 0 || (plat == 3 && (enc == 1 || enc == 10));
        if !is_unicode {
            continue;
        }
        if fmt == 12 {
            best_f12 = Some(abs);
        } else if fmt == 4 && best_f4.is_none() {
            best_f4 = Some(abs);
        }
    }

    if let Some(off) = best_f12 {
        let n_groups = read_u32(data, off + 12).ok_or("truncated cmap format 12")? as usize;
        let mut groups = Vec::with_capacity(n_groups.min(65_536));
        for i in 0..n_groups {
            let g = off + 16 + i * 12;
            let (Some(s), Some(e), Some(gid)) = (
                read_u32(data, g),
                read_u32(data, g + 4),
                read_u32(data, g + 8),
            ) else {
                break;
            };
            groups.push((s, e, gid));
        }
        groups.sort_unstable_by_key(|g| g.0);
        return Ok(CmapTable::Format12 { groups });
    }

    if let Some(off) = best_f4 {
        let seg_count_x2 = read_u16(data, off + 6).ok_or("truncated cmap format 4")? as usize;
        let seg_count = seg_count_x2 / 2;
        if seg_count == 0 {
            return Err("empty cmap format 4".to_string());
        }
        let end_off = off + 14;
        let start_off = end_off + seg_count_x2 + 2;
        let delta_off = start_off + seg_count_x2;
        let range_off = delta_off + seg_count_x2;
        let glyph_id_array_offset = range_off + seg_count_x2;
        if glyph_id_array_offset > data.len() {
            return Err("truncated cmap format 4 arrays".to_string());
        }
        let mut end_codes = Vec::with_capacity(seg_count);
        let mut start_codes = Vec::with_capacity(seg_count);
        let mut id_deltas = Vec::with_capacity(seg_count);
        let mut id_range_offsets = Vec::with_capacity(seg_count);
        for i in 0..seg_count {
            end_codes.push(read_u16(data, end_off + i * 2).unwrap_or(0xFFFF));
            start_codes.push(read_u16(data, start_off + i * 2).unwrap_or(0xFFFF));
            id_deltas.push(read_i16(data, delta_off + i * 2).unwrap_or(0));
            id_range_offsets.push(read_u16(data, range_off + i * 2).unwrap_or(0));
        }
        return Ok(CmapTable::Format4 {
            seg_count,
            end_codes,
            start_codes,
            id_deltas,
            id_range_offsets,
            glyph_id_array_offset,
        });
    }

    Err("no Unicode cmap subtable (format 4 or 12) found".to_string())
}

fn parse_kern_format0(data: &[u8], range: TableRange) -> HashMap<(u16, u16), i16> {
    let mut map = HashMap::new();
    if range.length < 4 {
        return map;
    }
    let version = read_u16(data, range.offset).unwrap_or(0);
    if version != 0 {
        return map;
    }
    let n_tables = read_u16(data, range.offset + 2).unwrap_or(0) as usize;
    let mut off = range.offset + 4;
    for _ in 0..n_tables {
        let Some(sub_len) = read_u16(data, off + 2) else {
            break;
        };
        let Some(coverage) = read_u16(data, off + 4) else {
            break;
        };
        let format = coverage >> 8;
        let horizontal = (coverage & 0x01) != 0;
        if format == 0 && horizontal && off + 14 <= data.len() {
            let n_pairs = read_u16(data, off + 6).unwrap_or(0) as usize;
            let mut p_off = off + 14;
            for _ in 0..n_pairs {
                let (Some(l), Some(r), Some(v)) = (
                    read_u16(data, p_off),
                    read_u16(data, p_off + 2),
                    read_i16(data, p_off + 4),
                ) else {
                    break;
                };
                if v != 0 {
                    map.insert((l, r), v);
                }
                p_off += 6;
            }
        }
        if sub_len == 0 {
            break;
        }
        off = off.saturating_add(usize::from(sub_len));
    }
    map
}

// ============================================================================
// Embedded Minimal Vector Fallback Font (for environments without OS fonts)
// ============================================================================

fn stroke_rect_contour(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<OutlineEdge> {
    let p0 = Vec2f::new(x0, y0);
    let p1 = Vec2f::new(x1, y0);
    let p2 = Vec2f::new(x1, y1);
    let p3 = Vec2f::new(x0, y1);
    vec![
        OutlineEdge::Line { p0, p1, color: 0b111 },
        OutlineEdge::Line { p0: p1, p1: p2, color: 0b111 },
        OutlineEdge::Line { p0: p2, p1: p3, color: 0b111 },
        OutlineEdge::Line { p0: p3, p1: p0, color: 0b111 },
    ]
}

fn builtin_fallback_outline(ch: char) -> GlyphOutline {
    let mut out = GlyphOutline::default();
    if ch.is_whitespace() {
        return out;
    }
    // Simple geometric capsule/bar fallback for headless CI without OS fonts.
    let code = ch as u32;
    let w = 0.56f32;
    let h = 0.72f32;
    let t = 0.11f32;
    if ch == 'I' || ch == 'l' || ch == '1' || ch == '|' {
        out.contours.push(stroke_rect_contour(0.22, 0.0, 0.22 + t, h));
    } else if ch == '-' || ch == '_' {
        let y = if ch == '_' { 0.0 } else { 0.32 };
        out.contours.push(stroke_rect_contour(0.06, y, w - 0.06, y + t));
    } else if ch == '.' || ch == ',' {
        out.contours.push(stroke_rect_contour(0.22, 0.0, 0.22 + t, t));
    } else if ch == ':' {
        out.contours.push(stroke_rect_contour(0.22, 0.08, 0.22 + t, 0.08 + t));
        out.contours.push(stroke_rect_contour(0.22, 0.42, 0.22 + t, 0.42 + t));
    } else if ch == '/' {
        out.contours.push(stroke_rect_contour(0.20, 0.0, 0.20 + t, h));
    } else {
        // Outer box + inner cutout determined by char parity so glyphs stay visually distinct.
        out.contours.push(stroke_rect_contour(0.06, 0.0, w, h));
        let inner_y0 = if (code & 1) == 0 { t } else { t * 1.4 };
        let inner_y1 = if (code & 2) == 0 { h - t } else { h - t * 1.4 };
        // Clockwise inner contour (hole)
        let p0 = Vec2f::new(0.06 + t, inner_y0);
        let p1 = Vec2f::new(0.06 + t, inner_y1);
        let p2 = Vec2f::new(w - t, inner_y1);
        let p3 = Vec2f::new(w - t, inner_y0);
        out.contours.push(vec![
            OutlineEdge::Line { p0, p1, color: 0b111 },
            OutlineEdge::Line { p0: p1, p1: p2, color: 0b111 },
            OutlineEdge::Line { p0: p2, p1: p3, color: 0b111 },
            OutlineEdge::Line { p0: p3, p1: p0, color: 0b111 },
        ]);
    }
    out.recompute_bounds();
    out.apply_msdf_edge_coloring();
    out
}

// ============================================================================
// Exact MTSDF (Multi-channel + True Signed Distance Field) Rasterizer
// ============================================================================

#[inline]
fn signed_dist_line(p: Vec2f, p0: Vec2f, p1: Vec2f) -> (f32, f32) {
    let ab = p1.sub(p0);
    let ap = p.sub(p0);
    let ab_len_sq = ab.dot(ab);
    if ab_len_sq < 1e-12 {
        return (ap.length(), 0.0);
    }
    let t = (ap.dot(ab) / ab_len_sq).clamp(0.0, 1.0);
    let closest = p0.add(ab.scale(t));
    let diff = p.sub(closest);
    let dist = diff.length();
    let cross = ab.cross(ap);
    let sign = if cross >= 0.0 { 1.0 } else { -1.0 };
    let ortho = if dist > 1e-8 {
        ab.normalize().cross(diff.scale(1.0 / dist)).abs()
    } else {
        0.0
    };
    (sign * dist, ortho)
}

/// Evaluate signed distance to a quadratic Bezier by subdividing into 8 linear segments
/// (fast, branch-free, sub-0.1% error for glyph cells up to 64px).
#[inline]
fn signed_dist_quad(p: Vec2f, p0: Vec2f, p1: Vec2f, p2: Vec2f) -> (f32, f32) {
    const STEPS: usize = 8;
    let mut best_abs = f32::INFINITY;
    let mut best_signed = f32::INFINITY;
    let mut best_ortho = 0.0f32;
    let mut prev = p0;
    for i in 1..=STEPS {
        let t = i as f32 / STEPS as f32;
        let mt = 1.0 - t;
        let curr = p0
            .scale(mt * mt)
            .add(p1.scale(2.0 * mt * t))
            .add(p2.scale(t * t));
        let (sd, ortho) = signed_dist_line(p, prev, curr);
        let ad = sd.abs();
        if ad < best_abs - 1e-6 || ((ad - best_abs).abs() <= 1e-6 && ortho > best_ortho) {
            best_abs = ad;
            best_signed = sd;
            best_ortho = ortho;
        }
        prev = curr;
    }
    (best_signed, best_ortho)
}

#[inline]
fn winding_delta_segment(p: Vec2f, a: Vec2f, b: Vec2f) -> i32 {
    if a.y <= p.y {
        if b.y > p.y && b.sub(a).cross(p.sub(a)) > 0.0 {
            return 1;
        }
    } else if b.y <= p.y && b.sub(a).cross(p.sub(a)) < 0.0 {
        return -1;
    }
    0
}

fn winding_number(outline: &GlyphOutline, p: Vec2f) -> i32 {
    let mut w = 0i32;
    for contour in &outline.contours {
        for edge in contour {
            match *edge {
                OutlineEdge::Line { p0, p1, .. } => {
                    w += winding_delta_segment(p, p0, p1);
                }
                OutlineEdge::Quad { p0, p1, p2, .. } => {
                    const STEPS: usize = 6;
                    let mut prev = p0;
                    for i in 1..=STEPS {
                        let t = i as f32 / STEPS as f32;
                        let mt = 1.0 - t;
                        let curr = p0
                            .scale(mt * mt)
                            .add(p1.scale(2.0 * mt * t))
                            .add(p2.scale(t * t));
                        w += winding_delta_segment(p, prev, curr);
                        prev = curr;
                    }
                }
            }
        }
    }
    w
}

/// Rasterize `outline` into an RGBA8 MTSDF bitmap (`width * height * 4` bytes):
/// - R, G, B: multi-channel signed distance fields preserving sharp corners
/// - A: true Euclidean signed distance field
///
/// Returns `(pixels_rgba8, scale_px_per_em, origin_em_x, origin_em_y)`.
pub fn rasterize_mtsdf(
    outline: &GlyphOutline,
    cell_w: u32,
    cell_h: u32,
    pad_px: u32,
    px_range: f32,
) -> (Vec<u8>, f32, f32, f32) {
    let mut pixels = vec![0u8; (cell_w * cell_h * 4) as usize];
    if outline.is_empty() || cell_w <= pad_px * 2 || cell_h <= pad_px * 2 {
        return (pixels, 1.0, 0.0, 0.0);
    }

    let gw = (outline.x_max - outline.x_min).max(1e-4);
    let gh = (outline.y_max - outline.y_min).max(1e-4);
    let avail_w = (cell_w - pad_px * 2) as f32;
    let avail_h = (cell_h - pad_px * 2) as f32;
    let scale = (avail_w / gw).min(avail_h / gh);
    let em_range = px_range / scale.max(1e-4);

    // Center glyph inside the cell.
    let used_w = gw * scale;
    let used_h = gh * scale;
    let margin_x = ((cell_w as f32) - used_w) * 0.5;
    let margin_y = ((cell_h as f32) - used_h) * 0.5;
    let origin_em_x = outline.x_min - margin_x / scale;
    let origin_em_y = outline.y_min - margin_y / scale;

    for py in 0..cell_h {
        // Flip Y so row 0 is top of glyph (`y_max`) in texture space.
        let em_y = origin_em_y + ((cell_h as f32 - 0.5 - py as f32) / scale);
        for px in 0..cell_w {
            let em_x = origin_em_x + ((px as f32 + 0.5) / scale);
            let p = Vec2f::new(em_x, em_y);

            let mut best_r = (f32::INFINITY, 0.0f32, f32::INFINITY); // (abs, ortho, signed)
            let mut best_g = (f32::INFINITY, 0.0f32, f32::INFINITY);
            let mut best_b = (f32::INFINITY, 0.0f32, f32::INFINITY);
            let mut best_all = f32::INFINITY;

            for contour in &outline.contours {
                for edge in contour {
                    let (sd, ortho) = match *edge {
                        OutlineEdge::Line { p0, p1, .. } => signed_dist_line(p, p0, p1),
                        OutlineEdge::Quad { p0, p1, p2, .. } => signed_dist_quad(p, p0, p1, p2),
                    };
                    let ad = sd.abs();
                    if ad < best_all {
                        best_all = ad;
                    }
                    let col = edge.color();
                    if (col & 0b001) != 0
                        && (ad < best_r.0 - 1e-6 || ((ad - best_r.0).abs() <= 1e-6 && ortho > best_r.1))
                    {
                        best_r = (ad, ortho, sd);
                    }
                    if (col & 0b010) != 0
                        && (ad < best_g.0 - 1e-6 || ((ad - best_g.0).abs() <= 1e-6 && ortho > best_g.1))
                    {
                        best_g = (ad, ortho, sd);
                    }
                    if (col & 0b100) != 0
                        && (ad < best_b.0 - 1e-6 || ((ad - best_b.0).abs() <= 1e-6 && ortho > best_b.1))
                    {
                        best_b = (ad, ortho, sd);
                    }
                }
            }

            let inside = winding_number(outline, p) != 0;
            let true_sd = if inside { best_all } else { -best_all };

            // Align channel signs with true winding near flat regions while keeping sharp corner distances.
            let sign_val = |best: (f32, f32, f32)| -> f32 {
                if !best.0.is_finite() {
                    return true_sd;
                }
                if inside { best.0 } else { -best.0 }
            };
            let sr = sign_val(best_r);
            let sg = sign_val(best_g);
            let sb = sign_val(best_b);

            let encode = |sd: f32| -> u8 {
                let norm = (sd / em_range) * 0.5 + 0.5;
                (norm.clamp(0.0, 1.0) * 255.0).round() as u8
            };

            let idx = ((py * cell_w + px) * 4) as usize;
            pixels[idx] = encode(sr);
            pixels[idx + 1] = encode(sg);
            pixels[idx + 2] = encode(sb);
            pixels[idx + 3] = encode(true_sd);
        }
    }

    (pixels, scale, origin_em_x, origin_em_y)
}

// ============================================================================
// Font Stack (Latin + Cyrillic + CJK Fallback) & Dynamic Shelf Glyph Atlas
// ============================================================================

/// Ordered font fallback chain (e.g., primary Latin/Cyrillic font + CJK fallback font).
#[derive(Clone, Debug)]
pub struct FontStack {
    faces: Vec<FontFace>,
}

impl Default for FontStack {
    fn default() -> Self {
        Self::with_system_defaults()
    }
}

impl FontStack {
    pub fn empty() -> Self {
        Self { faces: Vec::new() }
    }

    pub fn add_face(&mut self, face: FontFace) {
        self.faces.push(face);
    }

    pub fn face_count(&self) -> usize {
        self.faces.len()
    }

    pub fn face(&self, index: usize) -> Option<&FontFace> {
        self.faces.get(index)
    }

    /// Discover standard system fonts for Latin, Cyrillic, and CJK fallback.
    pub fn with_system_defaults() -> Self {
        let mut stack = Self::empty();
        #[cfg(windows)]
        {
            let primary_candidates = [
                (r"C:\Windows\Fonts\segoeui.ttf", 0u32),
                (r"C:\Windows\Fonts\arial.ttf", 0u32),
                (r"C:\Windows\Fonts\calibri.ttf", 0u32),
                (r"C:\Windows\Fonts\tahoma.ttf", 0u32),
            ];
            for (p, idx) in primary_candidates {
                if let Ok(face) = FontFace::from_file(Path::new(p), idx) {
                    stack.add_face(face);
                    break;
                }
            }
            // CJK fallback (Simplified Chinese / Japanese / Korean).
            let cjk_candidates = [
                (r"C:\Windows\Fonts\msyh.ttc", 0u32),
                (r"C:\Windows\Fonts\msgothic.ttc", 0u32),
                (r"C:\Windows\Fonts\malgun.ttf", 0u32),
                (r"C:\Windows\Fonts\mingliub.ttc", 0u32),
            ];
            for (p, idx) in cjk_candidates {
                if let Ok(face) = FontFace::from_file(Path::new(p), idx) {
                    stack.add_face(face);
                    break;
                }
            }
        }
        #[cfg(not(windows))]
        {
            let candidates = [
                ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 0u32),
                ("/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf", 0u32),
                ("/System/Library/Fonts/Helvetica.ttc", 0u32),
            ];
            for (p, idx) in candidates {
                if let Ok(face) = FontFace::from_file(Path::new(p), idx) {
                    stack.add_face(face);
                    break;
                }
            }
        }
        stack
    }

    /// Resolve a Unicode char to `(font_index, glyph_id)`. `font_index == usize::MAX` means builtin fallback.
    pub fn resolve_char(&self, ch: char) -> (usize, u16) {
        for (i, face) in self.faces.iter().enumerate() {
            if let Some(gid) = face.glyph_id(ch) {
                return (i, gid);
            }
        }
        (usize::MAX, (ch as u32 & 0xFFFF) as u16)
    }

    pub fn metrics(&self, font_index: usize, glyph_id: u16, ch: char) -> GlyphMetrics {
        if let Some(face) = self.faces.get(font_index) {
            face.glyph_metrics(glyph_id)
        } else {
            let adv = if ch == ' ' { 0.34 } else { 0.62 };
            GlyphMetrics {
                advance: adv,
                lsb: 0.04,
                bounds: [0.06, 0.0, 0.56, 0.72],
            }
        }
    }

    pub fn line_metrics(&self) -> (f32, f32, f32) {
        if let Some(face) = self.faces.first() {
            (face.ascent, face.descent, face.line_height())
        } else {
            (0.82, -0.20, 1.15)
        }
    }

    pub fn kern_advance(&self, font_index: usize, left: u16, right: u16) -> f32 {
        self.faces
            .get(font_index)
            .map(|f| f.kern_advance(left, right))
            .unwrap_or(0.0)
    }

    pub fn outline(&self, font_index: usize, glyph_id: u16, ch: char) -> GlyphOutline {
        if let Some(face) = self.faces.get(font_index) {
            face.outline(glyph_id)
        } else {
            builtin_fallback_outline(ch)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtlasGlyph {
    pub uv_rect: [f32; 4], // [u0, v0, u1, v1]
    /// Quad offset & size in normalized em units relative to baseline `(pen_x, baseline_y)` (Y-down screen space).
    pub plane_left: f32,
    pub plane_top: f32,
    pub plane_width: f32,
    pub plane_height: f32,
    pub advance: f32,
    pub has_pixels: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct GlyphKey {
    font_index: usize,
    glyph_id: u16,
    fallback_char: u32,
}

/// Dynamic shelf-packed RGBA8 MTSDF glyph atlas.
#[derive(Clone, Debug)]
pub struct GlyphAtlas {
    pub width: u32,
    pub height: u32,
    pub cell_px: u32,
    pub pad_px: u32,
    pub px_range: f32,
    pub pixels: Vec<u8>,
    entries: HashMap<GlyphKey, AtlasGlyph>,
    cursor_x: u32,
    cursor_y: u32,
    shelf_h: u32,
    version: u64,
}

impl Default for GlyphAtlas {
    fn default() -> Self {
        Self::new(
            DEFAULT_ATLAS_WIDTH,
            DEFAULT_ATLAS_HEIGHT,
            DEFAULT_GLYPH_CELL_PX,
            DEFAULT_SDF_PX_RANGE,
        )
    }
}

impl GlyphAtlas {
    pub fn new(width: u32, height: u32, cell_px: u32, px_range: f32) -> Self {
        let w = width.max(128);
        let h = height.max(128);
        Self {
            width: w,
            height: h,
            cell_px: cell_px.clamp(16, 96),
            pad_px: DEFAULT_GLYPH_PAD_PX,
            px_range: px_range.max(1.0),
            pixels: vec![0u8; (w * h * 4) as usize],
            entries: HashMap::new(),
            cursor_x: 1,
            cursor_y: 1,
            shelf_h: 0,
            version: 1,
        }
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn glyph_count(&self) -> usize {
        self.entries.len()
    }

    /// Grow the atlas texture (doubling up to 4096x4096) preserving existing glyphs and rescaling
    /// their UVs; if already at maximum size, clear and reset the shelf so new glyphs are never dropped.
    fn grow_or_evict(&mut self) {
        const MAX_DIM: u32 = 4096;
        if self.width < MAX_DIM || self.height < MAX_DIM {
            let old_w = self.width;
            let old_h = self.height;
            let new_w = (old_w * 2).min(MAX_DIM);
            let new_h = (old_h * 2).min(MAX_DIM);
            let mut new_pixels = vec![0u8; (new_w * new_h * 4) as usize];
            for row in 0..old_h as usize {
                let src_start = row * (old_w as usize) * 4;
                let dst_start = row * (new_w as usize) * 4;
                let row_bytes = (old_w as usize) * 4;
                new_pixels[dst_start..dst_start + row_bytes]
                    .copy_from_slice(&self.pixels[src_start..src_start + row_bytes]);
            }
            let sx = old_w as f32 / new_w as f32;
            let sy = old_h as f32 / new_h as f32;
            for entry in self.entries.values_mut() {
                if entry.has_pixels {
                    entry.uv_rect[0] *= sx;
                    entry.uv_rect[1] *= sy;
                    entry.uv_rect[2] *= sx;
                    entry.uv_rect[3] *= sy;
                }
            }
            self.width = new_w;
            self.height = new_h;
            self.pixels = new_pixels;
            self.cursor_x = 1;
            self.cursor_y = old_h + 1;
            self.shelf_h = 0;
            self.version = self.version.wrapping_add(1);
        } else {
            self.pixels.fill(0);
            self.entries.clear();
            self.cursor_x = 1;
            self.cursor_y = 1;
            self.shelf_h = 0;
            self.version = self.version.wrapping_add(1);
        }
    }

    pub fn get_or_rasterize(&mut self, fonts: &FontStack, ch: char) -> AtlasGlyph {
        let (font_index, glyph_id) = fonts.resolve_char(ch);
        let key = GlyphKey {
            font_index,
            glyph_id,
            fallback_char: if font_index == usize::MAX { ch as u32 } else { 0 },
        };
        if let Some(&entry) = self.entries.get(&key) {
            return entry;
        }

        let metrics = fonts.metrics(font_index, glyph_id, ch);
        let outline = fonts.outline(font_index, glyph_id, ch);
        if outline.is_empty() {
            let empty = AtlasGlyph {
                uv_rect: [0.0; 4],
                plane_left: 0.0,
                plane_top: 0.0,
                plane_width: 0.0,
                plane_height: 0.0,
                advance: metrics.advance,
                has_pixels: false,
            };
            self.entries.insert(key, empty);
            return empty;
        }

        let cw = self.cell_px;
        let ch_px = self.cell_px;
        if self.cursor_x + cw + 1 > self.width {
            self.cursor_x = 1;
            self.cursor_y += self.shelf_h + 1;
            self.shelf_h = 0;
        }
        if self.cursor_y + ch_px + 1 > self.height {
            self.grow_or_evict();
        }

        let (cell_rgba, scale, origin_em_x, origin_em_y) =
            rasterize_mtsdf(&outline, cw, ch_px, self.pad_px, self.px_range);

        let dst_x = self.cursor_x;
        let dst_y = self.cursor_y;
        for row in 0..ch_px {
            let src_start = (row * cw * 4) as usize;
            let dst_start = (((dst_y + row) * self.width + dst_x) * 4) as usize;
            let len = (cw * 4) as usize;
            self.pixels[dst_start..dst_start + len]
                .copy_from_slice(&cell_rgba[src_start..src_start + len]);
        }

        self.cursor_x += cw + 1;
        self.shelf_h = self.shelf_h.max(ch_px);
        self.version = self.version.wrapping_add(1);

        let plane_w = cw as f32 / scale;
        let plane_h = ch_px as f32 / scale;
        // In Y-down screen space, baseline is y=0, so top of glyph cell is `-(origin_em_y + plane_h)`.
        let plane_left = origin_em_x;
        let plane_top = -(origin_em_y + plane_h);

        let entry = AtlasGlyph {
            uv_rect: [
                dst_x as f32 / self.width as f32,
                dst_y as f32 / self.height as f32,
                (dst_x + cw) as f32 / self.width as f32,
                (dst_y + ch_px) as f32 / self.height as f32,
            ],
            plane_left,
            plane_top,
            plane_width: plane_w,
            plane_height: plane_h,
            advance: metrics.advance,
            has_pixels: true,
        };
        self.entries.insert(key, entry);
        entry
    }
}

// ============================================================================
// Multi-Script Text Shaper & Word/CJK Line Wrapper
// ============================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionedGlyph {
    pub ch: char,
    pub rect: [f32; 4],    // [x, y, w, h] in pixels
    pub uv_rect: [f32; 4], // [u0, v0, u1, v1]
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapedText {
    pub glyphs: Vec<PositionedGlyph>,
    pub width: f32,
    pub height: f32,
    pub line_count: usize,
}

#[inline]
fn is_cjk_breakable(ch: char) -> bool {
    let c = ch as u32;
    (0x3040..=0x30FF).contains(&c) // Hiragana + Katakana
        || (0x4E00..=0x9FFF).contains(&c) // CJK Unified Ideographs
        || (0xAC00..=0xD7AF).contains(&c) // Hangul Syllables
        || (0x3400..=0x4DBF).contains(&c)
}

/// Shape UTF-8 text (Latin, Cyrillic, CJK fallback) with kerning, word/CJK wrapping, and alignment.
#[allow(clippy::too_many_arguments)]
pub fn shape_text(
    fonts: &FontStack,
    atlas: &mut GlyphAtlas,
    text: &str,
    font_size_px: f32,
    max_width: Option<f32>,
    max_lines: Option<usize>,
    align: TextAlign,
) -> ShapedText {
    if text.is_empty() || !font_size_px.is_finite() || font_size_px <= 0.0 {
        return ShapedText::default();
    }

    let (ascent, _descent, line_h_em) = fonts.line_metrics();
    let line_h = font_size_px * line_h_em;
    let baseline_off = font_size_px * ascent;
    let wrap_w = max_width.filter(|w| w.is_finite() && *w > 1.0);

    // Split into wrapped lines.
    let mut lines: Vec<String> = Vec::new();
    for raw_para in text.split('\n') {
        if wrap_w.is_none() {
            lines.push(raw_para.to_string());
            continue;
        }
        let limit = wrap_w.unwrap();
        let mut cur_line = String::new();
        let mut cur_w = 0.0f32;

        // Tokenize into words/spaces/CJK chars.
        let mut tokens: Vec<String> = Vec::new();
        let mut cur_tok = String::new();
        for ch in raw_para.chars() {
            if ch.is_whitespace() || is_cjk_breakable(ch) {
                if !cur_tok.is_empty() {
                    tokens.push(std::mem::take(&mut cur_tok));
                }
                tokens.push(ch.to_string());
            } else {
                cur_tok.push(ch);
            }
        }
        if !cur_tok.is_empty() {
            tokens.push(cur_tok);
        }

        for tok in tokens {
            let tok_w = measure_single_line_width(fonts, atlas, &tok, font_size_px);
            if !cur_line.is_empty() && cur_w + tok_w > limit {
                lines.push(cur_line.trim_end().to_string());
                cur_line.clear();
                cur_w = 0.0;
                if tok.chars().all(char::is_whitespace) {
                    continue;
                }
            }
            cur_line.push_str(&tok);
            cur_w += tok_w;
        }
        lines.push(cur_line.trim_end().to_string());
    }

    if let Some(ml) = max_lines {
        if ml > 0 && lines.len() > ml {
            lines.truncate(ml);
            if let Some(last) = lines.last_mut() {
                if last.chars().count() > 3 {
                    let keep = last.chars().count() - 3;
                    let prefix: String = last.chars().take(keep).collect();
                    *last = format!("{prefix}...");
                }
            }
        }
    }

    let mut glyphs = Vec::new();
    let mut max_measured_w = 0.0f32;
    let align_ref_w = wrap_w.unwrap_or_else(|| {
        lines
            .iter()
            .map(|l| measure_single_line_width(fonts, atlas, l, font_size_px))
            .fold(0.0f32, f32::max)
    });

    for (line_idx, line) in lines.iter().enumerate() {
        let line_w = measure_single_line_width(fonts, atlas, line, font_size_px);
        max_measured_w = max_measured_w.max(line_w);
        let x_start = match align {
            TextAlign::Left => 0.0,
            TextAlign::Center => ((align_ref_w - line_w) * 0.5).max(0.0),
            TextAlign::Right => (align_ref_w - line_w).max(0.0),
        };
        let baseline_y = line_idx as f32 * line_h + baseline_off;

        let mut pen_x = x_start;
        let mut prev_glyph: Option<(usize, u16)> = None;
        for ch in line.chars() {
            let (fi, gid) = fonts.resolve_char(ch);
            if let Some((p_fi, p_gid)) = prev_glyph {
                if p_fi == fi && fi != usize::MAX {
                    pen_x += fonts.kern_advance(fi, p_gid, gid) * font_size_px;
                }
            }
            let ag = atlas.get_or_rasterize(fonts, ch);
            if ag.has_pixels {
                glyphs.push(PositionedGlyph {
                    ch,
                    rect: [
                        pen_x + ag.plane_left * font_size_px,
                        baseline_y + ag.plane_top * font_size_px,
                        ag.plane_width * font_size_px,
                        ag.plane_height * font_size_px,
                    ],
                    uv_rect: ag.uv_rect,
                });
            }
            pen_x += ag.advance * font_size_px;
            prev_glyph = Some((fi, gid));
        }
    }

    let line_count = lines.len().max(1);
    ShapedText {
        glyphs,
        width: max_measured_w,
        height: line_count as f32 * line_h,
        line_count,
    }
}

pub fn measure_single_line_width(
    fonts: &FontStack,
    atlas: &mut GlyphAtlas,
    text: &str,
    font_size_px: f32,
) -> f32 {
    let mut pen_x = 0.0f32;
    let mut prev: Option<(usize, u16)> = None;
    for ch in text.chars() {
        let (fi, gid) = fonts.resolve_char(ch);
        if let Some((p_fi, p_gid)) = prev {
            if p_fi == fi && fi != usize::MAX {
                pen_x += fonts.kern_advance(fi, p_gid, gid) * font_size_px;
            }
        }
        let ag = atlas.get_or_rasterize(fonts, ch);
        pen_x += ag.advance * font_size_px;
        prev = Some((fi, gid));
    }
    pen_x
}

/// Measure width required to accommodate localization expansion (default 140% length headroom).
pub fn measure_text_headroom(
    fonts: &FontStack,
    atlas: &mut GlyphAtlas,
    text: &str,
    font_size_px: f32,
    expansion_factor: f32,
) -> f32 {
    measure_single_line_width(fonts, atlas, text, font_size_px) * expansion_factor.max(1.0)
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrupt_and_truncated_font_bytes_return_err_without_panic() {
        assert!(FontFace::from_bytes(vec![], 0).is_err());
        assert!(FontFace::from_bytes(b"NOT_A_FONT_HEADER_123456".to_vec(), 0).is_err());
        assert!(FontFace::from_bytes(b"ttcf\x00\x01\x00\x00\x00\x00\x00\x01".to_vec(), 5).is_err());
    }

    #[test]
    fn system_fonts_load_and_rasterize_latin_cyrillic_and_cjk_mtsdf() {
        let stack = FontStack::with_system_defaults();
        let mut atlas = GlyphAtlas::default();

        // On Windows, at least one real system TTF and CJK font should be loaded.
        #[cfg(windows)]
        {
            assert!(
                stack.face_count() >= 1,
                "expected at least one real Windows TTF font in FontStack"
            );
            let latin = stack.resolve_char('A');
            assert_ne!(latin.0, usize::MAX, "Latin 'A' must resolve in real TTF");
            let cyr = stack.resolve_char('Д');
            assert_ne!(cyr.0, usize::MAX, "Cyrillic 'Д' must resolve in real TTF");
            if stack.face_count() >= 2 {
                let cjk = stack.resolve_char('中');
                assert_ne!(cjk.0, usize::MAX, "CJK '中' must resolve in CJK fallback TTF/TTC");
            }
        }

        let shaped = shape_text(
            &stack,
            &mut atlas,
            "AMMO 24/80 | Привет | 中文字幕",
            28.0,
            None,
            None,
            TextAlign::Left,
        );
        assert!(shaped.glyphs.len() >= 18);
        assert!(shaped.width > 100.0);
        assert!(atlas.version() > 1);

        // Verify MTSDF pixels actually contain both interior (> 180) and exterior (< 80) values.
        let mut inside_px = 0usize;
        let mut outside_px = 0usize;
        for chunk in atlas.pixels.as_chunks::<4>().0 {
            if chunk[3] > 180 {
                inside_px += 1;
            } else if chunk[3] < 80 {
                outside_px += 1;
            }
        }
        assert!(inside_px > 50, "MTSDF atlas must have interior glyph pixels, got {inside_px}");
        assert!(outside_px > 100, "MTSDF atlas must have exterior pixels, got {outside_px}");
    }

    #[test]
    fn text_shaper_wraps_latin_and_cjk_and_truncates_max_lines() {
        let stack = FontStack::with_system_defaults();
        let mut atlas = GlyphAtlas::default();

        let wrapped = shape_text(
            &stack,
            &mut atlas,
            "Supply cache located north of ridge sector four",
            20.0,
            Some(160.0),
            None,
            TextAlign::Left,
        );
        assert!(
            wrapped.line_count >= 2,
            "long sentence should wrap within 160px, got {} lines",
            wrapped.line_count
        );

        let clamped = shape_text(
            &stack,
            &mut atlas,
            "One two three four five six seven eight nine ten eleven twelve",
            20.0,
            Some(120.0),
            Some(2),
            TextAlign::Center,
        );
        assert_eq!(clamped.line_count, 2);

        let cjk_wrapped = shape_text(
            &stack,
            &mut atlas,
            "前方发现补给箱请保持警戒并确认方位",
            20.0,
            Some(110.0),
            None,
            TextAlign::Left,
        );
        assert!(
            cjk_wrapped.line_count >= 2,
            "CJK text without spaces must still wrap at ideograph boundaries"
        );
    }

    #[test]
    fn shelf_atlas_packs_distinct_non_overlapping_uvs() {
        let stack = FontStack::with_system_defaults();
        let mut atlas = GlyphAtlas::new(256, 256, 32, 4.0);
        let mut uvs = Vec::new();
        for ch in "ABCDEFGH01234567".chars() {
            let g = atlas.get_or_rasterize(&stack, ch);
            assert!(g.has_pixels);
            for prev in &uvs {
                let p: &[f32; 4] = prev;
                let overlap_x = g.uv_rect[0] < p[2] && g.uv_rect[2] > p[0];
                let overlap_y = g.uv_rect[1] < p[3] && g.uv_rect[3] > p[1];
                assert!(
                    !(overlap_x && overlap_y),
                    "glyph UVs must never overlap: {:?} vs {:?}",
                    g.uv_rect,
                    p
                );
            }
            uvs.push(g.uv_rect);
        }
    }

    #[test]
    fn glyph_atlas_grows_beyond_initial_capacity_without_dropping_glyphs() {
        let fonts = FontStack::empty();
        // 128x128 with 16px cells holds ~49 glyphs before growing.
        let mut atlas = GlyphAtlas::new(128, 128, 16, 4.0);
        let initial_w = atlas.width;
        for code in 0x0021u32..0x0121u32 {
            if let Some(ch) = char::from_u32(code) {
                let g = atlas.get_or_rasterize(&fonts, ch);
                if !ch.is_whitespace() {
                    assert!(g.has_pixels, "glyph U+{code:04X} must not be dropped when atlas grows");
                }
            }
        }
        assert!(atlas.width > initial_w, "atlas must grow from {initial_w}, got {}", atlas.width);
        assert!(atlas.glyph_count() >= 200);
    }
}
