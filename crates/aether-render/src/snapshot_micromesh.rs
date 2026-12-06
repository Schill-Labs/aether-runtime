use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
};

use crate::{
    DrawVertex, MicroMeshInputSlice, MicroMeshSceneGpu, RenderEntityId, Renderer, bindless,
    visbuffer,
};

pub(crate) const FEATURES: wgpu::Features =
    wgpu::Features::MULTI_DRAW_INDIRECT_COUNT.union(wgpu::Features::INDIRECT_FIRST_INSTANCE);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MicroMeshFallback {
    Disabled,
    VisibilityBufferDisabled,
    UnsupportedDevice,
    NoCompatibleGeometry,
    SceneCapacity,
    Skinned,
    Water,
    MaterialGraph,
    AlphaBlend,
    AlphaCutout,
    UnsupportedMaterial,
    TextureBindings,
    MissingMesh,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cone_culling_requires_orientation_preserving_uniform_scale() {
        let uniform = glam::Mat4::from_scale_rotation_translation(
            glam::Vec3::splat(2.0),
            glam::Quat::from_rotation_y(0.5),
            glam::Vec3::ONE,
        );
        let (scale, cone) = instance_cull_scale(uniform.to_cols_array_2d());
        assert!((scale - 2.0).abs() < 1e-5);
        assert_eq!(cone, 1.0);

        let mirrored = glam::Mat4::from_scale(glam::vec3(-1.0, 1.0, 1.0));
        assert_eq!(
            instance_cull_scale(mirrored.to_cols_array_2d()),
            (1.0, -1.0)
        );

        let mut shear = glam::Mat4::IDENTITY;
        shear.y_axis.x = 1.0;
        let (scale, cone) = instance_cull_scale(shear.to_cols_array_2d());
        assert!(
            scale
                >= shear
                    .transform_vector3(glam::vec3(0.5, 0.75, 0.0).normalize())
                    .length()
        );
        assert_eq!(cone, -1.0);
    }
}

/// Settings and routing for the current snapshot. Active counts describe the last encoded
/// snapshot frame and count routed entities, including entities culled by the GPU.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SnapshotMicroMeshStatus {
    pub requested: bool,
    pub visibility_buffer_requested: bool,
    pub supported: bool,
    pub active_entities: usize,
    pub scene_fallback: Option<MicroMeshFallback>,
    pub content_fallbacks: Vec<(RenderEntityId, MicroMeshFallback)>,
}

#[derive(Default)]
pub(crate) struct SnapshotMicroMesh {
    signature: Option<u64>,
    pub(crate) indices: Vec<usize>,
    pub(crate) entities: HashSet<RenderEntityId>,
    fallbacks: Vec<(RenderEntityId, MicroMeshFallback)>,
    pub(crate) active_entities: usize,
}

fn material_fallback(mat: &bindless::RenderMaterialDesc) -> Option<MicroMeshFallback> {
    let extras = mat.extras;
    if mat.alpha_blend {
        Some(MicroMeshFallback::AlphaBlend)
    } else if mat.alpha_cutoff > 0.0 {
        Some(MicroMeshFallback::AlphaCutout)
    } else if extras.hair_strength > 0.0
        || extras.water_strength > 0.0
        || extras.sheen_strength > 0.0
        || extras.detail_bump > 0.0
    {
        Some(MicroMeshFallback::UnsupportedMaterial)
    } else {
        None
    }
}

pub(crate) fn instance_cull_scale(model: [[f32; 4]; 4]) -> (f32, f32) {
    let [x, y, z] = [model[0], model[1], model[2]].map(|v| glam::Vec4::from(v).truncate());
    let [xx, yy, zz] = [x.length_squared(), y.length_squared(), z.length_squared()];
    let [xy, xz, yz] = [x.dot(y).abs(), x.dot(z).abs(), y.dot(z).abs()];
    // The maximum row sum of MᵀM bounds sphere stretch even under shear.
    let bound = (xx + xy + xz).max(yy + xy + yz).max(zz + xz + yz);
    let tolerance = bound * 1e-5;
    let preserves_cone = xy.max(xz).max(yz) <= tolerance
        && (xx - yy).abs().max((yy - zz).abs()) <= tolerance
        && x.cross(y).dot(z) > 0.0;
    (
        bound.sqrt().max(1e-4),
        if preserves_cone { 1.0 } else { -1.0 },
    )
}

impl Renderer {
    pub fn snapshot_micromesh_status(&self) -> SnapshotMicroMeshStatus {
        let supported = self
            .gpu
            .as_ref()
            .is_some_and(|g| g.device.features().contains(FEATURES));
        let scene_fallback = if !self.micromesh_enabled {
            Some(MicroMeshFallback::Disabled)
        } else if !self.visbuffer_enabled {
            Some(MicroMeshFallback::VisibilityBufferDisabled)
        } else if !supported {
            Some(MicroMeshFallback::UnsupportedDevice)
        } else if self.snapshot_mm.indices.is_empty() {
            Some(MicroMeshFallback::NoCompatibleGeometry)
        } else if self.gpu.as_ref().is_none_or(|g| g.micromesh.is_none()) {
            Some(MicroMeshFallback::SceneCapacity)
        } else {
            None
        };
        SnapshotMicroMeshStatus {
            requested: self.micromesh_enabled,
            visibility_buffer_requested: self.visbuffer_enabled,
            supported,
            active_entities: if self.snapshot_active {
                self.snapshot_mm.active_entities
            } else {
                0
            },
            scene_fallback,
            content_fallbacks: self.snapshot_mm.fallbacks.clone(),
        }
    }

    pub(crate) fn rebuild_micromesh_from_snapshot(&mut self) {
        let (Some(snapshot), Some(gpu)) = (&self.last_snapshot, &mut self.gpu) else {
            return;
        };
        let routing = &mut self.snapshot_mm;
        let meshes: HashMap<_, _> = snapshot.meshes.iter().map(|m| (m.handle, m)).collect();
        let materials: HashMap<_, _> = snapshot.materials.iter().map(|m| (m.handle, m)).collect();
        let textures: HashMap<_, _> = snapshot
            .textures
            .iter()
            .map(|t| (t.handle, t.generation))
            .collect();
        let texture_arrays = visbuffer::supports_vis_bindless(&gpu.device);
        let mut used_textures = HashSet::new();
        let mut signature = DefaultHasher::new();
        let mut entities = HashSet::new();
        routing.indices.clear();
        routing.fallbacks.clear();
        for (index, ent) in snapshot
            .entities
            .iter()
            .enumerate()
            .filter(|(_, e)| e.visible)
        {
            let mesh = meshes.get(&ent.mesh).copied();
            let mat = materials.get(&ent.material).copied();
            let reason = if self.entity_material_graphs.contains_key(&ent.id) {
                Some(MicroMeshFallback::MaterialGraph)
            } else if gpu
                .skinning_rt
                .as_ref()
                .is_some_and(|skin| skin.get(ent.id).is_some())
            {
                Some(MicroMeshFallback::Skinned)
            } else if mesh.is_none() {
                Some(MicroMeshFallback::MissingMesh)
            } else if gpu
                .bindless
                .as_ref()
                .is_some_and(|b| b.has_entity_weathering(ent.id))
            {
                Some(MicroMeshFallback::UnsupportedMaterial)
            } else {
                mat.and_then(material_fallback)
            };
            if let Some(reason) = reason {
                routing.fallbacks.push((ent.id, reason));
                continue;
            }

            let handles = mat.map_or([None; 4], |m| {
                [
                    m.base_color_tex,
                    m.metallic_roughness_tex,
                    m.emissive_tex,
                    m.normal_tex,
                ]
            });
            let mut new_textures = [None; 4];
            for (i, handle) in handles.into_iter().enumerate() {
                new_textures[i] = handle
                    .filter(|h| !used_textures.contains(h) && !handles[..i].contains(&Some(*h)));
            }
            if (!texture_arrays && handles.iter().any(Option::is_some))
                || used_textures.len() + new_textures.iter().flatten().count()
                    > visbuffer::MAX_VIS_TEXTURES as usize - 2
            {
                routing
                    .fallbacks
                    .push((ent.id, MicroMeshFallback::TextureBindings));
                continue;
            }
            used_textures.extend(new_textures.into_iter().flatten());

            routing.indices.push(index);
            entities.insert(ent.id);
            ent.id.hash(&mut signature);
            ent.mesh.hash(&mut signature);
            mesh.map(|m| m.generation).hash(&mut signature);
            ent.material.hash(&mut signature);
            mat.map(|m| m.generation).hash(&mut signature);
            for handle in handles {
                handle.hash(&mut signature);
                handle.and_then(|h| textures.get(&h)).hash(&mut signature);
            }
        }
        routing.fallbacks.extend(
            snapshot
                .water_volumes
                .iter()
                .map(|w| (w.entity_id, MicroMeshFallback::Water)),
        );

        let signature = signature.finish();
        let can_build = self.micromesh_enabled
            && self.visbuffer_enabled
            && gpu.device.features().contains(FEATURES)
            && !routing.indices.is_empty();
        if can_build && routing.signature == Some(signature) {
            return;
        }
        if (can_build && routing.entities != entities) || (!can_build && gpu.micromesh.is_some()) {
            if let Some(taa) = &mut gpu.taa {
                taa.reset();
            }
        }
        routing.signature = can_build.then_some(signature);
        routing.entities = entities;
        gpu.micromesh = None;
        let Some(vis) = &mut gpu.visbuffer else {
            routing.signature = None;
            return;
        };
        vis.invalidate_scene_binding();
        vis.reset_history();
        if !can_build {
            return;
        }

        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let mut slices = Vec::new();
        let mut sources = Vec::new();
        for &index in &routing.indices {
            let ent = &snapshot.entities[index];
            let mesh = meshes[&ent.mesh];
            let mat = materials.get(&ent.material).copied();
            let vertex_start = vertices.len();
            let index_start = indices.len() as u32;
            vertices.extend(
                mesh.vertices
                    .iter()
                    .enumerate()
                    .map(|(i, vertex)| DrawVertex {
                        vertex: *vertex,
                        uv: mesh.texcoords.get(i).copied().unwrap_or_default(),
                        tangent: mesh.tangents.get(i).copied().unwrap_or_default(),
                    }),
            );
            indices.extend_from_slice(&mesh.indices);
            let m = mat.copied().unwrap_or_default();
            slices.push(MicroMeshInputSlice {
                vertices: vertex_start..vertices.len(),
                indices: index_start..indices.len() as u32,
                material: None,
                double_sided: m.double_sided,
                alpha_masked: false,
                alpha_blend: false,
            });
            let [r, g, b, _] = m.base_color_factor;
            let [er, eg, eb] = m.emissive_factor;
            let e = m.extras;
            let lookup = |handle| gpu.bindless.as_ref()?.get_texture_view(handle?);
            sources.push(visbuffer::VisIndexedMaterialSource {
                gpu: visbuffer::VisMaterialGpu {
                    base_color_metallic: [r, g, b, m.metallic.clamp(0.0, 1.0)],
                    emissive_roughness: [er, eg, eb, m.roughness.clamp(0.04, 1.0)],
                    normal_alpha_flags: [m.normal_scale, 0.0, f32::from(m.double_sided), 0.0],
                    sss_color_strength: [
                        e.sss_color[0],
                        e.sss_color[1],
                        e.sss_color[2],
                        e.sss_strength,
                    ],
                    coat_ior_aniso: [e.clearcoat, e.clearcoat_roughness, e.ior, e.sss_wrap],
                    ..Default::default()
                },
                base_color_view: lookup(m.base_color_tex),
                mr_view: lookup(m.metallic_roughness_tex),
                emissive_view: lookup(m.emissive_tex),
                normal_view: lookup(m.normal_tex),
            });
        }
        gpu.micromesh = MicroMeshSceneGpu::build(
            &gpu.device,
            self.render_width,
            self.render_height,
            &gpu.pbr.depth_view,
            &vertices,
            &indices,
            &slices,
        );
        if gpu.micromesh.is_some() {
            vis.sync_materials(&gpu.device, &gpu.pbr.material, &sources);
        }
    }
}
