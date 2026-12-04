use crate::outliner::OutlinerState;
use crate::ui::{PanelId, Rect, UiBuilder};
use aether_core::world_doc::{
    EntityId, LightDef, MaterialGraphDef, MaterialShaderModel, Transform,
};
use aether_host::HostCore;
use glam::{EulerRot, Quat};

/// Live component Inspector syncing Transform, MaterialGraphDef, LightDef, and multi-edit batches
/// atomically through `HostCore` transactions (`begin_tx` / `commit_tx`).
#[derive(Clone, Debug, Default)]
pub struct InspectorState {
    pub active_tx: Option<u64>,
}

impl InspectorState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_entity_translation(
        &mut self,
        host: &mut HostCore,
        id: EntityId,
        translation: [f32; 3],
    ) -> Result<(), String> {
        let tx = host.begin_tx("inspector_translate")?;
        let Some(ent) = host.unified_mut().scene.get_mut(id) else {
            let _ = host.rollback_tx(tx);
            return Err(format!("entity {} not found", id.0));
        };
        ent.transform.translation = translation;
        host.unified_mut().scene.propagate_transforms();
        host.commit_tx(tx)?;
        Ok(())
    }

    pub fn set_entity_euler_deg(
        &mut self,
        host: &mut HostCore,
        id: EntityId,
        euler_deg: [f32; 3],
    ) -> Result<(), String> {
        let tx = host.begin_tx("inspector_rotate")?;
        let q = euler_deg_to_quat(euler_deg);
        let Some(ent) = host.unified_mut().scene.get_mut(id) else {
            let _ = host.rollback_tx(tx);
            return Err(format!("entity {} not found", id.0));
        };
        ent.transform.rotation = q;
        host.unified_mut().scene.propagate_transforms();
        host.commit_tx(tx)?;
        Ok(())
    }

    pub fn set_entity_scale(
        &mut self,
        host: &mut HostCore,
        id: EntityId,
        scale: [f32; 3],
    ) -> Result<(), String> {
        let tx = host.begin_tx("inspector_scale")?;
        let Some(ent) = host.unified_mut().scene.get_mut(id) else {
            let _ = host.rollback_tx(tx);
            return Err(format!("entity {} not found", id.0));
        };
        ent.transform.scale = [
            scale[0].max(0.01),
            scale[1].max(0.01),
            scale[2].max(0.01),
        ];
        host.unified_mut().scene.propagate_transforms();
        host.commit_tx(tx)?;
        Ok(())
    }

    pub fn set_entity_transform(
        &mut self,
        host: &mut HostCore,
        id: EntityId,
        transform: Transform,
    ) -> Result<(), String> {
        let tx = host.begin_tx("inspector_transform")?;
        let Some(ent) = host.unified_mut().scene.get_mut(id) else {
            let _ = host.rollback_tx(tx);
            return Err(format!("entity {} not found", id.0));
        };
        ent.transform = transform;
        host.unified_mut().scene.propagate_transforms();
        host.commit_tx(tx)?;
        Ok(())
    }

    pub fn edit_entity_material(
        &mut self,
        host: &mut HostCore,
        id: EntityId,
        mut edit: impl FnMut(&mut MaterialGraphDef),
    ) -> Result<(), String> {
        let tx = host.begin_tx("inspector_material")?;
        let mat_id = match host.unified().scene.get(id).and_then(|e| e.material) {
            Some(mid) if host.unified().scene.materials.contains_key(&mid) => mid,
            _ => {
                let name = host
                    .unified()
                    .scene
                    .get(id)
                    .map(|e| format!("{}_Mat", e.name))
                    .unwrap_or_else(|| "Material".to_string());
                let mid = host.unified_mut().scene.alloc_material(name);
                if let Some(ent) = host.unified_mut().scene.get_mut(id) {
                    ent.material = Some(mid);
                } else {
                    let _ = host.rollback_tx(tx);
                    return Err(format!("entity {} not found", id.0));
                }
                mid
            }
        };
        if let Some(mat) = host.unified_mut().scene.materials.get_mut(&mat_id) {
            edit(mat);
        }
        host.unified_mut().scene.mark_dirty(id);
        host.commit_tx(tx)?;
        Ok(())
    }

    pub fn edit_entity_light(
        &mut self,
        host: &mut HostCore,
        id: EntityId,
        mut edit: impl FnMut(&mut LightDef),
    ) -> Result<(), String> {
        let tx = host.begin_tx("inspector_light")?;
        {
            let Some(ent) = host.unified_mut().scene.get_mut(id) else {
                let _ = host.rollback_tx(tx);
                return Err(format!("entity {} not found", id.0));
            };
            let light = ent.light.get_or_insert_with(LightDef::default);
            edit(light);
        }
        host.unified_mut().scene.propagate_transforms();
        host.commit_tx(tx)?;
        Ok(())
    }

    /// Apply a single atomic batch transform delta across multiple selected entities.
    pub fn apply_batch_translation_delta(
        &mut self,
        host: &mut HostCore,
        ids: &[EntityId],
        delta: [f32; 3],
    ) -> Result<usize, String> {
        if ids.is_empty() {
            return Ok(0);
        }
        let tx = host.begin_tx("inspector_batch_translate")?;
        let mut count = 0usize;
        for &id in ids {
            if let Some(ent) = host.unified_mut().scene.get_mut(id) {
                ent.transform.translation[0] += delta[0];
                ent.transform.translation[1] += delta[1];
                ent.transform.translation[2] += delta[2];
                count += 1;
            }
        }
        host.unified_mut().scene.propagate_transforms();
        host.commit_tx(tx)?;
        Ok(count)
    }

    /// Apply a single atomic batch material update across multiple selected entities.
    pub fn apply_batch_material_with(
        &mut self,
        host: &mut HostCore,
        ids: &[EntityId],
        mut edit: impl FnMut(&mut MaterialGraphDef),
    ) -> Result<usize, String> {
        if ids.is_empty() {
            return Ok(0);
        }
        let tx = host.begin_tx("inspector_batch_material")?;
        let mut count = 0usize;
        for &id in ids {
            let mid = match host.unified().scene.get(id).and_then(|e| e.material) {
                Some(m) if host.unified().scene.materials.contains_key(&m) => m,
                _ => {
                    let m = host
                        .unified_mut()
                        .scene
                        .alloc_material(format!("BatchMat_{}", id.0));
                    if let Some(ent) = host.unified_mut().scene.get_mut(id) {
                        ent.material = Some(m);
                    } else {
                        continue;
                    }
                    m
                }
            };
            if let Some(mat) = host.unified_mut().scene.materials.get_mut(&mid) {
                edit(mat);
            }
            host.unified_mut().scene.mark_dirty(id);
            count += 1;
        }
        host.commit_tx(tx)?;
        Ok(count)
    }

    /// Apply a single atomic batch material update across multiple selected entities.
    pub fn apply_batch_material_edit(
        &mut self,
        host: &mut HostCore,
        ids: &[EntityId],
        base_color: [f32; 4],
        metallic: f32,
        roughness: f32,
    ) -> Result<usize, String> {
        let m_clamped = metallic.clamp(0.0, 1.0);
        let r_clamped = roughness.clamp(0.02, 1.0);
        self.apply_batch_material_with(host, ids, |mat| {
            mat.base_color = base_color;
            mat.metallic = m_clamped;
            mat.roughness = r_clamped;
        })
    }

    pub fn render_panel(
        &mut self,
        ui: &mut UiBuilder,
        host: &mut HostCore,
        outliner: &mut OutlinerState,
        bounds: Rect,
    ) {
        self.render_panel_with_lock(ui, host, outliner, bounds, false);
    }

    pub fn render_panel_with_lock(
        &mut self,
        ui: &mut UiBuilder,
        host: &mut HostCore,
        outliner: &mut OutlinerState,
        bounds: Rect,
        read_only: bool,
    ) {
        let content = ui.panel_frame(PanelId::Inspector, bounds, Some("Inspector"));
        if !content.is_non_empty() {
            return;
        }
        let mut y = content.y;

        let Some(sel_id) = outliner.primary_selection else {
            if y + 14.0 <= content.bottom() {
                ui.label(content.x + 4.0, y, ui.palette.text_muted, "No entity selected");
            }
            return;
        };
        let Some(ent_snapshot) = host.unified().scene.get(sel_id).cloned() else {
            if y + 14.0 <= content.bottom() {
                ui.label(content.x + 4.0, y, ui.palette.text_muted, "Selection missing");
            }
            return;
        };

        let header = if outliner.selection.len() > 1 {
            format!(
                "{} (+{} multi)",
                ent_snapshot.name,
                outliner.selection.len() - 1
            )
        } else {
            format!("{} (#{})", ent_snapshot.name, sel_id.0)
        };
        if y + 16.0 <= content.bottom() {
            ui.label(content.x + 4.0, y, ui.palette.accent_cyan, &header);
        }
        y += 20.0;

        // Transform XYZ steppers
        let t = ent_snapshot.transform.translation;
        if y + 16.0 <= content.bottom() {
            ui.label(
                content.x + 4.0,
                y,
                ui.palette.text_primary,
                &format!("Pos: {:.2}, {:.2}, {:.2}", t[0], t[1], t[2]),
            );
        }
        y += 18.0;

        let group_gap = if content.w < 140.0 { 2.0 } else { 4.0 };
        let inner_gap = if content.w < 140.0 { 1.0 } else { 2.0 };
        let step_w = (content.w - group_gap * 2.0) / 3.0;
        let half = (step_w - inner_gap) * 0.5;
        if y + 20.0 <= content.bottom() && half >= 6.0 {
            for (axis, axis_name) in [(0usize, "X"), (1, "Y"), (2, "Z")] {
                let row_x = content.x + axis as f32 * (step_w + group_gap);
                if ui.button(
                    PanelId::Inspector,
                    &format!("insp.pos_{axis_name}_dec"),
                    Rect::new(row_x, y, half, 20.0),
                    &format!("-{axis_name}"),
                    false,
                ) && !read_only
                {
                    if outliner.selection.len() > 1 {
                        let mut d = [0.0; 3];
                        d[axis] = -0.25;
                        let _ = self.apply_batch_translation_delta(host, &outliner.selection, d);
                    } else {
                        let mut nt = t;
                        nt[axis] -= 0.25;
                        let _ = self.set_entity_translation(host, sel_id, nt);
                    }
                }
                if ui.button(
                    PanelId::Inspector,
                    &format!("insp.pos_{axis_name}_inc"),
                    Rect::new(row_x + half + inner_gap, y, half, 20.0),
                    &format!("+{axis_name}"),
                    false,
                ) && !read_only
                {
                    if outliner.selection.len() > 1 {
                        let mut d = [0.0; 3];
                        d[axis] = 0.25;
                        let _ = self.apply_batch_translation_delta(host, &outliner.selection, d);
                    } else {
                        let mut nt = t;
                        nt[axis] += 0.25;
                        let _ = self.set_entity_translation(host, sel_id, nt);
                    }
                }
            }
        }
        y += 26.0;

        // Material section
        if let Some(mid) = ent_snapshot.material {
            if let Some(mat) = host.unified().scene.materials.get(&mid).cloned() {
                if y + 16.0 <= content.bottom() {
                    ui.label(
                        content.x + 4.0,
                        y,
                        ui.palette.text_primary,
                        &format!("Mat: {} ({:?})", mat.name, mat.shader_model),
                    );
                }
                y += 18.0;
                if y + 16.0 <= content.bottom() {
                    ui.label(
                        content.x + 4.0,
                        y,
                        ui.palette.text_muted,
                        &format!("Metal {:.2}  Rough {:.2}", mat.metallic, mat.roughness),
                    );
                }
                y += 18.0;

                let gap = if content.w < 140.0 { 2.0 } else { 6.0 };
                let bw = (content.w - gap) * 0.5;
                if y + 22.0 <= content.bottom() && bw >= 8.0 {
                    if ui.button(
                        PanelId::Inspector,
                        "insp.mat.metal_toggle",
                        Rect::new(content.x, y, bw, 22.0),
                        "Toggle Metal",
                        mat.metallic > 0.5,
                    ) && !read_only
                    {
                        let target_m = if mat.metallic > 0.5 { 0.0 } else { 1.0 };
                        if outliner.selection.len() > 1 {
                            let _ = self.apply_batch_material_with(
                                host,
                                &outliner.selection,
                                |m| {
                                    m.metallic = target_m;
                                },
                            );
                        } else {
                            let _ = self.edit_entity_material(host, sel_id, |m| {
                                m.metallic = target_m;
                            });
                        }
                    }
                    if ui.button(
                        PanelId::Inspector,
                        "insp.mat.rough_step",
                        Rect::new(content.x + bw + gap, y, bw, 22.0),
                        "Cycle Rough",
                        false,
                    ) && !read_only
                    {
                        let next_r = if mat.roughness > 0.75 {
                            0.15
                        } else {
                            (mat.roughness + 0.25).min(1.0)
                        };
                        if outliner.selection.len() > 1 {
                            let _ = self.apply_batch_material_with(
                                host,
                                &outliner.selection,
                                |m| {
                                    m.roughness = next_r;
                                },
                            );
                        } else {
                            let _ = self.edit_entity_material(host, sel_id, |m| {
                                m.roughness = next_r;
                            });
                        }
                    }
                }
                y += 26.0;

                if y + 22.0 <= content.bottom()
                    && content.w >= 8.0
                    && ui.button(
                        PanelId::Inspector,
                        "insp.mat.model_cycle",
                        Rect::new(content.x, y, content.w, 22.0),
                        &format!("Model: {:?}", mat.shader_model),
                        false,
                    )
                    && !read_only
                {
                    let next_model = match mat.shader_model {
                        MaterialShaderModel::StandardPbr => MaterialShaderModel::Clearcoat,
                        MaterialShaderModel::Clearcoat => MaterialShaderModel::SubsurfaceSkin,
                        MaterialShaderModel::SubsurfaceSkin => MaterialShaderModel::ClothSheen,
                        _ => MaterialShaderModel::StandardPbr,
                    };
                    if outliner.selection.len() > 1 {
                        let _ = self.apply_batch_material_with(
                            host,
                            &outliner.selection,
                            |m| {
                                m.shader_model = next_model;
                            },
                        );
                    } else {
                        let _ = self.edit_entity_material(host, sel_id, |m| {
                            m.shader_model = next_model;
                        });
                    }
                }
                y += 28.0;
            }
        }

        // Light section
        if let Some(light) = ent_snapshot.light {
            if y + 16.0 <= content.bottom() {
                ui.label(
                    content.x + 4.0,
                    y,
                    ui.palette.accent_amber,
                    &format!("Light {:?} Int {:.1}", light.kind, light.intensity),
                );
            }
            y += 18.0;
            let gap = if content.w < 140.0 { 2.0 } else { 6.0 };
            let bw = (content.w - gap) * 0.5;
            if y + 22.0 <= content.bottom() && bw >= 8.0 {
                if ui.button(
                    PanelId::Inspector,
                    "insp.light.intensity_up",
                    Rect::new(content.x, y, bw, 22.0),
                    "+Intensity",
                    false,
                ) && !read_only
                {
                    let _ = self.edit_entity_light(host, sel_id, |l| {
                        l.intensity += 2.0;
                    });
                }
                if ui.button(
                    PanelId::Inspector,
                    "insp.light.shadows",
                    Rect::new(content.x + bw + gap, y, bw, 22.0),
                    if light.cast_shadows {
                        "Shadows: ON"
                    } else {
                        "Shadows: OFF"
                    },
                    light.cast_shadows,
                ) && !read_only
                {
                    let _ = self.edit_entity_light(host, sel_id, |l| {
                        l.cast_shadows = !l.cast_shadows;
                    });
                }
            }
            y += 26.0;
        }

        // Prefab spawn quick action if prefabs exist
        let prefab_names: Vec<String> = host.unified().scene.prefabs.keys().cloned().collect();
        if let Some(first_prefab) = prefab_names.first() {
            if y + 24.0 <= content.bottom()
                && content.w >= 8.0
                && ui.button(
                    PanelId::Inspector,
                    "insp.prefab.spawn",
                    Rect::new(content.x, y, content.w, 22.0),
                    &format!("Spawn {first_prefab}"),
                    false,
                )
                && !read_only
            {
                let _ = outliner.instantiate_prefab(host, first_prefab, None);
            }
        }
    }
}

pub fn quat_to_euler_deg(q_xyzw: [f32; 4]) -> [f32; 3] {
    let raw = Quat::from_array(q_xyzw);
    let q = if raw.is_finite() && raw.length_squared() > 1e-12 {
        raw.normalize()
    } else {
        Quat::IDENTITY
    };
    let (ry, rx, rz) = q.to_euler(EulerRot::YXZ);
    [rx.to_degrees(), ry.to_degrees(), rz.to_degrees()]
}

pub fn euler_deg_to_quat(deg: [f32; 3]) -> [f32; 4] {
    if !deg[0].is_finite() || !deg[1].is_finite() || !deg[2].is_finite() {
        return Quat::IDENTITY.to_array();
    }
    let q = Quat::from_euler(
        EulerRot::YXZ,
        deg[1].to_radians(),
        deg[0].to_radians(),
        deg[2].to_radians(),
    );
    if q.is_finite() && q.length_squared() > 1e-12 {
        q.normalize().to_array()
    } else {
        Quat::IDENTITY.to_array()
    }
}
