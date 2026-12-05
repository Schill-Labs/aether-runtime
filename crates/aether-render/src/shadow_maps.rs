//! Raster shadow maps: cascaded directional shadows and a local-light shadow atlas.
//!
//! This module is the CPU-side core: cascade fitting with stable texel snapping and the atlas
//! allocator with a tile budget and static-caster caching (only dirty tiles are re-rendered). It
//! is pure math with no GPU state so it is deterministic and unit tested.

use glam::{Mat4, Vec3, Vec4};

pub const MAX_CASCADES: usize = 4;

/// Cascade layout settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CascadeConfig {
    pub count: usize,
    /// 0 = uniform splits, 1 = logarithmic splits.
    pub split_lambda: f32,
    /// Far distance of the last cascade (metres from the camera).
    pub max_distance: f32,
    /// Shadow map resolution per cascade (texels).
    pub resolution: u32,
    /// Fraction of each cascade (from its far edge) over which it blends into the next.
    pub blend_fraction: f32,
    /// Extra depth range behind the cascade toward the light so off-screen casters still land.
    pub caster_margin: f32,
}

impl Default for CascadeConfig {
    fn default() -> Self {
        Self {
            count: MAX_CASCADES,
            split_lambda: 0.75,
            max_distance: 120.0,
            resolution: 2048,
            blend_fraction: 0.1,
            caster_margin: 80.0,
        }
    }
}

/// One fitted cascade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cascade {
    /// World -> light clip space (orthographic, depth 0..1).
    pub view_proj: Mat4,
    /// View-space distance where this cascade ends.
    pub split_far: f32,
    /// World-space size of one shadow texel.
    pub texel_world: f32,
    /// Radius of the fitted bounding sphere.
    pub radius: f32,
}

/// Practical split scheme: blend of uniform and logarithmic splits. Returns `count` far distances;
/// the last equals `far`.
pub fn cascade_splits(near: f32, far: f32, count: usize, lambda: f32) -> Vec<f32> {
    let count = count.clamp(1, MAX_CASCADES);
    let near = near.max(1e-3);
    (1..=count)
        .map(|i| {
            let t = i as f32 / count as f32;
            let uniform = near + (far - near) * t;
            let log = near * (far / near).powf(t);
            let d = uniform + (log - uniform) * lambda.clamp(0.0, 1.0);
            if i == count { far } else { d }
        })
        .collect()
}

/// Fit stable cascades. `view` is world -> view (camera looks down -Z), `fov_y` in radians.
///
/// Stability: each cascade is fitted to a bounding *sphere* of its frustum slice, with the radius
/// rounded up to 1/16 m, so camera rotation never changes the projection size; the sphere centre is
/// then snapped to whole shadow texels in light space, so camera translation moves the shadow map
/// only in texel steps and edges do not shimmer.
pub fn compute_cascades(
    cfg: &CascadeConfig,
    view: Mat4,
    fov_y: f32,
    aspect: f32,
    near: f32,
    light_dir_to_light: Vec3,
) -> Vec<Cascade> {
    let splits = cascade_splits(near, cfg.max_distance, cfg.count, cfg.split_lambda);
    let inv_view = view.inverse();
    let tan_y = (fov_y * 0.5).tan();
    let tan_x = tan_y * aspect;
    let to_light = light_dir_to_light.normalize_or_zero();
    let to_light = if to_light == Vec3::ZERO { Vec3::Y } else { to_light };
    let up = if to_light.dot(Vec3::Y).abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    let res = cfg.resolution.max(1) as f32;

    let mut out = Vec::with_capacity(splits.len());
    let mut slice_near = near.max(1e-3);
    for &slice_far in &splits {
        let mut corners = [Vec3::ZERO; 8];
        for (i, c) in corners.iter_mut().enumerate() {
            let d = if i < 4 { slice_near } else { slice_far };
            let x = if i & 1 == 0 { -1.0 } else { 1.0 } * tan_x * d;
            let y = if i & 2 == 0 { -1.0 } else { 1.0 } * tan_y * d;
            *c = (inv_view * Vec4::new(x, y, -d, 1.0)).truncate();
        }
        let centre = corners.iter().copied().sum::<Vec3>() / 8.0;
        let mut radius = corners.iter().map(|c| c.distance(centre)).fold(0.0f32, f32::max);
        radius = (radius * 16.0).ceil() / 16.0;
        let texel = 2.0 * radius / res;

        // Fixed light rotation (no translation), so snapping happens in a frame that does not
        // depend on the sphere centre: the centre is snapped to whole texels in light space.
        let rot = glam::camera::rh::view::look_at_mat4(Vec3::ZERO, -to_light, up);
        let mut c_ls = rot.transform_point3(centre);
        c_ls.x = (c_ls.x / texel).floor() * texel;
        c_ls.y = (c_ls.y / texel).floor() * texel;
        let shift = Mat4::from_translation(-c_ls);
        // The light looks down -Z; casters toward the light have larger view z. Put the near plane
        // `radius + caster_margin` toward the light of the sphere centre and the far plane at its back.
        let proj = glam::camera::rh::proj::directx::orthographic(-radius, radius, -radius, radius, -(radius + cfg.caster_margin), radius);
        out.push(Cascade {
            view_proj: proj * shift * rot,
            split_far: slice_far,
            texel_world: texel,
            radius,
        });
        slice_near = slice_far;
    }
    out
}

/// Cascade index for a view-space depth plus a blend weight toward the next cascade (0 = none).
pub fn select_cascade(cascades: &[Cascade], view_depth: f32, blend_fraction: f32) -> (usize, f32) {
    let mut start = 0.0f32;
    for (i, c) in cascades.iter().enumerate() {
        if view_depth <= c.split_far || i + 1 == cascades.len() {
            let len = (c.split_far - start).max(1e-4);
            let blend_start = c.split_far - len * blend_fraction.clamp(0.0, 0.5);
            let w = if i + 1 < cascades.len() && view_depth > blend_start {
                ((view_depth - blend_start) / (c.split_far - blend_start)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            return (i, w);
        }
        start = c.split_far;
    }
    (0, 0.0)
}

/// A tile in the local-light shadow atlas, in texels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtlasTile {
    pub x: u32,
    pub y: u32,
    pub size: u32,
}

#[derive(Clone, Debug)]
struct Slot {
    light_id: u64,
    tile: AtlasTile,
    /// Signature of the static casters + light transform at the last render.
    signature: Option<u64>,
    last_used_frame: u64,
}

/// Shadow atlas for spot / point-light faces: a square atlas cut into a fixed grid of tiles with a
/// hard tile budget, least-recently-used eviction, and per-tile signatures so tiles whose light and
/// static casters did not change are *not* re-rendered.
#[derive(Debug)]
pub struct ShadowAtlas {
    atlas_size: u32,
    tile_size: u32,
    budget: usize,
    slots: Vec<Slot>,
    frame: u64,
}

impl ShadowAtlas {
    /// `atlas_size` and `tile_size` are texels; `budget` caps simultaneously resident tiles.
    pub fn new(atlas_size: u32, tile_size: u32, budget: usize) -> Self {
        let per_row = (atlas_size / tile_size.max(1)).max(1) as usize;
        Self {
            atlas_size,
            tile_size: tile_size.max(1),
            budget: budget.min(per_row * per_row),
            slots: Vec::new(),
            frame: 0,
        }
    }

    pub fn capacity(&self) -> usize {
        self.budget
    }

    pub fn resident(&self) -> usize {
        self.slots.len()
    }

    pub fn begin_frame(&mut self) {
        self.frame += 1;
    }

    fn tile_for_index(&self, index: usize) -> AtlasTile {
        let per_row = (self.atlas_size / self.tile_size) as usize;
        AtlasTile {
            x: (index % per_row) as u32 * self.tile_size,
            y: (index / per_row) as u32 * self.tile_size,
            size: self.tile_size,
        }
    }

    /// Request a tile for a light face. Returns the tile and whether it must be re-rendered given
    /// `signature` (hash of the light transform and its static casters). Returns `None` when the
    /// budget is exhausted by tiles used this frame.
    pub fn request(&mut self, light_id: u64, signature: u64, dynamic_casters: bool) -> Option<(AtlasTile, bool)> {
        if let Some(slot) = self.slots.iter_mut().find(|s| s.light_id == light_id) {
            slot.last_used_frame = self.frame;
            let dirty = dynamic_casters || slot.signature != Some(signature);
            slot.signature = Some(signature);
            return Some((slot.tile, dirty));
        }
        let index = if self.slots.len() < self.budget {
            let used: Vec<AtlasTile> = self.slots.iter().map(|s| s.tile).collect();
            (0..self.budget).find(|i| !used.contains(&self.tile_for_index(*i)))?
        } else {
            // Evict the least recently used slot that was not used this frame.
            let (victim, _) = self
                .slots
                .iter()
                .enumerate()
                .filter(|(_, s)| s.last_used_frame < self.frame)
                .min_by_key(|(_, s)| s.last_used_frame)?;
            let tile = self.slots.swap_remove(victim).tile;
            let per_row = (self.atlas_size / self.tile_size) as usize;
            (tile.y / self.tile_size) as usize * per_row + (tile.x / self.tile_size) as usize
        };
        let tile = self.tile_for_index(index);
        self.slots.push(Slot { light_id, tile, signature: Some(signature), last_used_frame: self.frame });
        Some((tile, true))
    }
}

/// Order-independent-free hash helper for building tile signatures from raw floats / ids.
pub fn signature_of(values: &[f32], caster_ids: &[u64]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for v in values {
        for b in v.to_bits().to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    for id in caster_ids {
        for b in id.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

/// Soft-shadow filter quality.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadowFilter {
    /// 8-tap rotated Poisson PCF.
    Pcf8,
    /// 16-tap rotated Poisson PCF.
    Pcf16,
    /// Percentage-closer soft shadows: blocker search, penumbra-sized 16-tap PCF.
    Pcss,
}

/// Quality settings for raster shadows (resolution, cascade count, filter, contact shadows).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowSettings {
    pub enabled: bool,
    pub cascades: CascadeConfig,
    pub filter: ShadowFilter,
    /// Screen-space contact shadows from a camera depth copy.
    pub contact: bool,
    /// Atlas edge in texels; `local_tile` and `local_budget` carve it into face tiles.
    pub atlas_size: u32,
    pub local_tile: u32,
    /// Maximum simultaneously resident local-light tiles (a point light uses six, a spot one).
    pub local_budget: usize,
    /// Tangent of the sun's angular radius (drives the PCSS penumbra).
    pub sun_angular_tan: f32,
}

impl Default for ShadowSettings {
    fn default() -> Self {
        Self::for_level("high")
    }
}

impl ShadowSettings {
    /// Settings for a scalability level name (`low | medium | high | ultra`).
    pub fn for_level(level: &str) -> Self {
        let base = CascadeConfig::default();
        match level {
            "low" => Self {
                enabled: true,
                cascades: CascadeConfig { count: 2, resolution: 1024, max_distance: 60.0, ..base },
                filter: ShadowFilter::Pcf8,
                contact: false,
                atlas_size: 2048,
                local_tile: 256,
                local_budget: 12,
                sun_angular_tan: 0.0047,
            },
            "medium" => Self {
                enabled: true,
                cascades: CascadeConfig { count: 3, resolution: 2048, max_distance: 90.0, ..base },
                filter: ShadowFilter::Pcf16,
                contact: true,
                atlas_size: 4096,
                local_tile: 512,
                local_budget: 24,
                sun_angular_tan: 0.0047,
            },
            "ultra" => Self {
                enabled: true,
                cascades: CascadeConfig { count: 4, resolution: 3072, max_distance: 160.0, ..base },
                filter: ShadowFilter::Pcss,
                contact: true,
                atlas_size: 4096,
                local_tile: 512,
                local_budget: 48,
                sun_angular_tan: 0.0093,
            },
            _ => Self {
                enabled: true,
                cascades: CascadeConfig { count: 4, resolution: 2048, ..base },
                filter: ShadowFilter::Pcss,
                contact: true,
                atlas_size: 4096,
                local_tile: 512,
                local_budget: 36,
                sun_angular_tan: 0.0093,
            },
        }
    }

    pub fn disabled() -> Self {
        Self { enabled: false, ..Self::default() }
    }
}

/// What the shadow system did in the last frame (for tests, telemetry and budgets).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShadowStats {
    pub cascades_rendered: u32,
    pub local_tiles_rendered: u32,
    pub local_tiles_resident: u32,
    pub local_lights_shadowed: u32,
    pub casters_drawn: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view_at(eye: Vec3, yaw: f32) -> Mat4 {
        let dir = Vec3::new(yaw.sin(), -0.2, -yaw.cos()).normalize();
        glam::camera::rh::view::look_at_mat4(eye, eye + dir, Vec3::Y)
    }

    #[test]
    fn splits_are_monotonic_and_end_at_max_distance() {
        let s = cascade_splits(0.1, 120.0, 4, 0.75);
        assert_eq!(s.len(), 4);
        assert!(s.windows(2).all(|w| w[0] < w[1]));
        assert!((s[3] - 120.0).abs() < 1e-3);
        assert!(s[0] > 0.1 && s[0] < 30.0);
    }

    #[test]
    fn camera_rotation_does_not_change_cascade_size() {
        let cfg = CascadeConfig::default();
        let l = Vec3::new(0.3, 0.8, 0.5);
        let a = compute_cascades(&cfg, view_at(Vec3::new(1.0, 2.0, 3.0), 0.0), 1.0, 16.0 / 9.0, 0.1, l);
        let b = compute_cascades(&cfg, view_at(Vec3::new(1.0, 2.0, 3.0), 2.1), 1.0, 16.0 / 9.0, 0.1, l);
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.radius, y.radius);
            assert_eq!(x.texel_world, y.texel_world);
        }
    }

    #[test]
    fn camera_translation_moves_the_shadow_map_in_whole_texels() {
        let cfg = CascadeConfig { count: 2, ..CascadeConfig::default() };
        let l = Vec3::new(0.3, 0.8, 0.5).normalize();
        let base = compute_cascades(&cfg, view_at(Vec3::new(0.0, 2.0, 0.0), 0.4), 1.0, 1.7, 0.1, l);
        for step in [0.013f32, 0.171, 0.5, 1.37] {
            let moved = compute_cascades(&cfg, view_at(Vec3::new(step, 2.0, step * 0.5), 0.4), 1.0, 1.7, 0.1, l);
            for (a, b) in base.iter().zip(&moved) {
                // A fixed world point must land on the same sub-texel fraction in both maps,
                // which is what prevents shimmering.
                let p = Vec3::new(7.0, 0.0, -11.0);
                let to_texel = |c: &Cascade| {
                    let clip = c.view_proj.project_point3(p);
                    (clip.truncate() * 0.5 + glam::Vec2::splat(0.5)) * cfg.resolution as f32
                };
                let (ta, tb) = (to_texel(a), to_texel(b));
                let frac = |v: f32| v - v.floor();
                let d = |x: f32, y: f32| {
                    let d = (frac(x) - frac(y)).abs();
                    d.min(1.0 - d)
                };
                assert!(d(ta.x, tb.x) < 0.02, "x frac drift {} at step {step}", d(ta.x, tb.x));
                assert!(d(ta.y, tb.y) < 0.02, "y frac drift {} at step {step}", d(ta.y, tb.y));
            }
        }
    }

    #[test]
    fn every_frustum_point_lands_inside_its_cascade() {
        let cfg = CascadeConfig::default();
        let view = view_at(Vec3::new(5.0, 3.0, -2.0), 1.1);
        let (fov, aspect) = (1.0f32, 16.0 / 9.0);
        let c = compute_cascades(&cfg, view, fov, aspect, 0.1, Vec3::new(0.2, 0.9, 0.3));
        let inv = view.inverse();
        let (ty, tx) = ((fov * 0.5).tan(), (fov * 0.5).tan() * aspect);
        let mut near = 0.1f32;
        for cascade in &c {
            for &d in &[near, (near + cascade.split_far) * 0.5, cascade.split_far] {
                for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0), (0.0, 0.0)] {
                    let p = (inv * Vec4::new(sx * tx * d, sy * ty * d, -d, 1.0)).truncate();
                    let clip = cascade.view_proj.project_point3(p);
                    assert!(clip.x.abs() <= 1.001 && clip.y.abs() <= 1.001, "xy {clip:?}");
                    assert!((0.0..=1.0).contains(&clip.z), "z {clip:?}");
                }
            }
            near = cascade.split_far;
        }
    }

    #[test]
    fn cascade_selection_blends_only_near_the_far_edge() {
        let cfg = CascadeConfig::default();
        let c = compute_cascades(&cfg, view_at(Vec3::ZERO, 0.0), 1.0, 1.7, 0.1, Vec3::Y);
        let (i0, w0) = select_cascade(&c, 0.2, 0.1);
        assert_eq!((i0, w0), (0, 0.0));
        let (i1, w1) = select_cascade(&c, c[0].split_far - 1e-3, 0.1);
        assert_eq!(i1, 0);
        assert!(w1 > 0.9);
        let (i2, _) = select_cascade(&c, c[0].split_far + 0.01, 0.1);
        assert_eq!(i2, 1);
        let (last, w) = select_cascade(&c, 1e6, 0.1);
        assert_eq!((last, w), (c.len() - 1, 0.0));
    }

    #[test]
    fn atlas_caches_static_tiles_and_redraws_only_dirty_ones() {
        let mut atlas = ShadowAtlas::new(4096, 1024, 16);
        atlas.begin_frame();
        let (t0, dirty0) = atlas.request(1, 111, false).unwrap();
        assert!(dirty0, "first request renders");
        atlas.begin_frame();
        let (t1, dirty1) = atlas.request(1, 111, false).unwrap();
        assert_eq!(t0, t1);
        assert!(!dirty1, "unchanged static tile must be cached");
        atlas.begin_frame();
        assert!(atlas.request(1, 222, false).unwrap().1, "signature change re-renders");
        atlas.begin_frame();
        assert!(atlas.request(1, 222, true).unwrap().1, "dynamic casters re-render every frame");
    }

    #[test]
    fn atlas_respects_budget_and_evicts_least_recently_used() {
        let mut atlas = ShadowAtlas::new(2048, 1024, 4);
        atlas.begin_frame();
        let mut tiles = Vec::new();
        for id in 0..4u64 {
            tiles.push(atlas.request(id, 1, false).unwrap().0);
        }
        tiles.sort_by_key(|t| (t.y, t.x));
        tiles.dedup();
        assert_eq!(tiles.len(), 4, "tiles must not overlap");
        // All four used this frame: nothing can be evicted.
        assert!(atlas.request(99, 1, false).is_none());
        atlas.begin_frame();
        atlas.request(1, 1, false).unwrap();
        atlas.request(2, 1, false).unwrap();
        atlas.request(3, 1, false).unwrap();
        // Light 0 is the least recently used; light 99 takes its tile.
        let (t, dirty) = atlas.request(99, 1, false).unwrap();
        assert!(dirty);
        assert_eq!(atlas.resident(), 4);
        assert!(tiles.contains(&t));
    }

    #[test]
    fn signature_changes_with_light_or_casters() {
        let a = signature_of(&[1.0, 2.0, 3.0], &[7, 8]);
        assert_eq!(a, signature_of(&[1.0, 2.0, 3.0], &[7, 8]));
        assert_ne!(a, signature_of(&[1.0, 2.0, 3.5], &[7, 8]));
        assert_ne!(a, signature_of(&[1.0, 2.0, 3.0], &[7, 9]));
    }
}
