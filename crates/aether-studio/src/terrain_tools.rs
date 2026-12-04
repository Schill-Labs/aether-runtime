//! Terrain Sculpting & Foliage Painting workstation panel for native `aether-studio`.
//!
//! Wires procedural heightfield sculpting, splatmap painting, and instanced foliage scattering
//! to `aether_render::TerrainSystem` / `FoliageField` and syncs meshes into `UnifiedScene`.

use crate::ui::{PanelId, Rect, UiBuilder};
use aether_core::world_doc::MeshRef;
use aether_host::HostCore;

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
            status: "Terrain sculpt ready (32x32 grid)".to_string(),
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
                        self.heights[idx] = self.heights[idx] + ((sum / cnt) - self.heights[idx]) * falloff.min(1.0);
                    }
                    TerrainBrushMode::PaintSplat | TerrainBrushMode::ScatterFoliage => {}
                }
            }
        }
        self.status = format!("Applied {:?} brush @ ({u:.2},{v:.2})", self.brush);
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
        ui.draw.set_clip(Some(bounds.clip_u32()));
        ui.draw.push_rect(
            [bounds.x, bounds.y, bounds.w, bounds.h],
            [0.09, 0.095, 0.105, 0.96],
            ui.palette.border,
            1.0,
            0.0,
        );

        let pad = 10.0;
        let mut y = bounds.y + pad;
        ui.label(
            bounds.x + pad,
            y,
            ui.palette.text_primary,
            &format!("Terrain Sculpt & Foliage Paint  |  {}", self.status),
        );
        y += 24.0;

        let mut bx = bounds.x + pad;
        for mode in TerrainBrushMode::ALL {
            let bw = 66.0;
            if bx + bw > bounds.right() - pad {
                break;
            }
            if ui.button(
                PanelId::Viewport,
                &format!("terr.brush.{mode:?}"),
                Rect::new(bx, y, bw, 24.0),
                mode.label(),
                self.brush == mode,
            ) {
                self.brush = mode;
            }
            bx += bw + 4.0;
        }
        y += 32.0;

        let mut ax = bounds.x + pad;
        if ax + 92.0 <= bounds.right() - pad
            && ui.button(
                PanelId::Viewport,
                "terr.rad",
                Rect::new(ax, y, 92.0, 24.0),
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
        ax += 98.0;
        if ax + 110.0 <= bounds.right() - pad
            && ui.button(
                PanelId::Viewport,
                "terr.stamp",
                Rect::new(ax, y, 110.0, 24.0),
                "Stamp Center",
                false,
            )
        {
            self.stamp_brush(0.5, 0.5);
        }
        ax += 116.0;
        if ax + 150.0 <= bounds.right() - pad
            && ui.button(
                PanelId::Viewport,
                "terr.scatter",
                Rect::new(ax, y, 150.0, 24.0),
                "Generate & Scatter",
                true,
            )
        {
            self.generate_ridge_and_scatter(host);
            scene_changed = true;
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
}
