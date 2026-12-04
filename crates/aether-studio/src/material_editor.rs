//! Visual Material Graph Node Editor panel for native `aether-studio`.
//!
//! Wires interactive node graph authoring directly to `aether_render::MaterialGraph`
//! (with live WGSL compilation & PBR swatch presets) and applies materials to selected entities.

use crate::ui::{PanelId, Rect, UiBuilder};
use aether_core::world_doc::EntityId;
use aether_host::HostCore;
use aether_render::{
    compile_material_graph, MaterialCompileTarget, MaterialEdge, MaterialGraph, MaterialNode,
    MaterialNodeKind, MaterialShadingModel,
};

#[derive(Clone, Copy, Debug)]
pub struct MaterialPresetSwatch {
    pub name: &'static str,
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
}

pub const MATERIAL_SWATCHES: [MaterialPresetSwatch; 6] = [
    MaterialPresetSwatch {
        name: "Gold",
        base_color: [0.98, 0.78, 0.30, 1.0],
        metallic: 0.95,
        roughness: 0.16,
        emissive: [0.0; 3],
    },
    MaterialPresetSwatch {
        name: "Chrome",
        base_color: [0.96, 0.97, 0.99, 1.0],
        metallic: 1.0,
        roughness: 0.04,
        emissive: [0.0; 3],
    },
    MaterialPresetSwatch {
        name: "WetSlate",
        base_color: [0.14, 0.16, 0.19, 1.0],
        metallic: 0.22,
        roughness: 0.12,
        emissive: [0.0; 3],
    },
    MaterialPresetSwatch {
        name: "CarPaint",
        base_color: [0.85, 0.08, 0.12, 1.0],
        metallic: 0.65,
        roughness: 0.14,
        emissive: [0.0; 3],
    },
    MaterialPresetSwatch {
        name: "Emissive",
        base_color: [1.0, 0.85, 0.55, 1.0],
        metallic: 0.05,
        roughness: 0.25,
        emissive: [4.5, 2.4, 0.8],
    },
    MaterialPresetSwatch {
        name: "Jade",
        base_color: [0.16, 0.68, 0.44, 1.0],
        metallic: 0.05,
        roughness: 0.20,
        emissive: [0.0; 3],
    },
];

pub struct MaterialEditorPanel {
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub selected_node: usize,
    pub last_wgsl_lines: usize,
    pub last_status: String,
}

impl Default for MaterialEditorPanel {
    fn default() -> Self {
        let mut this = Self {
            base_color: [0.98, 0.78, 0.30, 1.0],
            metallic: 0.92,
            roughness: 0.18,
            emissive: [0.0; 3],
            selected_node: 0,
            last_wgsl_lines: 0,
            last_status: "Ready".to_string(),
        };
        let _ = this.compile_graph();
        this
    }
}

impl MaterialEditorPanel {
    pub fn build_graph(&self) -> MaterialGraph {
        MaterialGraph {
            name: "StudioPbrMaster".to_string(),
            shading_model: MaterialShadingModel::StandardPbr,
            double_sided: false,
            alpha_blend: false,
            nodes: vec![
                MaterialNode {
                    id: 1,
                    kind: MaterialNodeKind::ConstVec3([
                        self.base_color[0],
                        self.base_color[1],
                        self.base_color[2],
                    ]),
                },
                MaterialNode {
                    id: 2,
                    kind: MaterialNodeKind::ConstFloat(self.metallic),
                },
                MaterialNode {
                    id: 3,
                    kind: MaterialNodeKind::ConstFloat(self.roughness),
                },
                MaterialNode {
                    id: 4,
                    kind: MaterialNodeKind::ConstVec3(self.emissive),
                },
                MaterialNode {
                    id: 5,
                    kind: MaterialNodeKind::MaterialOutput {
                        shading_model: MaterialShadingModel::StandardPbr,
                    },
                },
            ],
            edges: vec![
                MaterialEdge {
                    from_node: 1,
                    from_pin: "value".to_string(),
                    to_node: 5,
                    to_pin: "base_color".to_string(),
                },
                MaterialEdge {
                    from_node: 2,
                    from_pin: "value".to_string(),
                    to_node: 5,
                    to_pin: "metallic".to_string(),
                },
                MaterialEdge {
                    from_node: 3,
                    from_pin: "value".to_string(),
                    to_node: 5,
                    to_pin: "roughness".to_string(),
                },
                MaterialEdge {
                    from_node: 4,
                    from_pin: "value".to_string(),
                    to_node: 5,
                    to_pin: "emissive".to_string(),
                },
            ],
        }
    }

    pub fn compile_graph(&mut self) -> Result<usize, String> {
        let g = self.build_graph();
        match compile_material_graph(&g, &[MaterialCompileTarget::Wgsl]) {
            Ok(compiled) => {
                let lines = compiled.wgsl.lines().count();
                self.last_wgsl_lines = lines;
                self.last_status = format!("WGSL OK ({lines} lines)");
                Ok(lines)
            }
            Err(e) => {
                self.last_status = format!("Compile err: {e}");
                Err(e.to_string())
            }
        }
    }

    /// Render visual Material Graph Node Editor inside `bounds` (strictly clipped to `PanelId::Viewport`).
    pub fn render_panel(
        &mut self,
        ui: &mut UiBuilder,
        host: &mut HostCore,
        selected: Option<EntityId>,
        bounds: Rect,
    ) -> bool {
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
            &format!("Material Graph Node Editor  |  {}", self.last_status),
        );
        y += 24.0;

        // Swatch preset bar
        let mut sx = bounds.x + pad;
        for sw in MATERIAL_SWATCHES {
            let bw = 72.0;
            if sx + bw > bounds.right() - pad {
                break;
            }
            if ui.button(
                PanelId::Viewport,
                &format!("mat.swatch.{}", sw.name),
                Rect::new(sx, y, bw, 24.0),
                sw.name,
                false,
            ) {
                self.base_color = sw.base_color;
                self.metallic = sw.metallic;
                self.roughness = sw.roughness;
                self.emissive = sw.emissive;
                let _ = self.compile_graph();
            }
            sx += bw + 4.0;
        }
        y += 32.0;

        // Node graph visual canvas
        let canvas_h = (bounds.bottom() - y - 44.0).max(60.0);
        let canvas = Rect::new(bounds.x + pad, y, (bounds.w - 2.0 * pad).max(40.0), canvas_h);
        ui.draw.push_rect(
            [canvas.x, canvas.y, canvas.w, canvas.h],
            [0.065, 0.068, 0.075, 1.0],
            ui.palette.border,
            1.0,
            4.0,
        );

        let node_w = 152.0_f32.min(canvas.w * 0.40);
        let node_h = 34.0;
        let left_x = canvas.x + 14.0;
        let master_x = (canvas.x + canvas.w - node_w - 14.0).max(left_x + node_w + 16.0);
        let input_nodes = [
            ("BaseColor", self.base_color),
            ("Metallic", [self.metallic, self.metallic, self.metallic, 1.0]),
            ("Roughness", [self.roughness, self.roughness, self.roughness, 1.0]),
            ("Emissive", [self.emissive[0].min(1.0), self.emissive[1].min(1.0), self.emissive[2].min(1.0), 1.0]),
        ];
        for (idx, (label, swatch_col)) in input_nodes.iter().enumerate() {
            let ny = canvas.y + 12.0 + idx as f32 * (node_h + 10.0);
            if ny + node_h > canvas.bottom() - 4.0 {
                break;
            }
            let border = if self.selected_node == idx {
                ui.palette.accent_cyan
            } else {
                ui.palette.border
            };
            ui.draw.push_rect(
                [left_x, ny, node_w, node_h],
                ui.palette.bg_panel_alt,
                border,
                1.0,
                4.0,
            );
            ui.draw.push_rect(
                [left_x + 6.0, ny + 7.0, 20.0, 20.0],
                *swatch_col,
                ui.palette.border,
                1.0,
                3.0,
            );
            ui.label(left_x + 32.0, ny + 9.0, ui.palette.text_primary, label);
            // Connection wire to PbrMaster
            let wire_w = (master_x - (left_x + node_w)).max(0.0);
            if wire_w > 2.0 {
                ui.draw.push_rect(
                    [left_x + node_w, ny + node_h * 0.5 - 1.0, wire_w, 2.0],
                    ui.palette.accent_cyan,
                    [0.0; 4],
                    0.0,
                    0.0,
                );
            }
        }
        // PbrMaster node + live material preview swatch
        let master_h = (4.0 * (node_h + 10.0) - 10.0).min(canvas.h - 24.0).max(48.0);
        if master_x + node_w <= canvas.right() - 4.0 {
            ui.draw.push_rect(
                [master_x, canvas.y + 12.0, node_w, master_h],
                ui.palette.bg_panel,
                ui.palette.accent_cyan,
                1.5,
                6.0,
            );
            ui.label(
                master_x + 10.0,
                canvas.y + 20.0,
                ui.palette.text_primary,
                "PBR Master",
            );
            ui.label(
                master_x + 10.0,
                canvas.y + 42.0,
                ui.palette.text_muted,
                &format!("M:{:.2} R:{:.2}", self.metallic, self.roughness),
            );
            if master_h >= 100.0 {
                ui.draw.push_rect(
                    [master_x + 14.0, canvas.y + 66.0, (node_w - 28.0).max(20.0), 32.0],
                    self.base_color,
                    ui.palette.border,
                    1.0,
                    14.0,
                );
            }
        }

        // Bottom action bar
        let ay = bounds.bottom() - 34.0;
        let mut ax = bounds.x + pad;
        if ui.button(
            PanelId::Viewport,
            "mat.compile",
            Rect::new(ax, ay, 110.0, 24.0),
            "Compile WGSL",
            false,
        ) {
            let _ = self.compile_graph();
        }
        ax += 116.0;
        if ax + 132.0 <= bounds.right() - pad
            && ui.button(
                PanelId::Viewport,
                "mat.apply",
                Rect::new(ax, ay, 132.0, 24.0),
                "Apply to Selected",
                true,
            )
        {
            if let Some(eid) = selected {
                let mat_id = host.unified_mut().scene.alloc_material("GraphMaterial");
                if let Some(m) = host.unified_mut().scene.materials.get_mut(&mat_id) {
                    m.base_color = self.base_color;
                    m.metallic = self.metallic;
                    m.roughness = self.roughness;
                    m.emissive = self.emissive;
                }
                if let Some(ent) = host.unified_mut().scene.get_mut(eid) {
                    ent.material = Some(mat_id);
                    scene_changed = true;
                }
                self.last_status = format!("Applied to entity #{}", eid.0);
            } else {
                self.last_status = "Select an entity first".to_string();
            }
        }

        scene_changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_editor_compiles_wgsl_cleanly() {
        let mut ed = MaterialEditorPanel::default();
        let lines = ed.compile_graph().expect("compile PBR master WGSL");
        assert!(lines > 5, "expected non-empty WGSL output, got {lines}");
    }
}
