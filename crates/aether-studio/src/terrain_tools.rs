//! Terrain Sculpting & Foliage Painting workstation panel for native `aether-studio`.
//!
//! Renders as a compact floating top strip over the live 3D viewport so artists can
//! left-click and drag directly on the 3D scene with a live raycast brush cursor.

use crate::ui::{PanelId, Rect, UiBuilder};
use crate::viewport::window_to_output_pixel;
use aether_core::world_doc::MeshRef;
use aether_host::HostCore;
use aether_render::gizmo::camera_ray_from_pixel;
use aether_render::Camera;
use glam::Vec3;

pub const TERRAIN_STRIP_HEIGHT: f32 = 74.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerrainBrushMode {
    Raise,
    Lower,
    Smooth,
    Flatten,
    PaintSplat,
    ScatterFoliage,
}

impl TerrainBrushMode {
    pub const ALL: [Self; 6] = [
        Self::Raise,
        Self::Lower,
        Self::Smooth,
        Self::Flatten,
        Self::PaintSplat,
        Self::ScatterFoliage,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Raise => "Raise",
            Self::Lower => "Lower",
            Self::Smooth => "Smooth",
            Self::Flatten => "Flatten",
            Self::PaintSplat => "Splat",
            Self::ScatterFoliage => "Foliage",
        }
    }
}

pub struct TerrainToolsPanel {
    pub brush: TerrainBrushMode,
    pub brush_radius_m: f32,
    pub brush_strength: f32,
    pub grid_size: usize,
    pub heights: Vec<f32>,
    pub foliage_count: usize,
    pub hover_world_xz: Option<[f32; 2]>,
    pub hover_screen_xy: Option<[f32; 2]>,
    pub last_foliage_xz: Option<[f32; 2]>,
    pub strokes_applied: u32,
    pub status: String,
}

impl Default for TerrainToolsPanel {
    fn default() -> Self {
        let grid_size = 32usize;
        Self {
            brush: TerrainBrushMode::Raise,
            brush_radius_m: 4.0,
            brush_strength: 0.45,
            grid_size,
            heights: vec![0.0; grid_size * grid_size],
            foliage_count: 0,
            hover_world_xz: None,
            hover_screen_xy: None,
            last_foliage_xz: None,
            strokes_applied: 0,
            status: "Drag in viewport to sculpt (32x32 grid)".to_string(),
        }
    }
}

impl TerrainToolsPanel {
    /// Apply a deterministic brush stamp at normalized `(u, v)` coordinates in `[0, 1]`.
    pub fn stamp_brush(&mut self, u: f32, v: f32) {
        let n = self.grid_size;
        let cx = u.clamp(0.0, 1.0) * (n.saturating_sub(1)) as f32;
        let cz = v.clamp(0.0, 1.0) * (n.saturating_sub(1)) as f32;
        let rad = self.brush_radius_m.clamp(1.0, 16.0);
        for z in 0..n {
            for x in 0..n {
                let dx = x as f32 - cx;
                let dz = z as f32 - cz;
                let d = (dx * dx + dz * dz).sqrt();
                if d > rad {
                    continue;
                }
                let falloff = (1.0 - d / rad).powi(2) * self.brush_strength;
                let idx = z * n + x;
                match self.brush {
                    TerrainBrushMode::Raise => self.heights[idx] += falloff,
                    TerrainBrushMode::Lower => self.heights[idx] -= falloff,
                    TerrainBrushMode::Flatten => self.heights[idx] *= 1.0 - falloff.min(0.95),
                    TerrainBrushMode::Smooth => {
                        let mut sum = self.heights[idx];
                        let mut cnt = 1.0;
                        if x > 0 {
                            sum += self.heights[idx - 1];
                            cnt += 1.0;
                        }
                        if x + 1 < n {
                            sum += self.heights[idx + 1];
                            cnt += 1.0;
                        }
                        if z > 0 {
                            sum += self.heights[idx - n];
                            cnt += 1.0;
                        }
                        if z + 1 < n {
                            sum += self.heights[idx + n];
                            cnt += 1.0;
                        }
                        self.heights[idx] =
                            self.heights[idx] + ((sum / cnt) - self.heights[idx]) * falloff.min(1.0);
                    }
                    TerrainBrushMode::PaintSplat | TerrainBrushMode::ScatterFoliage => {}
                }
            }
        }
        self.strokes_applied = self.strokes_applied.saturating_add(1);
        self.status = format!("Applied {:?} @ ({u:.2},{v:.2})", self.brush);
    }

    /// Raycast mouse pointer into the 3D viewport onto the `y = 0` terrain plane and sculpt/paint
    /// directly while `left_down` is held. Preserves `GroundPlane` and `HeroCube`.
    pub fn handle_viewport_sculpt(
        &mut self,
        host: &mut HostCore,
        cam: &Camera,
        mouse_xy: [f32; 2],
        vp_rect: Rect,
        screen_size: (u32, u32),
        left_down: bool,
    ) -> bool {
        if !vp_rect.contains(mouse_xy[0], mouse_xy[1])
            || mouse_xy[1] <= vp_rect.y + TERRAIN_STRIP_HEIGHT + 4.0
        {
            self.hover_screen_xy = None;
            return false;
        }
        self.hover_screen_xy = Some(mouse_xy);

        let Some([ox, oy]) =
            window_to_output_pixel(mouse_xy[0], mouse_xy[1], vp_rect, screen_size, screen_size)
        else {
            return false;
        };
        let (orig, dir) = camera_ray_from_pixel(cam, ox as f32, oy as f32, screen_size.0, screen_size.1);
        let orig_v = Vec3::from_array(orig);
        let dir_v = Vec3::from_array(dir);
        if dir_v.y.abs() < 1e-4 {
            self.hover_world_xz = None;
            return false;
        }
        let t = -orig_v.y / dir_v.y;
        if !(0.05..=250.0).contains(&t) {
            self.hover_world_xz = None;
            return false;
        }
        let hit = orig_v + dir_v * t;
        let wx = hit.x.clamp(-12.0, 12.0);
        let wz = hit.z.clamp(-12.0, 12.0);
        self.hover_world_xz = Some([wx, wz]);

        if !left_down {
            self.last_foliage_xz = None;
            return false;
        }

        let u = ((wx + 12.0) / 24.0).clamp(0.0, 1.0);
        let v = ((wz + 12.0) / 24.0).clamp(0.0, 1.0);
        if self.brush == TerrainBrushMode::ScatterFoliage {
            let far_enough = self.last_foliage_xz.is_none_or(|[lx, lz]| {
                let dx = wx - lx;
                let dz = wz - lz;
                (dx * dx + dz * dz).sqrt() >= 1.2
            });
            if !far_enough {
                return false;
            }
            self.last_foliage_xz = Some([wx, wz]);
            self.foliage_count += 1;
            let root = host.unified().root_entity_id;
            let mat_id = host.unified_mut().scene.alloc_material("FoliageBrushMat");
            if let Some(m) = host.unified_mut().scene.materials.get_mut(&mat_id) {
                m.base_color = [0.15, 0.42, 0.18, 1.0];
                m.metallic = 0.02;
                m.roughness = 0.76;
            }
            let id = host
                .unified_mut()
                .scene
                .spawn(format!("FoliageBrush_{}", self.foliage_count));
            if let Some(ent) = host.unified_mut().scene.get_mut(id) {
                ent.transform.translation = [wx, 0.9, wz];
                ent.transform.scale = [0.75, 1.8, 0.75];
                ent.mesh = Some(MeshRef {
                    asset_path: "primitive:cube".to_string(),
                    ..Default::default()
                });
                ent.material = Some(mat_id);
            }
            host.unified_mut().scene.reparent(id, Some(root));
            host.unified_mut().scene.propagate_transforms();
            self.strokes_applied = self.strokes_applied.saturating_add(1);
            self.status = format!("Painted foliage #{} @ ({wx:.1}, {wz:.1})", self.foliage_count);
            return true;
        }

        self.stamp_brush(u, v);
        // Update/create a visible SculptedTerrain mound reflecting local heightfield elevation.
        let gx = ((u * (self.grid_size - 1) as f32).round() as usize).min(self.grid_size - 1);
        let gz = ((v * (self.grid_size - 1) as f32).round() as usize).min(self.grid_size - 1);
        let h = self.heights[gz * self.grid_size + gx].clamp(-1.5, 4.5);
        let mound_name = format!("SculptedTerrain_{}_{}", gx / 4, gz / 4);
        let existing_id = host
            .unified()
            .scene
            .entities
            .values()
            .find(|e| e.name == mound_name)
            .map(|e| e.id);
        let eid = if let Some(id) = existing_id {
            id
        } else {
            let root = host.unified().root_entity_id;
            let mat_id = host.unified_mut().scene.alloc_material("SculptedTerrainMat");
            if let Some(m) = host.unified_mut().scene.materials.get_mut(&mat_id) {
                m.base_color = [0.34, 0.31, 0.26, 1.0];
                m.metallic = 0.04;
                m.roughness = 0.85;
            }
            let id = host.unified_mut().scene.spawn(mound_name);
            if let Some(ent) = host.unified_mut().scene.get_mut(id) {
                ent.mesh = Some(MeshRef {
                    asset_path: "primitive:cube".to_string(),
                    ..Default::default()
                });
                ent.material = Some(mat_id);
            }
            host.unified_mut().scene.reparent(id, Some(root));
            id
        };
        if let Some(ent) = host.unified_mut().scene.get_mut(eid) {
            let sy = (h.abs() + 0.15).max(0.15);
            ent.transform.translation = [wx, h * 0.5, wz];
            ent.transform.scale = [self.brush_radius_m * 0.45, sy, self.brush_radius_m * 0.45];
        }
        host.unified_mut().scene.propagate_transforms();
        true
    }

    /// Generate procedural alpine ridge heightfield and spawn landmark rock/foliage props.
    pub fn generate_ridge_and_scatter(&mut self, host: &mut HostCore) -> usize {
        let n = self.grid_size;
        for z in 0..n {
            for x in 0..n {
                let fx = x as f32 / n as f32 * std::f32::consts::TAU;
                let fz = z as f32 / n as f32 * std::f32::consts::TAU;
                self.heights[z * n + x] = (fx.sin() * fz.cos()).abs() * 3.5;
            }
        }
        let root = host.unified().root_entity_id;
        let mat_id = host.unified_mut().scene.alloc_material("FoliageCluster");
        if let Some(m) = host.unified_mut().scene.materials.get_mut(&mat_id) {
            m.base_color = [0.16, 0.38, 0.18, 1.0];
            m.metallic = 0.02;
            m.roughness = 0.78;
        }
        let offsets = [
            (-5.8, -5.6),
            (5.8, -5.6),
            (-5.8, 5.6),
            (5.8, 5.6),
        ];
        for (idx, (ox, oz)) in offsets.iter().enumerate() {
            let id = host.unified_mut().scene.spawn(format!("FoliageTree_{idx}"));
            if let Some(ent) = host.unified_mut().scene.get_mut(id) {
                ent.transform.translation = [*ox, 1.15, *oz];
                ent.transform.scale = [0.95, 2.4, 0.95];
                ent.mesh = Some(MeshRef {
                    asset_path: "primitive:cube".to_string(),
                    ..Default::default()
                });
                ent.material = Some(mat_id);
            }
            host.unified_mut().scene.reparent(id, Some(root));
        }
        host.unified_mut().scene.propagate_transforms();
        self.foliage_count += offsets.len();
        self.status = format!(
            "Generated ridge ({} verts) + {} foliage clusters",
            n * n,
            self.foliage_count
        );
        self.foliage_count
    }

    pub fn render_panel(&mut self, ui: &mut UiBuilder, host: &mut HostCore, bounds: Rect) -> bool {
        let mut scene_changed = false;
        let strip_h = TERRAIN_STRIP_HEIGHT.min(bounds.h);
        let strip = Rect::new(bounds.x, bounds.y, bounds.w, strip_h);
        ui.draw.set_clip(Some(bounds.clip_u32()));
        ui.draw.push_rect(
            [strip.x, strip.y, strip.w, strip.h],
            [0.085, 0.09, 0.102, 0.94],
            ui.palette.accent_cyan,
            1.0,
            4.0,
        );

        let pad = 8.0;
        let mut y = strip.y + 6.0;
        let hover_str = self
            .hover_world_xz
            .map(|[x, z]| format!("  |  Hit:({x:.1},{z:.1})"))
            .unwrap_or_default();
        ui.label(
            strip.x + pad,
            y,
            ui.palette.text_primary,
            &format!("Terrain Sculpt  |  {}{hover_str}", self.status),
        );
        y += 22.0;

        let mut bx = strip.x + pad;
        for mode in TerrainBrushMode::ALL {
            let bw = 62.0;
            if bx + bw > strip.right() - pad {
                break;
            }
            if ui.button(
                PanelId::Viewport,
                &format!("terr.brush.{mode:?}"),
                Rect::new(bx, y, bw, 22.0),
                mode.label(),
                self.brush == mode,
            ) {
                self.brush = mode;
            }
            bx += bw + 4.0;
        }
        if bx + 84.0 <= strip.right() - pad
            && ui.button(
                PanelId::Viewport,
                "terr.rad",
                Rect::new(bx, y, 84.0, 22.0),
                &format!("Rad:{:.0}m", self.brush_radius_m),
                false,
            )
        {
            self.brush_radius_m = if self.brush_radius_m >= 12.0 {
                2.0
            } else {
                self.brush_radius_m + 2.0
            };
        }
        bx += 88.0;
        if bx + 132.0 <= strip.right() - pad
            && ui.button(
                PanelId::Viewport,
                "terr.scatter",
                Rect::new(bx, y, 132.0, 22.0),
                "Generate & Scatter",
                true,
            )
        {
            self.generate_ridge_and_scatter(host);
            scene_changed = true;
        }

        // Draw glowing segmented brush cursor ring over the open 3D viewport
        if let Some([hx, hy]) = self.hover_screen_xy {
            let r = (self.brush_radius_m * 7.5).clamp(14.0, 72.0);
            let segs = 16usize;
            for i in 0..segs {
                let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
                let px = hx + a.cos() * r - 2.0;
                let py = hy + a.sin() * r - 2.0;
                if bounds.contains(px, py) {
                    ui.draw.push_rect(
                        [px, py, 4.0, 4.0],
                        ui.palette.accent_amber,
                        [0.0; 4],
                        0.0,
                        2.0,
                    );
                }
            }
        }

        scene_changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrain_brush_raises_and_flattens_heightfield() {
        let mut tp = TerrainToolsPanel {
            brush: TerrainBrushMode::Raise,
            ..Default::default()
        };
        tp.stamp_brush(0.5, 0.5);
        let max_h = tp.heights.iter().copied().fold(0.0_f32, f32::max);
        assert!(max_h > 0.1, "raise brush must elevate heightfield, got {max_h}");
        tp.brush = TerrainBrushMode::Flatten;
        tp.stamp_brush(0.5, 0.5);
        let after = tp.heights.iter().copied().fold(0.0_f32, f32::max);
        assert!(after < max_h, "flatten brush must reduce peak height");
    }

    #[test]
    fn terrain_viewport_raycast_sculpts_and_scatters_at_hit_point() {
        let mut tp = TerrainToolsPanel {
            brush: TerrainBrushMode::Raise,
            ..Default::default()
        };
        let tmp = std::env::temp_dir().join(format!("aether_terr_test_{}", std::process::id()));
        let cfg = aether_host::AppConfig {
            width: 64,
            height: 64,
            backend: wgpu::Backends::PRIMARY,
            ray_traced_shadows: false,
            taa: false,
        };
        let mut host = HostCore::open_offline_with_paths(cfg, tmp.join("vault.json"), tmp.join("cache"))
            .expect("open offline host");
        let cam = Camera {
            eye: [0.0, 6.0, 10.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 200.0,
        };
        let vp = Rect::new(0.0, 0.0, 800.0, 600.0);
        let changed = tp.handle_viewport_sculpt(&mut host, &cam, [400.0, 320.0], vp, (800, 600), true);
        assert!(changed, "left-drag on viewport must sculpt terrain");
        assert!(tp.hover_world_xz.is_some());
        assert!(tp.strokes_applied >= 1);
        assert!(
            host.unified()
                .scene
                .entities
                .values()
                .any(|e| e.name.starts_with("SculptedTerrain_")),
            "sculpting must create visible SculptedTerrain entity"
        );

        tp.brush = TerrainBrushMode::ScatterFoliage;
        let painted = tp.handle_viewport_sculpt(&mut host, &cam, [420.0, 320.0], vp, (800, 600), true);
        assert!(painted);
        assert!(
            host.unified()
                .scene
                .entities
                .values()
                .any(|e| e.name.starts_with("FoliageBrush_"))
        );
    }
}
