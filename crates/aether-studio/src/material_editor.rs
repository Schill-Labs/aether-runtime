//! Visual Material Graph Node Editor panel for native `aether-studio`.
//!
//! Supports mouse-draggable nodes, interactive Bezier pin wiring/unwiring,
//! live draggable PBR sliders, an analytical shaded preview sphere, and real
//! Naga WGSL compilation via `aether_render::compile_material_graph`.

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
    pub node_positions: [[f32; 2]; 5],
    pub pin_connected: [bool; 4],
    pub dragging_node: Option<(usize, [f32; 2])>,
    pub dragging_wire_from: Option<usize>,
    pub active_slider: Option<usize>,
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
            node_positions: [
                [14.0, 12.0],
                [14.0, 56.0],
                [14.0, 100.0],
                [14.0, 144.0],
                [260.0, 12.0],
            ],
            pin_connected: [true; 4],
            dragging_node: None,
            dragging_wire_from: None,
            active_slider: None,
            last_wgsl_lines: 0,
            last_status: "Ready".to_string(),
        };
        let _ = this.compile_graph();
        this
    }
}

fn draw_bezier_wire(ui: &mut UiBuilder, p0: [f32; 2], p1: [f32; 2], color: [f32; 4]) {
    let dx = ((p1[0] - p0[0]).abs() * 0.45).max(28.0);
    let c1 = [p0[0] + dx, p0[1]];
    let c2 = [p1[0] - dx, p1[1]];
    let steps = 10usize;
    let mut prev = p0;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let x = u * u * u * p0[0]
            + 3.0 * u * u * t * c1[0]
            + 3.0 * u * t * t * c2[0]
            + t * t * t * p1[0];
        let y = u * u * u * p0[1]
            + 3.0 * u * u * t * c1[1]
            + 3.0 * u * t * t * c2[1]
            + t * t * t * p1[1];
        let min_x = prev[0].min(x);
        let min_y = prev[1].min(y);
        let seg_w = (x - prev[0]).abs().max(2.2);
        let seg_h = (y - prev[1]).abs().max(2.2);
        ui.draw
            .push_rect([min_x, min_y, seg_w, seg_h], color, [0.0; 4], 0.0, 1.0);
        prev = [x, y];
    }
}

fn draw_preview_sphere(
    ui: &mut UiBuilder,
    origin: [f32; 2],
    size: f32,
    base_color: [f32; 4],
    metallic: f32,
    roughness: f32,
    emissive: [f32; 3],
) {
    let grid = 12usize;
    let cell = size / grid as f32;
    let light_dir = glam::Vec3::new(0.45, 0.65, 0.61).normalize();
    let view_dir = glam::Vec3::Z;
    let half_v = (light_dir + view_dir).normalize();
    let spec_pow = (2.0 / (roughness.clamp(0.04, 1.0).powi(2))) - 2.0;

    for gy in 0..grid {
        for gx in 0..grid {
            let nx = ((gx as f32 + 0.5) / grid as f32) * 2.0 - 1.0;
            let ny = 1.0 - ((gy as f32 + 0.5) / grid as f32) * 2.0;
            let r2 = nx * nx + ny * ny;
            if r2 > 1.0 {
                continue;
            }
            let nz = (1.0 - r2).sqrt();
            let n = glam::Vec3::new(nx, ny, nz);
            let ndotl = n.dot(light_dir).max(0.0);
            let ndoth = n.dot(half_v).max(0.0);
            let fresnel = (1.0 - n.dot(view_dir).max(0.0)).powi(4);
            let spec = ndoth.powf(spec_pow.clamp(4.0, 256.0)) * (0.25 + 0.75 * (1.0 - roughness));
            let diff_k = (1.0 - metallic) * (0.18 + 0.82 * ndotl);
            let r = (base_color[0] * (diff_k + metallic * (0.25 + 0.75 * ndotl))
                + spec * (1.0 - metallic + metallic * base_color[0])
                + fresnel * 0.22
                + emissive[0] * 0.25)
                .clamp(0.0, 1.0);
            let g = (base_color[1] * (diff_k + metallic * (0.25 + 0.75 * ndotl))
                + spec * (1.0 - metallic + metallic * base_color[1])
                + fresnel * 0.22
                + emissive[1] * 0.25)
                .clamp(0.0, 1.0);
            let b = (base_color[2] * (diff_k + metallic * (0.25 + 0.75 * ndotl))
                + spec * (1.0 - metallic + metallic * base_color[2])
                + fresnel * 0.22
                + emissive[2] * 0.25)
                .clamp(0.0, 1.0);
            ui.draw.push_rect(
                [
                    origin[0] + gx as f32 * cell,
                    origin[1] + gy as f32 * cell,
                    cell + 0.5,
                    cell + 0.5,
                ],
                [r, g, b, 1.0],
                [0.0; 4],
                0.0,
                0.0,
            );
        }
    }
}

impl MaterialEditorPanel {
    pub fn build_graph(&self) -> MaterialGraph {
        let pin_names = ["base_color", "metallic", "roughness", "emissive"];
        let mut edges = Vec::new();
        for (idx, pin) in pin_names.iter().enumerate() {
            if self.pin_connected[idx] {
                edges.push(MaterialEdge {
                    from_node: (idx + 1) as u32,
                    from_pin: "value".to_string(),
                    to_node: 5,
                    to_pin: (*pin).to_string(),
                });
            }
        }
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
            edges,
        }
    }

    pub fn compile_graph(&mut self) -> Result<usize, String> {
        let g = self.build_graph();
        match compile_material_graph(&g, &[MaterialCompileTarget::Wgsl]) {
            Ok(compiled) => {
                let lines = compiled.wgsl.lines().count();
                self.last_wgsl_lines = lines;
                self.last_status = format!(
                    "WGSL OK ({lines} lines, {} wires)",
                    self.pin_connected.iter().filter(|&&c| c).count()
                );
                Ok(lines)
            }
            Err(e) => {
                self.last_status = format!("Compile err: {e}");
                Err(e.to_string())
            }
        }
    }

    fn apply_to_entity(&mut self, host: &mut HostCore, selected: Option<EntityId>) -> bool {
        let Some(eid) = selected else {
            self.last_status = "Select an entity first".to_string();
            return false;
        };
        let args = serde_json::json!({
            "name": "GraphMaterial",
            "base_color": self.base_color,
            "metallic": self.metallic,
            "roughness": self.roughness,
            "emissive": self.emissive,
            "assign": [eid.0],
        });
        match host.user_editor_command("material_create", args) {
            Ok(_) => {
                self.last_status = format!("Applied to entity #{}", eid.0);
                true
            }
            Err(e) => {
                self.last_status = format!("Not applied: {e}");
                false
            }
        }
    }

    /// Render interactive Material Graph Node Editor inside `bounds` (clipped to `PanelId::Viewport`).
    pub fn render_panel(
        &mut self,
        ui: &mut UiBuilder,
        host: &mut HostCore,
        selected: Option<EntityId>,
        bounds: Rect,
    ) -> bool {
        let mut scene_changed = false;
        let mx = ui.input.mouse_x;
        let my = ui.input.mouse_y;
        let left_down = ui.input.left_down;
        let left_clicked = ui.input.left_clicked;
        let left_released = ui.input.left_released;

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
                if selected.is_some() {
                    scene_changed |= self.apply_to_entity(host, selected);
                }
            }
            sx += bw + 4.0;
        }
        y += 32.0;

        // Node graph visual canvas
        let slider_band_h = 34.0;
        let canvas_h = (bounds.bottom() - y - 44.0 - slider_band_h).max(60.0);
        let canvas = Rect::new(bounds.x + pad, y, (bounds.w - 2.0 * pad).max(40.0), canvas_h);
        ui.draw.push_rect(
            [canvas.x, canvas.y, canvas.w, canvas.h],
            [0.065, 0.068, 0.075, 1.0],
            ui.palette.border,
            1.0,
            4.0,
        );

        let node_w = 152.0_f32.min(canvas.w * 0.38);
        let node_h = 34.0_f32;
        let master_h = (4.0_f32 * (node_h + 10.0) - 10.0).min(canvas.h - 24.0).max(52.0);
        let max_rel_x = (canvas.w - node_w - 8.0).max(8.0);
        let max_rel_y = (canvas.h - node_h - 8.0).max(8.0);
        self.node_positions[4][0] = self.node_positions[4][0].clamp(8.0, max_rel_x);
        self.node_positions[4][1] = self.node_positions[4][1].clamp(8.0, (canvas.h - master_h - 8.0).max(8.0));

        // Update active node drag
        if let Some((idx, grab_off)) = self.dragging_node {
            if left_down {
                let mh = if idx == 4 { master_h } else { node_h };
                self.node_positions[idx][0] = (mx - canvas.x - grab_off[0]).clamp(4.0, max_rel_x);
                self.node_positions[idx][1] =
                    (my - canvas.y - grab_off[1]).clamp(4.0, (canvas.h - mh - 4.0).max(4.0));
            } else {
                self.dragging_node = None;
            }
        }

        let master_x = canvas.x + self.node_positions[4][0];
        let master_y = canvas.y + self.node_positions[4][1];

        let input_nodes = [
            ("BaseColor", self.base_color),
            ("Metallic", [self.metallic, self.metallic, self.metallic, 1.0]),
            ("Roughness", [self.roughness, self.roughness, self.roughness, 1.0]),
            (
                "Emissive",
                [
                    self.emissive[0].min(1.0),
                    self.emissive[1].min(1.0),
                    self.emissive[2].min(1.0),
                    1.0,
                ],
            ),
        ];

        for (idx, (label, swatch_col)) in input_nodes.iter().enumerate() {
            self.node_positions[idx][0] = self.node_positions[idx][0].clamp(4.0, max_rel_x);
            self.node_positions[idx][1] = self.node_positions[idx][1].clamp(4.0, max_rel_y);
            let nx = canvas.x + self.node_positions[idx][0];
            let ny = canvas.y + self.node_positions[idx][1];
            let node_rect = Rect::new(nx, ny, node_w, node_h);
            let out_pin = Rect::new(nx + node_w - 6.0, ny + node_h * 0.5 - 6.0, 12.0, 12.0);
            let in_pin_y = master_y + 16.0 + idx as f32 * ((master_h - 24.0) / 4.0).max(12.0);
            let in_pin = Rect::new(master_x - 6.0, in_pin_y - 6.0, 12.0, 12.0);

            if left_clicked && out_pin.contains(mx, my) {
                self.dragging_wire_from = Some(idx);
                self.selected_node = idx;
            } else if left_clicked && in_pin.contains(mx, my) && self.dragging_wire_from.is_none() {
                self.pin_connected[idx] = !self.pin_connected[idx];
                let _ = self.compile_graph();
            } else if left_clicked
                && node_rect.contains(mx, my)
                && self.dragging_node.is_none()
                && self.dragging_wire_from.is_none()
            {
                self.selected_node = idx;
                self.dragging_node = Some((idx, [mx - nx, my - ny]));
            }

            if self.dragging_wire_from == Some(idx) && left_released {
                if in_pin.contains(mx, my) || Rect::new(master_x, master_y, node_w, master_h).contains(mx, my) {
                    self.pin_connected[idx] = true;
                    let _ = self.compile_graph();
                }
                self.dragging_wire_from = None;
            }

            let border = if self.selected_node == idx {
                ui.palette.accent_cyan
            } else {
                ui.palette.border
            };
            ui.draw.push_rect(
                [nx, ny, node_w, node_h],
                ui.palette.bg_panel_alt,
                border,
                1.0,
                4.0,
            );
            ui.draw.push_rect(
                [nx + 6.0, ny + 7.0, 20.0, 20.0],
                *swatch_col,
                ui.palette.border,
                1.0,
                3.0,
            );
            ui.label(nx + 32.0, ny + 9.0, ui.palette.text_primary, label);
            // Output pin dot
            ui.draw.push_rect(
                [out_pin.x + 2.0, out_pin.y + 2.0, 8.0, 8.0],
                if self.pin_connected[idx] {
                    ui.palette.accent_cyan
                } else {
                    ui.palette.accent_amber
                },
                ui.palette.text_primary,
                1.0,
                4.0,
            );
            // Connected Bezier wire
            if self.pin_connected[idx] {
                draw_bezier_wire(
                    ui,
                    [nx + node_w, ny + node_h * 0.5],
                    [master_x, in_pin_y],
                    ui.palette.accent_cyan,
                );
            }
        }

        // Live wire drag preview
        if let Some(src_idx) = self.dragging_wire_from {
            if left_down {
                let p0 = [
                    canvas.x + self.node_positions[src_idx][0] + node_w,
                    canvas.y + self.node_positions[src_idx][1] + node_h * 0.5,
                ];
                draw_bezier_wire(ui, p0, [mx, my], ui.palette.accent_amber);
            } else {
                self.dragging_wire_from = None;
            }
        }

        // PBR Master node (draggable + shaded preview sphere)
        let master_rect = Rect::new(master_x, master_y, node_w, master_h);
        if left_clicked
            && master_rect.contains(mx, my)
            && self.dragging_node.is_none()
            && self.dragging_wire_from.is_none()
        {
            self.selected_node = 4;
            self.dragging_node = Some((4, [mx - master_x, my - master_y]));
        }
        ui.draw.push_rect(
            [master_x, master_y, node_w, master_h],
            ui.palette.bg_panel,
            ui.palette.accent_cyan,
            1.5,
            6.0,
        );
        ui.label(
            master_x + 10.0,
            master_y + 8.0,
            ui.palette.text_primary,
            "PBR Master",
        );
        ui.label(
            master_x + 10.0,
            master_y + 28.0,
            ui.palette.text_muted,
            &format!("M:{:.2} R:{:.2}", self.metallic, self.roughness),
        );
        for idx in 0..4 {
            let in_pin_y = master_y + 16.0 + idx as f32 * ((master_h - 24.0) / 4.0).max(12.0);
            ui.draw.push_rect(
                [master_x - 4.0, in_pin_y - 4.0, 8.0, 8.0],
                if self.pin_connected[idx] {
                    ui.palette.accent_cyan
                } else {
                    ui.palette.bg_button
                },
                ui.palette.text_primary,
                1.0,
                4.0,
            );
        }
        if master_h >= 104.0 && node_w >= 88.0 {
            draw_preview_sphere(
                ui,
                [master_x + (node_w - 52.0) * 0.5, master_y + 52.0],
                52.0,
                self.base_color,
                self.metallic,
                self.roughness,
                self.emissive,
            );
        }

        // Interactive draggable PBR sliders (Metallic, Roughness, Base R/G/B)
        let slider_y = canvas.bottom() + 6.0;
        let slider_specs = [
            ("Met", self.metallic),
            ("Rgh", self.roughness),
            ("R", self.base_color[0]),
            ("G", self.base_color[1]),
            ("B", self.base_color[2]),
        ];
        let sw_total = ((bounds.w - 2.0 * pad) / slider_specs.len() as f32).max(52.0);
        for (idx, (name, val)) in slider_specs.iter().enumerate() {
            let sr = Rect::new(bounds.x + pad + idx as f32 * sw_total, slider_y, sw_total - 6.0, 22.0);
            if sr.right() > bounds.right() - pad {
                break;
            }
            if left_clicked && sr.contains(mx, my) {
                self.active_slider = Some(idx);
            }
            if self.active_slider == Some(idx) {
                if left_down {
                    let next = ((mx - sr.x) / sr.w.max(1.0)).clamp(0.0, 1.0);
                    match idx {
                        0 => self.metallic = next,
                        1 => self.roughness = next.max(0.02),
                        2 => self.base_color[0] = next,
                        3 => self.base_color[1] = next,
                        4 => self.base_color[2] = next,
                        _ => {}
                    }
                    let _ = self.compile_graph();
                    if selected.is_some() {
                        scene_changed |= self.apply_to_entity(host, selected);
                    }
                } else {
                    self.active_slider = None;
                }
            }
            ui.draw.push_rect(
                [sr.x, sr.y, sr.w, sr.h],
                ui.palette.bg_button,
                ui.palette.border,
                1.0,
                3.0,
            );
            ui.draw.push_rect(
                [sr.x + 1.0, sr.y + 1.0, (sr.w - 2.0) * val.clamp(0.0, 1.0), sr.h - 2.0],
                ui.palette.accent_cyan,
                [0.0; 4],
                0.0,
                2.0,
            );
            ui.label(
                sr.x + 4.0,
                sr.y + 3.0,
                ui.palette.text_primary,
                &format!("{name}:{val:.2}"),
            );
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
            scene_changed |= self.apply_to_entity(host, selected);
        }

        scene_changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::UiInputState;

    #[test]
    fn material_editor_compiles_wgsl_cleanly() {
        let mut ed = MaterialEditorPanel::default();
        let lines = ed.compile_graph().expect("compile PBR master WGSL");
        assert!(lines > 5, "expected non-empty WGSL output, got {lines}");
    }

    #[test]
    fn material_editor_drags_nodes_rewires_pins_and_recompiles() {
        let mut ed = MaterialEditorPanel::default();
        let tmp = std::env::temp_dir().join(format!("aether_mat_test_{}", std::process::id()));
        let cfg = aether_host::AppConfig {
            width: 64,
            height: 64,
            backend: wgpu::Backends::PRIMARY,
            ray_traced_shadows: false,
            taa: false,
        };
        let mut host = HostCore::open_offline_with_paths(cfg, tmp.join("vault.json"), tmp.join("cache"))
            .expect("open offline host");
        let mut ui = UiBuilder::new(1.0);
        let bounds = Rect::new(0.0, 0.0, 640.0, 360.0);

        // Canvas starts at x=10, y=66; node 0 is at relative (14, 12) => abs (24, 78)
        let start_pos = ed.node_positions[0];
        ui.begin_frame(UiInputState {
            mouse_x: 40.0,
            mouse_y: 88.0,
            left_down: true,
            left_clicked: true,
            ..Default::default()
        });
        ed.render_panel(&mut ui, &mut host, None, bounds);
        assert!(ed.dragging_node.is_some(), "clicking node 0 must start drag");

        ui.begin_frame(UiInputState {
            mouse_x: 95.0,
            mouse_y: 118.0,
            left_down: true,
            ..Default::default()
        });
        ed.render_panel(&mut ui, &mut host, None, bounds);
        assert!(
            ed.node_positions[0][0] > start_pos[0] + 20.0,
            "dragging node must move canvas position"
        );

        // Disconnect pin 3 (Emissive) and verify compiled graph reflects 3 wires
        ed.dragging_node = None;
        ed.pin_connected[3] = false;
        let g = ed.build_graph();
        assert_eq!(g.edges.len(), 3);
        let lines = ed.compile_graph().expect("recompile after pin disconnect");
        assert!(lines > 5);
    }
}
