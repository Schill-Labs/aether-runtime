use serde_json::{json, Value};
use crate::ui::{PanelId, Rect, UiBuilder};
use aether_core::world_doc::{
    CameraDef, EntityId, LightDef, LightKind, MeshRef, PrefabDef, PrefabEntitySpec, Transform,
    UnifiedScene,
};
use aether_host::HostCore;
use glam::{EulerRot, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrimitiveKind {
    Cube,
    Sphere,
    Plane,
    PointLight,
    Camera,
}

impl PrimitiveKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cube => "Cube",
            Self::Sphere => "Sphere",
            Self::Plane => "Plane",
            Self::PointLight => "Light",
            Self::Camera => "Camera",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlinerRow {
    pub id: EntityId,
    pub name: String,
    pub depth: usize,
    pub visible: bool,
    pub has_children: bool,
    pub collapsed: bool,
    pub selected: bool,
}

#[derive(Clone, Debug, Default)]
pub struct OutlinerState {
    /// Commands the panel's controls asked for this frame; the app runs them.
    pub requests: Vec<(&'static str, Value)>,
    pub filter: String,
    pub collapsed: BTreeSet<EntityId>,
    pub selection: Vec<EntityId>,
    pub primary_selection: Option<EntityId>,
    pub scroll_offset: usize,
    pub next_prefab_instance: u32,
}

impl OutlinerState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sync_from_host(&mut self, host: &HostCore) {
        let scene = &host.unified().scene;
        self.selection.retain(|id| scene.entities.contains_key(id));
        if let Some(p) = self.primary_selection {
            if !scene.entities.contains_key(&p) {
                self.primary_selection = self.selection.first().copied();
            }
        } else if let Some(host_sel) = host.unified().selected_entity {
            if scene.entities.contains_key(&host_sel) {
                self.primary_selection = Some(host_sel);
                if !self.selection.contains(&host_sel) {
                    self.selection.push(host_sel);
                }
            }
        }
    }

    pub fn select_single(&mut self, host: &mut HostCore, id: Option<EntityId>) {
        self.selection.clear();
        if let Some(eid) = id {
            if host.unified().scene.entities.contains_key(&eid) {
                self.selection.push(eid);
                self.primary_selection = Some(eid);
            } else {
                self.primary_selection = None;
            }
        } else {
            self.primary_selection = None;
        }
        host.unified_mut().selected_entity = self.primary_selection;
    }

    pub fn toggle_multi_select(&mut self, host: &mut HostCore, id: EntityId) {
        if !host.unified().scene.entities.contains_key(&id) {
            return;
        }
        if let Some(pos) = self.selection.iter().position(|&x| x == id) {
            self.selection.remove(pos);
            if self.primary_selection == Some(id) {
                self.primary_selection = self.selection.last().copied();
            }
        } else {
            self.selection.push(id);
            self.primary_selection = Some(id);
        }
        host.unified_mut().selected_entity = self.primary_selection;
    }

    pub fn build_rows(&self, scene: &UnifiedScene) -> Vec<OutlinerRow> {
        let filter_lower = self.filter.trim().to_ascii_lowercase();
        let mut roots: Vec<EntityId> = scene
            .entities
            .values()
            .filter(|e| e.parent.is_none() || !scene.entities.contains_key(&e.parent.unwrap()))
            .map(|e| e.id)
            .collect();
        roots.sort_by_key(|id| id.0);

        let mut rows = Vec::new();
        let mut visited = BTreeSet::new();
        for root_id in roots {
            self.walk_tree(scene, root_id, 0, &filter_lower, &mut visited, &mut rows);
        }
        rows
    }

    fn walk_tree(
        &self,
        scene: &UnifiedScene,
        id: EntityId,
        depth: usize,
        filter_lower: &str,
        visited: &mut BTreeSet<EntityId>,
        out: &mut Vec<OutlinerRow>,
    ) {
        if !visited.insert(id) {
            return;
        }
        let Some(ent) = scene.entities.get(&id) else {
            return;
        };
        let is_collapsed = self.collapsed.contains(&id);
        let matches = filter_lower.is_empty()
            || ent.name.to_ascii_lowercase().contains(filter_lower)
            || ent.tags.iter().any(|t| t.to_ascii_lowercase().contains(filter_lower));

        if matches {
            out.push(OutlinerRow {
                id,
                name: ent.name.clone(),
                depth,
                visible: ent.visible,
                has_children: !ent.children.is_empty(),
                collapsed: is_collapsed,
                selected: self.selection.contains(&id),
            });
        }
        if !is_collapsed || !filter_lower.is_empty() {
            for &cid in &ent.children {
                self.walk_tree(scene, cid, depth + 1, filter_lower, visited, out);
            }
        }
    }

    pub fn toggle_collapse(&mut self, id: EntityId) -> bool {
        if self.collapsed.contains(&id) {
            self.collapsed.remove(&id);
            false
        } else {
            self.collapsed.insert(id);
            true
        }
    }

    pub fn toggle_visibility(&mut self, host: &mut HostCore, id: EntityId) -> Result<bool, String> {
        let tx = host.begin_tx("toggle_visibility")?;
        let new_vis = {
            let Some(ent) = host.unified_mut().scene.get_mut(id) else {
                let _ = host.rollback_tx(tx);
                return Err(format!("entity {} not found", id.0));
            };
            ent.visible = !ent.visible;
            ent.visible
        };
        host.unified_mut().scene.propagate_transforms();
        host.commit_tx(tx)?;
        Ok(new_vis)
    }

    pub fn spawn_primitive(
        &mut self,
        host: &mut HostCore,
        kind: PrimitiveKind,
        parent: Option<EntityId>,
    ) -> Result<EntityId, String> {
        let tx = host.begin_tx(&format!("spawn_{}", kind.label().to_ascii_lowercase()))?;
        let root_id = host.unified().root_entity_id;
        let target_parent = parent.unwrap_or(root_id);
        let next_idx = host.unified().scene.len();
        let name = format!("{}_{}", kind.label(), next_idx);
        let eid = {
            let bridge = host.unified_mut();
            let eid = bridge.scene.spawn(name);
            let mat_id = match kind {
                PrimitiveKind::Cube | PrimitiveKind::Sphere | PrimitiveKind::Plane => {
                    Some(bridge.scene.alloc_material(format!("{}_Mat", kind.label())))
                }
                _ => None,
            };
            if let Some(ent) = bridge.scene.get_mut(eid) {
                ent.transform.translation = [0.0, 0.5, 0.0];
                match kind {
                    PrimitiveKind::Cube => {
                        ent.mesh = Some(MeshRef {
                            asset_path: "primitive:cube".to_string(),
                            ..Default::default()
                        });
                        ent.material = mat_id;
                    }
                    PrimitiveKind::Sphere => {
                        ent.mesh = Some(MeshRef {
                            asset_path: "primitive:sphere".to_string(),
                            ..Default::default()
                        });
                        ent.material = mat_id;
                    }
                    PrimitiveKind::Plane => {
                        ent.transform.translation = [0.0, 0.0, 0.0];
                        ent.transform.scale = [4.0, 1.0, 4.0];
                        ent.mesh = Some(MeshRef {
                            asset_path: "primitive:plane".to_string(),
                            ..Default::default()
                        });
                        ent.material = mat_id;
                    }
                    PrimitiveKind::PointLight => {
                        ent.transform.translation = [0.0, 3.0, 0.0];
                        ent.tags.insert("light".to_string());
                        ent.light = Some(LightDef {
                            kind: LightKind::Point,
                            color: [1.0, 0.95, 0.85],
                            intensity: 12.0,
                            radius: 14.0,
                            ..Default::default()
                        });
                    }
                    PrimitiveKind::Camera => {
                        ent.transform = Transform::from_trs(
                            Vec3::new(0.0, 2.0, 6.0),
                            Quat::from_euler(EulerRot::YXZ, 0.0, -0.15, 0.0),
                            Vec3::ONE,
                        );
                        ent.tags.insert("camera".to_string());
                        ent.camera = Some(CameraDef::default());
                    }
                }
            }
            if bridge.scene.entities.contains_key(&target_parent) && target_parent != eid {
                bridge.scene.reparent(eid, Some(target_parent));
            }
            bridge.scene.propagate_transforms();
            eid
        };
        host.commit_tx(tx)?;
        self.select_single(host, Some(eid));
        Ok(eid)
    }

    pub fn reparent_entity(
        &mut self,
        host: &mut HostCore,
        child: EntityId,
        new_parent: Option<EntityId>,
    ) -> Result<bool, String> {
        let tx = host.begin_tx("reparent_entity")?;
        let ok = host.unified_mut().scene.reparent(child, new_parent);
        if !ok {
            let _ = host.rollback_tx(tx);
            return Ok(false);
        }
        host.unified_mut().scene.propagate_transforms();
        host.commit_tx(tx)?;
        Ok(true)
    }

    pub fn delete_selected(&mut self, host: &mut HostCore) -> Result<usize, String> {
        let root_id = host.unified().root_entity_id;
        let targets: Vec<EntityId> = self
            .selection
            .iter()
            .copied()
            .filter(|&id| id != root_id && host.unified().scene.entities.contains_key(&id))
            .collect();
        if targets.is_empty() {
            return Ok(0);
        }
        let tx = host.begin_tx("delete_entities")?;
        let mut deleted = 0usize;
        for id in targets {
            if host.unified_mut().scene.delete(id).is_some() {
                deleted += 1;
            }
        }
        host.unified_mut().scene.propagate_transforms();
        host.commit_tx(tx)?;
        self.select_single(host, Some(root_id));
        Ok(deleted)
    }

    pub fn duplicate_selected(&mut self, host: &mut HostCore) -> Result<Vec<EntityId>, String> {
        let root_id = host.unified().root_entity_id;
        let mut seen = BTreeSet::new();
        let targets: Vec<EntityId> = self
            .selection
            .iter()
            .copied()
            .filter(|&id| {
                id != root_id
                    && host.unified().scene.entities.contains_key(&id)
                    && seen.insert(id)
            })
            .collect();
        if targets.is_empty() {
            return Ok(Vec::new());
        }
        let tx = host.begin_tx("duplicate_entities")?;
        let mut spawned = Vec::with_capacity(targets.len());
        let mut old_to_new = HashMap::with_capacity(targets.len());
        let mut orig_parents = Vec::with_capacity(targets.len());
        for src_id in targets {
            let Some(mut cloned) = host.unified().scene.get(src_id).cloned() else {
                continue;
            };
            let orig_parent = cloned.parent;
            cloned.id = EntityId(0);
            cloned.name = format!("{}_Copy", cloned.name);
            cloned.children.clear();
            cloned.transform.translation[0] += 1.0;
            let new_id = host.unified_mut().scene.insert_entity(cloned);
            old_to_new.insert(src_id, new_id);
            orig_parents.push((new_id, orig_parent));
            spawned.push(new_id);
        }
        for (new_id, orig_parent) in orig_parents {
            if let Some(old_pid) = orig_parent {
                if let Some(&dup_parent) = old_to_new.get(&old_pid) {
                    host.unified_mut().scene.reparent(new_id, Some(dup_parent));
                }
            }
        }
        host.unified_mut().scene.propagate_transforms();
        host.commit_tx(tx)?;
        if let Some(&first) = spawned.first() {
            self.selection = spawned.clone();
            self.primary_selection = Some(first);
            host.unified_mut().selected_entity = Some(first);
        }
        Ok(spawned)
    }

    pub fn create_prefab_from_selection(
        &mut self,
        host: &mut HostCore,
        prefab_name: &str,
    ) -> Result<String, String> {
        let name = prefab_name.trim();
        if name.is_empty() {
            return Err("prefab name cannot be empty".to_string());
        }
        let root_id = host.unified().root_entity_id;
        let ids: Vec<EntityId> = self
            .selection
            .iter()
            .copied()
            .filter(|&id| id != root_id && host.unified().scene.entities.contains_key(&id))
            .collect();
        if ids.is_empty() {
            return Err("select at least one non-root entity to create a prefab".to_string());
        }
        let tx = host.begin_tx("create_prefab")?;
        let mut index_by_id = HashMap::new();
        for (idx, &id) in ids.iter().enumerate() {
            index_by_id.insert(id, idx);
        }
        let mut specs = Vec::with_capacity(ids.len());
        for &id in &ids {
            let ent = &host.unified().scene.entities[&id];
            let parent_index = ent.parent.and_then(|pid| index_by_id.get(&pid).copied());
            specs.push(PrefabEntitySpec {
                name: ent.name.clone(),
                parent_index,
                transform: ent.transform,
                tags: ent.tags.clone(),
                mesh: ent.mesh.clone(),
                material: ent.material,
                light: ent.light,
                physics: ent.physics.clone(),
            });
        }
        host.unified_mut().scene.prefabs.insert(
            name.to_string(),
            PrefabDef {
                name: name.to_string(),
                entities: specs,
            },
        );
        host.commit_tx(tx)?;
        Ok(name.to_string())
    }

    pub fn instantiate_prefab(
        &mut self,
        host: &mut HostCore,
        prefab_name: &str,
        root_transform: Option<Transform>,
    ) -> Result<Vec<EntityId>, String> {
        if !host.unified().scene.prefabs.contains_key(prefab_name) {
            return Err(format!("unknown prefab '{prefab_name}'"));
        }
        let tx = host.begin_tx("spawn_prefab")?;
        let idx = self.next_prefab_instance;
        self.next_prefab_instance += 1;
        let root_id = host.unified().root_entity_id;
        let spawned = host
            .unified_mut()
            .scene
            .spawn_prefab(prefab_name, idx, root_transform);
        if let Some(&first) = spawned.first() {
            host.unified_mut().scene.reparent(first, Some(root_id));
            host.unified_mut().scene.propagate_transforms();
        }
        host.commit_tx(tx)?;
        if let Some(&first) = spawned.first() {
            self.selection = spawned.clone();
            self.primary_selection = Some(first);
            host.unified_mut().selected_entity = Some(first);
        }
        Ok(spawned)
    }

    fn request_spawn(&mut self, host: &HostCore, kind: &str, at: [f32; 3]) {
        let mut args = json!({"kind": kind, "position": at});
        if let Some(parent) = self
            .primary_selection
            .filter(|id| host.unified().scene.entities.contains_key(id))
        {
            args["parent"] = json!(parent.0);
        }
        self.requests.push(("spawn", args));
    }

    pub fn render_panel(&mut self, ui: &mut UiBuilder, host: &mut HostCore, bounds: Rect) {
        self.render_panel_with_lock(ui, host, bounds, false);
    }

    pub fn render_panel_with_lock(
        &mut self,
        ui: &mut UiBuilder,
        host: &mut HostCore,
        bounds: Rect,
        read_only: bool,
    ) {
        self.sync_from_host(host);
        let content = ui.panel_frame(PanelId::Outliner, bounds, Some("Scene Outliner"));
        if !content.is_non_empty() {
            return;
        }
        let mut y = content.y;
        let btn_h = 22.0_f32.min(content.h);
        let gap = if content.w < 140.0 { 2.0 } else { 4.0 };
        let row_gap = if content.h < 100.0 { 3.0 } else { 6.0 };
        let btn_w = (content.w - gap * 3.0) / 4.0;

        if y + btn_h <= content.bottom() && btn_w >= 8.0 {
            if ui.button(
                PanelId::Outliner,
                "outliner.spawn_cube",
                Rect::new(content.x, y, btn_w, btn_h),
                "+Cube",
                false,
            ) && !read_only
            {
                self.request_spawn(host, "cube", [0.0, 0.5, 0.0]);
            }
            if ui.button(
                PanelId::Outliner,
                "outliner.spawn_sphere",
                Rect::new(content.x + (btn_w + gap), y, btn_w, btn_h),
                "+Sph",
                false,
            ) && !read_only
            {
                self.request_spawn(host, "sphere", [0.0, 0.5, 0.0]);
            }
            if ui.button(
                PanelId::Outliner,
                "outliner.spawn_light",
                Rect::new(content.x + (btn_w + gap) * 2.0, y, btn_w, btn_h),
                "+Light",
                false,
            ) && !read_only
            {
                self.request_spawn(host, "point_light", [0.0, 3.0, 0.0]);
            }
            if ui.button(
                PanelId::Outliner,
                "outliner.delete",
                Rect::new(content.x + (btn_w + gap) * 3.0, y, btn_w, btn_h),
                "Del",
                false,
            ) && !read_only
            {
                self.requests.push(("delete", json!({})));
            }
        }
        y += btn_h + row_gap;

        let half_w = (content.w - gap) * 0.5;
        if y + btn_h <= content.bottom() && half_w >= 8.0 {
            if ui.button(
                PanelId::Outliner,
                "outliner.duplicate",
                Rect::new(content.x, y, half_w, btn_h),
                "Duplicate",
                false,
            ) && !read_only
            {
                self.requests.push(("duplicate", json!({})));
            }
            if ui.button(
                PanelId::Outliner,
                "outliner.make_prefab",
                Rect::new(content.x + half_w + gap, y, half_w, btn_h),
                "Make Prefab",
                false,
            ) && !read_only
            {
                let idx = host.unified().scene.prefabs.len() + 1;
                self.requests
                    .push(("prefab_create", json!({"name": format!("Prefab_{idx}")})));
            }
        }
        y += btn_h + row_gap;

        let filter_label = if self.filter.is_empty() {
            format!("Entities: {}", host.unified().scene.len())
        } else {
            format!("Filter: {}", self.filter)
        };
        if y + 16.0 <= content.bottom() {
            ui.label(content.x + 2.0, y, ui.palette.text_muted, &filter_label);
        }
        y += 18.0;

        let rows = self.build_rows(&host.unified().scene);
        let row_h = 22.0;
        let vis_w = 24.0_f32.min((content.w * 0.25).max(12.0));
        for row in rows.into_iter().skip(self.scroll_offset) {
            if y + row_h > content.bottom() {
                break;
            }
            let avail_after_vis = (content.w - vis_w - 4.0).max(0.0);
            let indent = (row.depth as f32 * 12.0).min(avail_after_vis * 0.4);
            let vis_rect = Rect::new(content.x, y, vis_w, row_h - 2.0);
            if vis_w >= 8.0
                && vis_rect.right() <= content.right() + 0.5
                && ui.button(
                    PanelId::Outliner,
                    &format!("outliner.vis.{}", row.id.0),
                    vis_rect,
                    if row.visible { "V" } else { "-" },
                    row.visible,
                )
                && !read_only
            {
                self.requests.push((
                    "set_visible",
                    json!({"ids": [row.id.0], "visible": !row.visible}),
                ));
            }

            let row_x = content.x + vis_w + 4.0 + indent;
            let row_w = content.right() - row_x;
            if row_w >= 8.0 {
                let row_rect = Rect::new(row_x, y, row_w, row_h - 2.0);
                let prefix = if row.has_children {
                    if row.collapsed {
                        "> "
                    } else {
                        "v "
                    }
                } else {
                    "  "
                };
                let label = format!("{prefix}{}", row.name);
                let ctrl = ui.input.ctrl || ui.input.shift;
                if ui.button(
                    PanelId::Outliner,
                    &format!("outliner.row.{}", row.id.0),
                    row_rect,
                    &label,
                    row.selected,
                ) && !read_only
                {
                    if ctrl {
                        self.toggle_multi_select(host, row.id);
                    } else {
                        self.select_single(host, Some(row.id));
                    }
                }
            }
            y += row_h;
        }
    }
}
