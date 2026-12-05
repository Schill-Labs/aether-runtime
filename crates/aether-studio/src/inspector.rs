use aether_core::world_doc::{
    EntityId, LightDef, MaterialGraphDef, Transform,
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
