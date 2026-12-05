//! What a shipped game receives from the editor's scene: the same geometry, textures and sky that
//! the cooker packs and that Studio's viewport hands to the player code.
//!
//! The player resolves textures by pak entry name, so material texture keys are rewritten to
//! those names here, in one place, for both uses.

use crate::unified_bridge::UnifiedBridge;
use aether_core::world_doc::UnifiedScene;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const NEUTRAL_ALBEDO: &str = "textures/albedo.bc7";
pub const NEUTRAL_NORMAL: &str = "textures/normal.bc7";
pub const NEUTRAL_ORM: &str = "textures/orm.bc7";
const MAX_TEXTURE_DIM: u32 = 2048;
const MESH_FALLBACK: &str = "primitive:cube";

#[derive(Clone, Debug)]
pub struct ShippedMesh {
    pub name: String,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    pub texcoords: Vec<[f32; 2]>,
    pub tangents: Vec<[f32; 4]>,
    pub emission: [f32; 3],
}

#[derive(Clone, Debug)]
pub struct ShippedTexture {
    pub name: String,
    /// Both multiples of four, as block compression requires.
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct ShippedAssets {
    /// The scene with texture keys rewritten to pak entry names.
    pub scene: UnifiedScene,
    pub meshes: Vec<ShippedMesh>,
    pub textures: Vec<ShippedTexture>,
    /// Linear RGB sky panorama: the scene's own, or the default sky.
    pub environment: (u32, u32, Vec<f32>),
    /// References the scene makes that nothing can satisfy; shipped as the fallback.
    pub missing: Vec<String>,
}

fn fnv(bytes: &[u8], mut h: u64) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Pak entry name of a texture used in `slot`. The player treats names containing `albedo` or
/// `base_color` as sRGB, so the name carries the colour space and nothing else of the key.
pub fn texture_entry_name(key: &str, srgb: bool) -> String {
    format!(
        "textures/t{:016x}_{}.bc7",
        fnv(key.as_bytes(), 0xcbf2_9ce4_8422_2325),
        if srgb { "albedo" } else { "data" }
    )
}

fn used_mesh_keys(scene: &UnifiedScene) -> Vec<String> {
    let mut keys: Vec<String> = scene
        .entities
        .values()
        .filter_map(|e| e.mesh.as_ref())
        .map(|m| m.asset_path.clone())
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// Material texture references as `(pak name, bridge key, srgb)`.
fn used_textures(bridge: &UnifiedBridge) -> BTreeMap<String, (String, bool)> {
    let mut out = BTreeMap::new();
    for m in bridge.scene.materials.values() {
        for (slot, key) in &m.textures {
            if let Some(t) = bridge.cached_texture(key) {
                out.insert(texture_entry_name(key, slot_srgb(slot)), (key.clone(), t.srgb));
            }
        }
    }
    out
}

fn slot_srgb(slot: &str) -> bool {
    matches!(slot, "base_color" | "emissive")
}

/// The scene as it is written into the pak. Cheap enough to call on every edit.
pub fn scene_for_shipping(bridge: &UnifiedBridge) -> UnifiedScene {
    let mut scene = bridge.scene.clone();
    for m in scene.materials.values_mut() {
        for (slot, key) in &mut m.textures {
            if bridge.cached_texture(key).is_some() {
                *key = texture_entry_name(key, slot_srgb(slot));
            }
        }
    }
    scene.propagate_transforms();
    scene
}

/// Changes whenever [`collect`] would return different meshes, textures or environment.
pub fn asset_signature(bridge: &UnifiedBridge) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for key in used_mesh_keys(&bridge.scene) {
        h = fnv(key.as_bytes(), h);
        h = fnv(
            &bridge.mesh_asset(&key).map_or(0, |m| m.generation).to_le_bytes(),
            h,
        );
    }
    for (name, (key, _)) in used_textures(bridge) {
        h = fnv(name.as_bytes(), h);
        h = fnv(
            &bridge.cached_texture(&key).map_or(0, |t| t.generation).to_le_bytes(),
            h,
        );
    }
    // A node graph is compiled into a shader, so editing one is an asset change.
    for m in bridge.scene.materials.values() {
        if !m.graph_nodes.is_empty() {
            h = fnv(&serde_json::to_vec(m).unwrap_or_default(), h);
        }
    }
    if let Some(id) = crate::content::environment_of(&bridge.scene) {
        h = fnv(id.as_bytes(), h);
        h = fnv(
            &bridge
                .content
                .get(&id)
                .map_or(0, |e| e.revision)
                .to_le_bytes(),
            h,
        );
    }
    h
}

fn fit_to_blocks(width: u32, height: u32, rgba: &[u8]) -> (u32, u32, Vec<u8>) {
    let scale = (MAX_TEXTURE_DIM as f32 / width.max(height).max(1) as f32).min(1.0);
    let snap = |v: u32| (((v as f32 * scale / 4.0).round() as u32).max(1)) * 4;
    let (w, h) = (snap(width), snap(height));
    if (w, h) == (width, height) {
        return (w, h, rgba.to_vec());
    }
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let sy = ((y as f32 + 0.5) * height as f32 / h as f32) as u32;
        let sy = sy.min(height - 1);
        for x in 0..w {
            let sx = ((x as f32 + 0.5) * width as f32 / w as f32) as u32;
            let at = ((sy * width + sx.min(width - 1)) * 4) as usize;
            out.extend_from_slice(&rgba[at..at + 4]);
        }
    }
    (w, h, out)
}

fn solid(name: &str, rgba: [u8; 4]) -> ShippedTexture {
    ShippedTexture {
        name: name.to_string(),
        width: 4,
        height: 4,
        rgba: rgba.repeat(16),
    }
}

/// Gather everything the scene needs at run time.
pub fn collect(bridge: &UnifiedBridge) -> ShippedAssets {
    let mut missing = Vec::new();
    let mut meshes = Vec::new();
    for key in used_mesh_keys(&bridge.scene) {
        let found = bridge.mesh_asset(&key).or_else(|| {
            missing.push(key.clone());
            bridge.mesh_asset(MESH_FALLBACK)
        });
        if let Some(m) = found {
            meshes.push(ShippedMesh {
                name: key,
                positions: m.vertices.iter().map(|v| v.position).collect(),
                normals: m.vertices.iter().map(|v| v.normal).collect(),
                indices: m.indices.to_vec(),
                texcoords: m.texcoords.to_vec(),
                tangents: m.tangents.to_vec(),
                emission: m.emission,
            });
        }
    }
    // The player gives untextured materials these three maps. The editor's are neutral so a
    // material looks like its factors.
    let mut textures = vec![
        solid(NEUTRAL_ALBEDO, [255, 255, 255, 255]),
        solid(NEUTRAL_NORMAL, [128, 128, 255, 255]),
        solid(NEUTRAL_ORM, [255, 255, 255, 255]),
    ];
    for (name, (key, _)) in used_textures(bridge) {
        if let Some(t) = bridge.cached_texture(&key) {
            let (width, height, rgba) = fit_to_blocks(t.width, t.height, &t.rgba);
            textures.push(ShippedTexture {
                name,
                width,
                height,
                rgba,
            });
        }
    }
    for m in bridge.scene.materials.values() {
        for key in m.textures.values() {
            if bridge.cached_texture(key).is_none() {
                missing.push(key.clone());
            }
        }
    }
    let own_sky = crate::content::environment_of(&bridge.scene).and_then(|id| {
        match bridge.content.environment(&id) {
            Some(e) => Some((e.width, e.height, e.rgb.clone())),
            None => {
                missing.push(id);
                None
            }
        }
    });
    let environment =
        own_sky.unwrap_or_else(|| crate::editor::build_hdr_sky_panorama(&Value::Null));
    missing.sort_unstable();
    missing.dedup();
    ShippedAssets {
        scene: scene_for_shipping(bridge),
        meshes,
        textures,
        environment,
        missing,
    }
}

impl ShippedMesh {
    /// The pak's mesh record.
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "vertices": self
                .positions
                .iter()
                .zip(&self.normals)
                .map(|(p, n)| json!({"position": p, "normal": n}))
                .collect::<Vec<_>>(),
            "indices": self.indices,
            "texcoords": self.texcoords,
            "tangents": self.tangents,
            "emission": self.emission,
        })
    }
}
