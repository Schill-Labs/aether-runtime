use crate::os_integration::DroppedAssetKind;
use crate::ui::{PanelId, Rect, UiBuilder};
use aether_core::world_doc::EntityId;
use aether_host::asset_import::{import_asset, ImportOptions};
use aether_host::HostCore;
use aether_render::{
    compile_material_graph, MaterialCompileTarget, MaterialEdge, MaterialGraph, MaterialNode,
    MaterialNodeKind, MaterialShadingModel, PlatformTarget, PrecompiledShaderBundle, Renderer,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetEntry {
    pub name: String,
    pub path: PathBuf,
    pub kind: DroppedAssetKind,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, Default)]
pub struct AssetBrowserState {
    pub workspace_dir: PathBuf,
    pub entries: Vec<AssetEntry>,
    pub selected_index: Option<usize>,
    pub last_status: String,
}

impl AssetBrowserState {
    pub fn new(workspace_dir: PathBuf) -> Self {
        let mut s = Self {
            workspace_dir,
            entries: Vec::new(),
            selected_index: None,
            last_status: "Ready".to_string(),
        };
        s.rescan();
        s
    }

    pub fn rescan(&mut self) {
        self.entries.clear();
        if self.workspace_dir.exists() {
            self.scan_dir(&self.workspace_dir.clone(), 0, 3);
        }
        self.entries.sort_by(|a, b| a.name.cmp(&b.name));
    }

    fn scan_dir(&mut self, dir: &Path, depth: usize, max_depth: usize) {
        if depth > max_depth || self.entries.len() >= 128 {
            return;
        }
        let Ok(read_dir) = fs::read_dir(dir) else {
            return;
        };
        for item in read_dir.flatten() {
            let path = item.path();
            let file_name = item.file_name().to_string_lossy().to_string();
            if file_name.starts_with('.') || file_name == "target" || file_name == "node_modules" {
                continue;
            }
            if path.is_dir() {
                if file_name.ends_with(".aetherport") {
                    self.entries.push(AssetEntry {
                        name: file_name,
                        path,
                        kind: DroppedAssetKind::AetherPort,
                        size_bytes: 0,
                    });
                } else {
                    self.scan_dir(&path, depth + 1, max_depth);
                }
                continue;
            }
            let kind = DroppedAssetKind::classify(&path);
            if kind != DroppedAssetKind::Unsupported {
                let size_bytes = item.metadata().map(|m| m.len()).unwrap_or(0);
                self.entries.push(AssetEntry {
                    name: file_name,
                    path,
                    kind,
                    size_bytes,
                });
            }
        }
    }

    /// Import a `.glb`/`.gltf`/`.obj`/`.fbx`/`.stl`/`.ply` asset into `UnifiedScene` inside a `SceneTransaction`
    /// and sync its meshes/textures into `target_renderer`.
    pub fn import_mesh_into_scene(
        &mut self,
        host: &mut HostCore,
        target_renderer: &mut Renderer,
        path: &Path,
    ) -> Result<Vec<EntityId>, String> {
        let imported = import_asset(path, &ImportOptions::default())?;
        let tx = host.begin_tx("asset_browser_import")?;
        let pre_ids: std::collections::BTreeSet<EntityId> =
            host.unified().scene.entities.keys().copied().collect();

        host.unified_mut()
            .ingest_imported_with_mode(&imported, true, true, target_renderer);
        host.unified_mut().scene.propagate_transforms();
        host.commit_tx(tx)?;

        let new_ids: Vec<EntityId> = host
            .unified()
            .scene
            .entities
            .keys()
            .copied()
            .filter(|id| !pre_ids.contains(id))
            .collect();
        self.last_status = format!(
            "Imported '{}' ({} entities, {} tris)",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("asset"),
            new_ids.len(),
            imported.total_triangles
        );
        Ok(new_ids)
    }

    /// Cook a real `.apak` (encrypted when `title_key` is `Some`, unencrypted v1 otherwise) directly
    /// from the live `UnifiedScene` via `EditorState::cook_scene_package` / `cook_unified_encrypted_package`.
    pub fn cook_apak_package(
        &mut self,
        host: &mut HostCore,
        output_dir: &Path,
        title_key: Option<[u8; 32]>,
        platform_target: PlatformTarget,
        texture_dim: u32,
    ) -> Result<Value, String> {
        if title_key.is_some() && !host.license().can_use_feature("encrypted_apak") {
            let err = format!(
                "license tier '{}' does not include 'encrypted_apak' required for encrypted .apak packaging (Studio/Enterprise tier)",
                host.license().effective_tier().as_str()
            );
            self.last_status = err.clone();
            return Err(err);
        }
        let mut scene_clone = host.unified().scene.clone();
        scene_clone.propagate_transforms();

        let bundle = compile_default_studio_shader_bundle();
        let res = match title_key {
            Some(ref key) => host
                .session_mut()
                .editor_mut()
                .cook_unified_encrypted_package(
                    output_dir,
                    &scene_clone,
                    bundle.as_ref(),
                    key,
                    platform_target,
                    texture_dim,
                )?,
            None => host.session_mut().editor_mut().cook_scene_package(
                output_dir,
                &scene_clone,
                bundle.as_ref(),
                None,
                platform_target,
                texture_dim,
            )?,
        };
        self.last_status = match title_key {
            Some(ref key) => format!(
                "Cooked encrypted .apak (key {:02x}{:02x}{:02x}{:02x}...) -> {}",
                key[0],
                key[1],
                key[2],
                key[3],
                output_dir.display()
            ),
            None => format!("Cooked .apak -> {}", output_dir.display()),
        };
        Ok(res)
    }

    pub fn render_panel(
        &mut self,
        ui: &mut UiBuilder,
        host: &mut HostCore,
        renderer: &mut Renderer,
        bounds: Rect,
    ) -> Option<PathBuf> {
        self.render_panel_with_lock(ui, host, renderer, bounds, false)
    }

    pub fn render_panel_with_lock(
        &mut self,
        ui: &mut UiBuilder,
        host: &mut HostCore,
        renderer: &mut Renderer,
        bounds: Rect,
        read_only: bool,
    ) -> Option<PathBuf> {
        let content = ui.panel_frame(
            PanelId::AssetBrowser,
            bounds,
            Some("Asset Browser & Package Cook"),
        );
        let mut requested_open_aether: Option<PathBuf> = None;
        if !content.is_non_empty() {
            return None;
        }

        let bar_h = 24.0_f32.min(content.h);
        let btn_w = 110.0_f32.min(((content.w - 6.0) * 0.45).max(0.0));
        if content.y + bar_h <= content.bottom() && btn_w >= 8.0 {
            if ui.button(
                PanelId::AssetBrowser,
                "assets.rescan",
                Rect::new(content.x, content.y, btn_w, bar_h),
                "Rescan",
                false,
            ) {
                self.rescan();
            }
            let cook_x = content.x + btn_w + 6.0;
            let cook_w = 120.0_f32.min((content.right() - cook_x).max(0.0));
            if cook_w >= 8.0
                && ui.button(
                    PanelId::AssetBrowser,
                    "assets.cook_apak",
                    Rect::new(cook_x, content.y, cook_w, bar_h),
                    "Cook .apak",
                    false,
                )
                && !read_only
            {
                let out_dir = self.workspace_dir.join("cooked_apak");
                if host.license().can_use_feature("encrypted_apak") {
                    let key = generate_csprng_title_key();
                    match self.cook_apak_package(
                        host,
                        &out_dir,
                        Some(key),
                        PlatformTarget::PcDx12Ultra,
                        32,
                    ) {
                        Ok(_) => {
                            let key_hex = key.iter().map(|b| format!("{b:02x}")).collect::<String>();
                            self.last_status = format!(
                                "Cooked encrypted .apak (key={}... -> {})",
                                &key_hex[..12],
                                out_dir.display()
                            );
                        }
                        Err(err) => {
                            self.last_status = format!("Cook failed: {err}");
                        }
                    }
                } else {
                    self.last_status = format!(
                        "Encrypted .apak requires Studio/Enterprise license (current: {})",
                        host.license().effective_tier().display_name()
                    );
                }
            }
            let label_x = cook_x + cook_w + 10.0;
            if label_x + 24.0 < content.right() && content.y + 18.0 <= content.bottom() {
                ui.label(
                    label_x,
                    content.y + 4.0,
                    ui.palette.text_muted,
                    &self.last_status,
                );
            }
        }

        let list_y = content.y + bar_h + 6.0;
        let tile_w = 170.0_f32.min(content.w);
        let tile_h = 24.0;
        if tile_w >= 8.0 && list_y + tile_h <= content.bottom() {
            let cols = ((content.w / (tile_w + 6.0)).floor() as usize).max(1);
            let entry_count = self.entries.len();
            for idx in 0..entry_count {
                let entry = self.entries[idx].clone();
                let col = idx % cols;
                let row = idx / cols;
                let tx = content.x + col as f32 * (tile_w + 6.0);
                let ty = list_y + row as f32 * (tile_h + 4.0);
                if ty + tile_h > content.bottom() {
                    break;
                }
                if tx + tile_w > content.right() {
                    continue;
                }
                let selected = self.selected_index == Some(idx);
                if ui.button(
                    PanelId::AssetBrowser,
                    &format!("assets.item.{idx}"),
                    Rect::new(tx, ty, tile_w, tile_h),
                    &entry.name,
                    selected,
                ) && !read_only
                {
                    self.selected_index = Some(idx);
                    match entry.kind {
                        DroppedAssetKind::MeshAsset => {
                            let _ = self.import_mesh_into_scene(host, renderer, &entry.path);
                        }
                        DroppedAssetKind::AetherScene => {
                            requested_open_aether = Some(entry.path.clone());
                        }
                        _ => {
                            self.last_status = format!("Selected {}", entry.name);
                        }
                    }
                }
            }
        }
        requested_open_aether
    }
}

fn generate_csprng_title_key() -> [u8; 32] {
    let n0 = aether_render::asset_cook::ApakCrypto::generate_nonce();
    let n1 = aether_render::asset_cook::ApakCrypto::generate_nonce();
    let n2 = aether_render::asset_cook::ApakCrypto::generate_nonce();
    let mut key = [0u8; 32];
    key[..12].copy_from_slice(&n0);
    key[12..24].copy_from_slice(&n1);
    key[24..32].copy_from_slice(&n2[..8]);
    key
}

fn compile_default_studio_shader_bundle() -> Option<PrecompiledShaderBundle> {
    let graph = MaterialGraph {
        name: "StandardPbr".to_string(),
        shading_model: MaterialShadingModel::StandardPbr,
        nodes: vec![
            MaterialNode {
                id: 1,
                kind: MaterialNodeKind::ConstVec3([0.8, 0.8, 0.8]),
            },
            MaterialNode {
                id: 2,
                kind: MaterialNodeKind::MaterialOutput {
                    shading_model: MaterialShadingModel::StandardPbr,
                },
            },
        ],
        edges: vec![MaterialEdge {
            from_node: 1,
            from_pin: "value".to_string(),
            to_node: 2,
            to_pin: "base_color".to_string(),
        }],
        double_sided: false,
        alpha_blend: false,
    };
    let compiled = if aether_render::find_windows_dxc_exe().is_some() {
        compile_material_graph(
            &graph,
            &[
                MaterialCompileTarget::Wgsl,
                MaterialCompileTarget::SpirV,
                MaterialCompileTarget::Dxil,
            ],
        )
        .or_else(|_| {
            compile_material_graph(
                &graph,
                &[MaterialCompileTarget::Wgsl, MaterialCompileTarget::SpirV],
            )
        })
        .ok()?
    } else {
        compile_material_graph(
            &graph,
            &[MaterialCompileTarget::Wgsl, MaterialCompileTarget::SpirV],
        )
        .ok()?
    };
    let mut bundle = PrecompiledShaderBundle::new();
    bundle.add_compiled_material(&compiled).ok()?;
    Some(bundle)
}
