//! Deterministic MaxRects Best-Short-Side-Fit (BSSF) 2D UI / sprite texture atlas packer.
//!
//! Packs arbitrary RGBA8 sprites into a compact power-of-two (or tight) atlas with
//! configurable padding and border pixel extrusion (preventing bilinear bleed), emits
//! a normalized UV JSON [`AtlasManifest`], and packs directly into `.apak` bundles.

#[cfg(feature = "cook")]
use crate::asset_cook::{compress_rgba_to_bc7_mode6, ApakWriter};
use serde_json::{json, Value};

const MAX_ATLAS_DIM_CAP: u32 = 8192;
const MAX_ATLAS_SPRITES: usize = 8192;

/// Configuration for [`pack_rgba_atlas`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtlasPackConfig {
    pub max_dim: u32,
    pub padding: u32,
    pub extrude_px: u32,
    pub power_of_two: bool,
}

impl Default for AtlasPackConfig {
    fn default() -> Self {
        Self {
            max_dim: 4096,
            padding: 2,
            extrude_px: 1,
            power_of_two: true,
        }
    }
}

/// Input sprite RGBA8 image for atlas packing.
#[derive(Clone, Debug)]
pub struct AtlasSpriteInput {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Placed sprite rectangle + normalized UV bounds inside a [`PackedAtlas`].
#[derive(Clone, Debug, PartialEq)]
pub struct AtlasRegion {
    pub name: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
}

/// Serializable atlas metadata manifest.
#[derive(Clone, Debug, PartialEq)]
pub struct AtlasManifest {
    pub width: u32,
    pub height: u32,
    pub padding: u32,
    pub extrude_px: u32,
    pub occupancy_ratio: f32,
    pub regions: Vec<AtlasRegion>,
}

impl AtlasManifest {
    pub fn to_json_value(&self) -> Value {
        let regions: Vec<Value> = self
            .regions
            .iter()
            .map(|r| {
                json!({
                    "name": r.name,
                    "x": r.x,
                    "y": r.y,
                    "width": r.width,
                    "height": r.height,
                    "u0": r.u0,
                    "v0": r.v0,
                    "u1": r.u1,
                    "v1": r.v1,
                })
            })
            .collect();
        json!({
            "width": self.width,
            "height": self.height,
            "padding": self.padding,
            "extrude_px": self.extrude_px,
            "occupancy_ratio": self.occupancy_ratio,
            "region_count": self.regions.len(),
            "regions": regions,
        })
    }
}

/// Packed RGBA8 texture atlas and its UV manifest.
#[derive(Clone, Debug)]
pub struct PackedAtlas {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub manifest: AtlasManifest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

impl Rect {
    fn contains(self, other: Rect) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.x + other.w <= self.x + self.w
            && other.y + other.h <= self.y + self.h
    }

    fn intersects(self, other: Rect) -> bool {
        self.x < other.x + other.w
            && self.x + self.w > other.x
            && self.y < other.y + other.h
            && self.y + self.h > other.y
    }
}

struct MaxRectsBin {
    free: Vec<Rect>,
}

impl MaxRectsBin {
    fn new(w: u32, h: u32) -> Self {
        Self {
            free: vec![Rect { x: 0, y: 0, w, h }],
        }
    }

    fn insert_bssf(&mut self, rw: u32, rh: u32) -> Option<Rect> {
        let mut best: Option<(u32, u32, Rect)> = None;
        for &f in &self.free {
            if rw <= f.w && rh <= f.h {
                let left_x = f.w - rw;
                let left_y = f.h - rh;
                let short_side = left_x.min(left_y);
                let long_side = left_x.max(left_y);
                let cand = Rect {
                    x: f.x,
                    y: f.y,
                    w: rw,
                    h: rh,
                };
                let better = match best {
                    None => true,
                    Some((bs, bl, br)) => {
                        short_side < bs
                            || (short_side == bs && long_side < bl)
                            || (short_side == bs && long_side == bl && (cand.y, cand.x) < (br.y, br.x))
                    }
                };
                if better {
                    best = Some((short_side, long_side, cand));
                }
            }
        }
        let placed = best?.2;
        self.split_free_rects(placed);
        self.prune_free_rects();
        Some(placed)
    }

    fn split_free_rects(&mut self, used: Rect) {
        let mut i = 0;
        while i < self.free.len() {
            let f = self.free[i];
            if !f.intersects(used) {
                i += 1;
                continue;
            }
            self.free.swap_remove(i);
            // Left
            if used.x > f.x {
                self.free.push(Rect {
                    x: f.x,
                    y: f.y,
                    w: used.x - f.x,
                    h: f.h,
                });
            }
            // Right
            if used.x + used.w < f.x + f.w {
                self.free.push(Rect {
                    x: used.x + used.w,
                    y: f.y,
                    w: (f.x + f.w) - (used.x + used.w),
                    h: f.h,
                });
            }
            // Top
            if used.y > f.y {
                self.free.push(Rect {
                    x: f.x,
                    y: f.y,
                    w: f.w,
                    h: used.y - f.y,
                });
            }
            // Bottom
            if used.y + used.h < f.y + f.h {
                self.free.push(Rect {
                    x: f.x,
                    y: used.y + used.h,
                    w: f.w,
                    h: (f.y + f.h) - (used.y + used.h),
                });
            }
        }
    }

    fn prune_free_rects(&mut self) {
        let mut keep = vec![true; self.free.len()];
        for i in 0..self.free.len() {
            if !keep[i] {
                continue;
            }
            for j in (i + 1)..self.free.len() {
                if !keep[j] {
                    continue;
                }
                if self.free[i].contains(self.free[j]) {
                    keep[j] = false;
                } else if self.free[j].contains(self.free[i]) {
                    keep[i] = false;
                    break;
                }
            }
        }
        let mut write = 0;
        for (read, &kept) in keep.iter().enumerate() {
            if kept {
                self.free[write] = self.free[read];
                write += 1;
            }
        }
        self.free.truncate(write);
    }
}

fn next_pot(v: u32) -> u32 {
    v.max(4).next_power_of_two()
}

fn try_pack_into(
    ordered: &[(usize, u32, u32)],
    atlas_w: u32,
    atlas_h: u32,
    pad: u32,
    extrude: u32,
) -> Option<Vec<(usize, u32, u32)>> {
    let mut bin = MaxRectsBin::new(atlas_w, atlas_h);
    let mut placements = Vec::with_capacity(ordered.len());
    let extra = pad.saturating_add(extrude.saturating_mul(2));
    for &(orig_idx, sw, sh) in ordered {
        let cell_w = sw.checked_add(extra)?;
        let cell_h = sh.checked_add(extra)?;
        let r = bin.insert_bssf(cell_w, cell_h)?;
        // Sprite origin sits inside the extrusion border.
        placements.push((orig_idx, r.x + extrude, r.y + extrude));
    }
    Some(placements)
}

/// Pack a collection of RGBA8 sprites into a deterministic texture atlas using MaxRects BSSF.
pub fn pack_rgba_atlas(
    sprites: &[AtlasSpriteInput],
    cfg: AtlasPackConfig,
) -> Result<PackedAtlas, String> {
    if sprites.is_empty() {
        return Err("atlas packer requires at least 1 sprite".to_string());
    }
    if sprites.len() > MAX_ATLAS_SPRITES {
        return Err(format!(
            "atlas sprite count {} exceeds safety cap {MAX_ATLAS_SPRITES}",
            sprites.len()
        ));
    }
    let max_dim = cfg.max_dim.clamp(16, MAX_ATLAS_DIM_CAP);
    let extra = cfg
        .padding
        .saturating_add(cfg.extrude_px.saturating_mul(2));

    let mut total_area: u64 = 0;
    let mut min_w: u32 = 4;
    let mut min_h: u32 = 4;
    for (idx, s) in sprites.iter().enumerate() {
        if s.width == 0 || s.height == 0 {
            return Err(format!("sprite '{}' (#{idx}) has zero dimension", s.name));
        }
        let expected_bytes = (s.width as usize)
            .checked_mul(s.height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| format!("sprite '{}' dimension overflow", s.name))?;
        if s.rgba.len() != expected_bytes {
            return Err(format!(
                "sprite '{}' RGBA byte length {} != expected {}",
                s.name,
                s.rgba.len(),
                expected_bytes
            ));
        }
        let cw = s.width.saturating_add(extra);
        let ch = s.height.saturating_add(extra);
        if cw > max_dim || ch > max_dim {
            return Err(format!(
                "sprite '{}' ({}x{} + pad/extrude {}) exceeds max_dim {}",
                s.name, s.width, s.height, extra, max_dim
            ));
        }
        min_w = min_w.max(cw);
        min_h = min_h.max(ch);
        total_area = total_area.saturating_add((cw as u64) * (ch as u64));
    }

    // Sort descending by max(w, h), then area, then name for 100% determinism.
    let mut ordered: Vec<(usize, u32, u32)> = sprites
        .iter()
        .enumerate()
        .map(|(i, s)| (i, s.width, s.height))
        .collect();
    ordered.sort_by(|a, b| {
        b.1.max(b.2)
            .cmp(&a.1.max(a.2))
            .then_with(|| ((b.1 as u64) * (b.2 as u64)).cmp(&((a.1 as u64) * (a.2 as u64))))
            .then_with(|| sprites[a.0].name.cmp(&sprites[b.0].name))
    });

    let side_guess = (total_area as f64).sqrt().ceil() as u32;
    let mut cur_w = if cfg.power_of_two {
        next_pot(min_w.max(side_guess)).min(max_dim)
    } else {
        min_w.max(side_guess).min(max_dim)
    };
    let mut cur_h = if cfg.power_of_two {
        next_pot(min_h.max(side_guess)).min(max_dim)
    } else {
        min_h.max(side_guess).min(max_dim)
    };

    // Try halving height first if sprites fit in a wide 2:1 POT sheet.
    if cfg.power_of_two
        && cur_h > min_h * 2
        && cur_h >= 8
        && try_pack_into(&ordered, cur_w, cur_h / 2, cfg.padding, cfg.extrude_px).is_some()
    {
        cur_h /= 2;
    }

    let (atlas_w, atlas_h, placements) = loop {
        if let Some(p) = try_pack_into(&ordered, cur_w, cur_h, cfg.padding, cfg.extrude_px) {
            break (cur_w, cur_h, p);
        }
        if cur_w >= max_dim && cur_h >= max_dim {
            return Err(format!(
                "sprites do not fit within max_dim {max_dim}x{max_dim}"
            ));
        }
        if cur_w <= cur_h && cur_w < max_dim {
            cur_w = if cfg.power_of_two {
                (cur_w * 2).min(max_dim)
            } else {
                (cur_w + (cur_w / 4).max(32)).min(max_dim)
            };
        } else {
            cur_h = if cfg.power_of_two {
                (cur_h * 2).min(max_dim)
            } else {
                (cur_h + (cur_h / 4).max(32)).min(max_dim)
            };
        }
    };

    let (final_w, final_h) = if cfg.power_of_two {
        (atlas_w, atlas_h)
    } else {
        let mut max_x = 4u32;
        let mut max_y = 4u32;
        for &(orig_idx, px, py) in &placements {
            let s = &sprites[orig_idx];
            max_x = max_x.max(px + s.width + cfg.extrude_px);
            max_y = max_y.max(py + s.height + cfg.extrude_px);
        }
        // Round up to multiple of 4 for BC7 compatibility.
        let rw = max_x.div_ceil(4) * 4;
        let rh = max_y.div_ceil(4) * 4;
        (rw.min(atlas_w), rh.min(atlas_h))
    };

    let mut rgba = vec![0u8; (final_w as usize) * (final_h as usize) * 4];
    let mut regions = Vec::with_capacity(placements.len());
    let mut used_sprite_px: u64 = 0;

    fn blit_px(rgba: &mut [u8], final_w: u32, final_h: u32, dst_x: u32, dst_y: u32, pixel: [u8; 4]) {
        if dst_x < final_w && dst_y < final_h {
            let off = ((dst_y as usize) * (final_w as usize) + (dst_x as usize)) * 4;
            rgba[off..off + 4].copy_from_slice(&pixel);
        }
    }

    for &(orig_idx, ox, oy) in &placements {
        let s = &sprites[orig_idx];
        used_sprite_px += (s.width as u64) * (s.height as u64);

        // Copy sprite interior
        for sy in 0..s.height {
            let src_row = (sy as usize) * (s.width as usize) * 4;
            let dst_row = (((oy + sy) as usize) * (final_w as usize) + (ox as usize)) * 4;
            let row_bytes = (s.width as usize) * 4;
            rgba[dst_row..dst_row + row_bytes]
                .copy_from_slice(&s.rgba[src_row..src_row + row_bytes]);
        }

        // Extrude border pixels on all 4 edges + 4 corners
        let ex = cfg.extrude_px;
        if ex > 0 {
            let sample = |sx: u32, sy: u32| -> [u8; 4] {
                let o = ((sy as usize) * (s.width as usize) + (sx as usize)) * 4;
                [s.rgba[o], s.rgba[o + 1], s.rgba[o + 2], s.rgba[o + 3]]
            };
            // Top & bottom edges
            for sx in 0..s.width {
                let top = sample(sx, 0);
                let bot = sample(sx, s.height - 1);
                for d in 1..=ex {
                    if let Some(ty) = oy.checked_sub(d) {
                        blit_px(&mut rgba, final_w, final_h, ox + sx, ty, top);
                    }
                    blit_px(&mut rgba, final_w, final_h, ox + sx, oy + s.height - 1 + d, bot);
                }
            }
            // Left & right edges
            for sy in 0..s.height {
                let left = sample(0, sy);
                let right = sample(s.width - 1, sy);
                for d in 1..=ex {
                    if let Some(lx) = ox.checked_sub(d) {
                        blit_px(&mut rgba, final_w, final_h, lx, oy + sy, left);
                    }
                    blit_px(&mut rgba, final_w, final_h, ox + s.width - 1 + d, oy + sy, right);
                }
            }
            // 4 corners
            let tl = sample(0, 0);
            let tr = sample(s.width - 1, 0);
            let bl = sample(0, s.height - 1);
            let br = sample(s.width - 1, s.height - 1);
            for dy in 1..=ex {
                for dx in 1..=ex {
                    if let (Some(lx), Some(ty)) = (ox.checked_sub(dx), oy.checked_sub(dy)) {
                        blit_px(&mut rgba, final_w, final_h, lx, ty, tl);
                    }
                    if let Some(ty) = oy.checked_sub(dy) {
                        blit_px(&mut rgba, final_w, final_h, ox + s.width - 1 + dx, ty, tr);
                    }
                    if let Some(lx) = ox.checked_sub(dx) {
                        blit_px(&mut rgba, final_w, final_h, lx, oy + s.height - 1 + dy, bl);
                    }
                    blit_px(
                        &mut rgba,
                        final_w,
                        final_h,
                        ox + s.width - 1 + dx,
                        oy + s.height - 1 + dy,
                        br,
                    );
                }
            }
        }

        regions.push(AtlasRegion {
            name: s.name.clone(),
            x: ox,
            y: oy,
            width: s.width,
            height: s.height,
            u0: ox as f32 / final_w as f32,
            v0: oy as f32 / final_h as f32,
            u1: (ox + s.width) as f32 / final_w as f32,
            v1: (oy + s.height) as f32 / final_h as f32,
        });
    }

    regions.sort_by(|a, b| a.name.cmp(&b.name));
    let occupancy_ratio =
        used_sprite_px as f32 / ((final_w as f64) * (final_h as f64)).max(1.0) as f32;

    Ok(PackedAtlas {
        width: final_w,
        height: final_h,
        rgba,
        manifest: AtlasManifest {
            width: final_w,
            height: final_h,
            padding: cfg.padding,
            extrude_px: cfg.extrude_px,
            occupancy_ratio,
            regions,
        },
    })
}

/// Pack a [`PackedAtlas`] (JSON manifest + BC7-compressed or RGBA8 texture) into an [`ApakWriter`].
#[cfg(feature = "cook")]
pub fn pack_atlas_into_apak(
    writer: &mut ApakWriter,
    prefix: &str,
    atlas: &PackedAtlas,
) -> Result<(), String> {
    let clean_prefix = prefix.trim_matches('/');
    let manifest_bytes = serde_json::to_vec_pretty(&atlas.manifest.to_json_value())
        .map_err(|e| format!("failed to serialize atlas manifest: {e}"))?;
    let manifest_key = format!("{clean_prefix}/manifest.json");
    writer.add_entry(&manifest_key, &manifest_bytes);

    if atlas.width.is_multiple_of(4) && atlas.height.is_multiple_of(4) {
        let bc7 = compress_rgba_to_bc7_mode6(atlas.width, atlas.height, &atlas.rgba);
        let bc7_key = format!("{clean_prefix}/atlas.bc7");
        writer.add_entry(&bc7_key, &bc7);
    } else {
        let raw_key = format!("{clean_prefix}/atlas.rgba8");
        writer.add_entry(&raw_key, &atlas.rgba);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "cook")]
    use crate::asset_cook::ApakReader;

    fn solid_sprite(name: &str, w: u32, h: u32, color: [u8; 4]) -> AtlasSpriteInput {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            rgba.extend_from_slice(&color);
        }
        AtlasSpriteInput {
            name: name.to_string(),
            width: w,
            height: h,
            rgba,
        }
    }

    #[test]
    fn maxrects_packs_64_varied_sprites_without_overlap_and_extrudes_borders() {
        let mut sprites = Vec::new();
        for i in 0..64u32 {
            let w = 16 + (i * 13) % 80;
            let h = 16 + (i * 29) % 64;
            sprites.push(solid_sprite(
                &format!("icon_{i:02}"),
                w,
                h,
                [(i * 7) as u8, (i * 19) as u8, (i * 37) as u8, 255],
            ));
        }

        let cfg = AtlasPackConfig {
            max_dim: 2048,
            padding: 2,
            extrude_px: 1,
            power_of_two: true,
        };
        let packed = pack_rgba_atlas(&sprites, cfg).expect("pack 64 sprites");
        assert!(packed.width.is_power_of_two());
        assert!(packed.height.is_power_of_two());
        assert_eq!(packed.manifest.regions.len(), 64);
        assert!(packed.manifest.occupancy_ratio > 0.25);

        // Zero-overlap check across all region pairs
        for i in 0..packed.manifest.regions.len() {
            let a = &packed.manifest.regions[i];
            assert!(a.x + a.width <= packed.width);
            assert!(a.y + a.height <= packed.height);
            assert!(a.u0 >= 0.0 && a.u1 <= 1.0 && a.u0 < a.u1);
            assert!(a.v0 >= 0.0 && a.v1 <= 1.0 && a.v0 < a.v1);
            for b in &packed.manifest.regions[(i + 1)..] {
                let overlap =
                    a.x < b.x + b.width && a.x + a.width > b.x && a.y < b.y + b.height && a.y + a.height > b.y;
                assert!(!overlap, "regions '{}' and '{}' overlap", a.name, b.name);
            }
        }

        // Border extrusion check on first sprite
        let r0 = &packed.manifest.regions[0];
        let interior = ((r0.y as usize) * (packed.width as usize) + (r0.x as usize)) * 4;
        let extruded_left = ((r0.y as usize) * (packed.width as usize) + ((r0.x - 1) as usize)) * 4;
        assert_eq!(
            &packed.rgba[interior..interior + 4],
            &packed.rgba[extruded_left..extruded_left + 4]
        );

        // Determinism check
        let packed2 = pack_rgba_atlas(&sprites, cfg).expect("repack");
        assert_eq!(packed.rgba, packed2.rgba);
        assert_eq!(packed.manifest, packed2.manifest);

        // .apak round-trip check
        #[cfg(feature = "cook")]
        {
            let mut writer = ApakWriter::new();
            pack_atlas_into_apak(&mut writer, "ui/hud", &packed).expect("apak pack");
            let bytes = writer.finish();
            let reader = ApakReader::open(&bytes).expect("open apak");
            assert!(reader.get("ui/hud/manifest.json").expect("manifest").is_some());
            assert!(reader.get("ui/hud/atlas.bc7").expect("bc7").is_some());
        }
    }

    #[test]
    fn oversized_sprite_is_rejected_cleanly() {
        let big = solid_sprite("too_big", 64, 64, [255, 0, 0, 255]);
        let err = pack_rgba_atlas(
            &[big],
            AtlasPackConfig {
                max_dim: 32,
                padding: 2,
                extrude_px: 1,
                power_of_two: true,
            },
        )
        .unwrap_err();
        assert!(err.contains("exceeds max_dim"), "unexpected error: {err}");
    }
}
