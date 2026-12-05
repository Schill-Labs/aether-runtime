use serde_json::{json, Value};
use crate::chrome_ui::fit_text;
use crate::theme::{color, draw_icon, radius, space, type_scale, ButtonKind, Icon};
use crate::ui::{edit_text, PanelId, Rect, UiBuilder};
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
    /// The search box has the keyboard.
    pub filter_focus: bool,
    pub collapsed: BTreeSet<EntityId>,
    pub selection: Vec<EntityId>,
    pub primary_selection: Option<EntityId>,
    pub scroll_offset: usize,
    pub next_prefab_instance: u32,
    /// The object being renamed and the text typed so far.
    pub rename: Option<(EntityId, String)>,
    /// A row pressed with the mouse: (object, where it was pressed, moved far enough to drag).
    pub drag: Option<(EntityId, [f32; 2], bool)>,
    /// The row the drag would drop onto (`None`: the scene root).
    pub drop_target: Option<EntityId>,
    /// Counts panel draws, to recognise a double click without a clock.
    frames: u64,
    last_click: Option<(EntityId, u64)>,
}

/// Frames within which a second click on a row is a double click.
const DOUBLE_CLICK_FRAMES: u64 = 30;
/// Pixels the mouse must move with a row held before it counts as a drag.
const DRAG_START_PX: f32 = 5.0;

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

    /// The rename box has the keyboard.
    pub fn is_typing(&self) -> bool {
        self.rename.is_some()
    }

    /// Start renaming the primary selection (F2).
    pub fn begin_rename(&mut self, host: &HostCore) {
        if let Some(id) = self.primary_selection {
            if let Some(e) = host.unified().scene.get(id) {
                self.rename = Some((id, e.name.clone()));
            }
        }
    }

    /// `true` when `ancestor` is `id` or one of its parents.
    fn is_self_or_ancestor(scene: &UnifiedScene, ancestor: EntityId, id: EntityId) -> bool {
        let mut cur = Some(id);
        let mut guard = 0;
        while let Some(c) = cur {
            if c == ancestor {
                return true;
            }
            guard += 1;
            if guard > 4096 {
                break;
            }
            cur = scene.get(c).and_then(|e| e.parent);
        }
        false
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
        self.frames += 1;
        let content = ui.panel_frame(PanelId::Outliner, bounds, Some("Scene Outliner"));
        if !content.is_non_empty() {
            return;
        }
        if let Some((id, buf)) = self.rename.as_mut() {
            edit_text(buf, &ui.input);
            if ui.input.enter {
                let name = buf.trim().to_string();
                if !name.is_empty() {
                    self.requests.push(("rename", json!({"id": id.0, "name": name})));
                }
                self.rename = None;
            }
        }
        // Typing goes to the search box while it has the keyboard.
        if self.filter_focus {
            edit_text(&mut self.filter, &ui.input);
            if ui.input.enter {
                self.filter_focus = false;
            }
        }
        let mut y = content.y;
        let btn_h = 26.0_f32.min(content.h);
        let gap = space::XS;
        let n = 5.0;
        let btn_w = (content.w - gap * (n - 1.0)) / n;
        if y + btn_h <= content.bottom() && btn_w >= 8.0 {
            let specs: [(&str, &str, Option<Icon>); 5] = [
                ("outliner.spawn_cube", "+Cube", None),
                ("outliner.spawn_sphere", "+Sph", None),
                ("outliner.spawn_light", "+Light", None),
                ("outliner.duplicate", "", Some(Icon::Group)),
                ("outliner.delete", "", Some(Icon::Close)),
            ];
            for (i, (id, label, icon)) in specs.into_iter().enumerate() {
                let rect = Rect::new(content.x + i as f32 * (btn_w + gap), y, btn_w, btn_h);
                if ui.button_styled(PanelId::Outliner, id, rect, label, false, ButtonKind::Normal, icon)
                    && !read_only
                {
                    match id {
                        "outliner.spawn_cube" => self.request_spawn(host, "cube", [0.0, 0.5, 0.0]),
                        "outliner.spawn_sphere" => self.request_spawn(host, "sphere", [0.0, 0.5, 0.0]),
                        "outliner.spawn_light" => self.request_spawn(host, "point_light", [0.0, 3.0, 0.0]),
                        "outliner.duplicate" => self.requests.push(("duplicate", json!({}))),
                        _ => self.requests.push(("delete", json!({}))),
                    }
                }
            }
        }
        y += btn_h + space::SM;

        let search = Rect::new(content.x, y, content.w, 24.0);
        if y + search.h <= content.bottom()
            && ui.text_field(
                PanelId::Outliner,
                "outliner.search",
                search,
                &self.filter,
                "Search the scene",
                self.filter_focus,
            )
        {
            self.filter_focus = true;
        }
        y += search.h + space::SM;

        let rows = self.build_rows(&host.unified().scene);
        let count = rows.len();
        if bounds.contains(ui.input.mouse_x, ui.input.mouse_y) && ui.input.wheel_delta != 0.0 {
            // One row per notch; a wheel turned away from you moves the list up.
            if ui.input.wheel_delta > 0.0 {
                self.scroll_offset = self.scroll_offset.saturating_sub(3);
            } else {
                self.scroll_offset = (self.scroll_offset + 3).min(count.saturating_sub(1));
            }
        }
        self.scroll_offset = self.scroll_offset.min(count.saturating_sub(1));
        let list_top = y + 20.0;
        let mut drop_row: Option<EntityId> = None;
        if y + 16.0 <= content.bottom() {
            let label = if self.filter.is_empty() {
                format!("{} objects", host.unified().scene.len())
            } else {
                format!("{count} of {} objects", host.unified().scene.len())
            };
            ui.draw.push_text(
                content.x + 2.0,
                y,
                ui.ui_scale * type_scale::CAPTION,
                color::TEXT_MUTED,
                &label,
            );
        }
        y += 20.0;

        let row_h = 26.0;
        let eye_w = 24.0;
        let scale = ui.ui_scale * type_scale::BODY;
        for row in rows.into_iter().skip(self.scroll_offset) {
            if y + row_h > content.bottom() {
                break;
            }
            let rect = Rect::new(content.x, y, content.w, row_h - 2.0);
            let hover = rect.contains(ui.input.mouse_x, ui.input.mouse_y);
            if row.selected {
                ui.draw.push_rect(
                    [rect.x, rect.y, rect.w, rect.h],
                    color::ACCENT_SOFT,
                    color::CLEAR,
                    0.0,
                    radius::SM,
                );
                ui.draw.push_rect(
                    [rect.x, rect.y + 3.0, 3.0, rect.h - 6.0],
                    color::ACCENT,
                    color::CLEAR,
                    0.0,
                    1.5,
                );
            } else if hover {
                ui.draw.push_rect(
                    [rect.x, rect.y, rect.w, rect.h],
                    [1.0, 1.0, 1.0, 0.05],
                    color::CLEAR,
                    0.0,
                    radius::SM,
                );
            }
            if self.drop_target == Some(row.id) && self.drag.is_some_and(|d| d.2) {
                ui.draw.push_rect([rect.x, rect.y, rect.w, rect.h], color::CLEAR, color::ACCENT, 1.5, radius::SM);
            }
            // Eye (visibility) at the right end.
            let eye = Rect::new(rect.right() - eye_w, y + 1.0, eye_w, row_h - 4.0);
            let (_, eye_clicked) = ui.hit(PanelId::Outliner, &format!("outliner.vis.{}", row.id.0), eye);
            draw_icon(
                &mut ui.draw,
                [eye.x + 4.0, eye.y + (eye.h - 16.0) * 0.5, 16.0, 16.0],
                if row.visible { color::TEXT } else { color::TEXT_DISABLED },
                if row.visible { Icon::Eye } else { Icon::EyeOff },
            );
            if eye_clicked && !read_only {
                self.requests.push((
                    "set_visible",
                    json!({"ids": [row.id.0], "visible": !row.visible}),
                ));
            }
            // Indentation, expand arrow, type icon, name.
            let indent = (row.depth as f32 * 14.0).min(rect.w * 0.4);
            let mut x = rect.x + 6.0 + indent;
            if row.has_children {
                let arrow = Rect::new(x - 2.0, y + 2.0, 18.0, row_h - 6.0);
                let (_, arrow_clicked) =
                    ui.hit(PanelId::Outliner, &format!("outliner.expand.{}", row.id.0), arrow);
                draw_icon(
                    &mut ui.draw,
                    [x, y + (row_h - 2.0 - 12.0) * 0.5, 12.0, 12.0],
                    color::TEXT_MUTED,
                    if row.collapsed { Icon::ChevronRight } else { Icon::ChevronDown },
                );
                if arrow_clicked && !self.collapsed.remove(&row.id) {
                    self.collapsed.insert(row.id);
                }
            }
            x += 18.0;
            let kind_icon = match host.unified().scene.get(row.id) {
                Some(e) if e.light.is_some() => Icon::Light,
                Some(e) if e.camera.is_some() => Icon::Camera,
                Some(e) if e.mesh.is_some() => Icon::Mesh,
                _ if row.has_children => Icon::Folder,
                _ => Icon::Group,
            };
            draw_icon(
                &mut ui.draw,
                [x, y + (row_h - 2.0 - 14.0) * 0.5, 14.0, 14.0],
                if row.selected { color::ACCENT_HOVER } else { color::TEXT_MUTED },
                kind_icon,
            );
            x += 14.0 + space::SM;
            let name_w = (eye.x - x - 4.0).max(0.0);
            if name_w >= 8.0 {
                let name_start = rect.x + 6.0 + indent + 18.0;
                let name_rect = Rect::new(name_start, y, eye.x - name_start, row_h - 2.0);
                let row_renaming = self.rename.as_ref().is_some_and(|(id, _)| *id == row.id);
                let clicked = if row_renaming {
                    false
                } else {
                    ui.hit(PanelId::Outliner, &format!("outliner.row.{}", row.id.0), name_rect).1
                };
                let color = if row.visible { color::TEXT } else { color::TEXT_DISABLED };
                let renaming = self.rename.as_ref().filter(|(id, _)| *id == row.id).map(|(_, b)| b.clone());
                if let Some(buf) = renaming {
                    ui.text_field(
                        PanelId::Outliner,
                        "outliner.rename",
                        Rect::new(x - 4.0, y + 1.0, (eye.x - x).max(20.0), row_h - 4.0),
                        &buf,
                        "Name",
                        true,
                    );
                } else {
                    ui.draw.push_text(
                        x,
                        y + (row_h - 2.0 - 14.0 * ui.ui_scale) * 0.5,
                        scale,
                        color,
                        &fit_text(&row.name, scale, name_w),
                    );
                }
                let mouse = [ui.input.mouse_x, ui.input.mouse_y];
                if rect.contains(mouse[0], mouse[1]) {
                    drop_row = Some(row.id);
                }
                if ui.input.left_clicked && name_rect.contains(mouse[0], mouse[1]) && !read_only && self.rename.is_none() {
                    self.drag = Some((row.id, mouse, false));
                }
                let multi = ui.input.ctrl || ui.input.shift;
                if clicked && !read_only && self.rename.is_none() {
                    let double = self.last_click.is_some_and(|(id, f)| id == row.id && self.frames - f <= DOUBLE_CLICK_FRAMES);
                    if double && !multi {
                        self.select_single(host, Some(row.id));
                        self.begin_rename(host);
                        self.last_click = None;
                    } else {
                        self.last_click = Some((row.id, self.frames));
                        if multi {
                            self.toggle_multi_select(host, row.id);
                        } else {
                            self.select_single(host, Some(row.id));
                        }
                    }
                }
            }
            y += row_h;
        }
        self.finish_drag(ui, host, content, list_top, drop_row);
    }

    /// Follow a row drag: highlight where it would land, and re-parent on release.
    fn finish_drag(
        &mut self,
        ui: &mut UiBuilder,
        host: &HostCore,
        content: Rect,
        list_top: f32,
        over_row: Option<EntityId>,
    ) {
        let Some((id, start, mut moved)) = self.drag else {
            self.drop_target = None;
            return;
        };
        let (mx, my) = (ui.input.mouse_x, ui.input.mouse_y);
        if !moved && ((mx - start[0]).abs() > DRAG_START_PX || (my - start[1]).abs() > DRAG_START_PX) {
            moved = true;
            self.drag = Some((id, start, true));
        }
        let scene = &host.unified().scene;
        let in_list = content.contains(mx, my) && my >= list_top;
        // Not onto itself or something inside itself; below the last row means the root.
        let target = match over_row {
            Some(t) if Self::is_self_or_ancestor(scene, id, t) => None,
            Some(t) => Some(Some(t)),
            None if in_list => Some(None),
            None => None,
        };
        self.drop_target = target.flatten();
        if moved {
            if let Some(name) = scene.get(id).map(|e| e.name.clone()) {
                ui.draw.set_clip(None);
                let scale = ui.ui_scale * type_scale::BODY;
                ui.draw.push_rect([mx + 12.0, my + 6.0, 150.0, 22.0], color::SURFACE_2, color::ACCENT, 1.0, radius::SM);
                ui.draw.push_text(mx + 18.0, my + 10.0, scale, color::TEXT, &fit_text(&name, scale, 138.0));
            }
        }
        if ui.input.left_released || (!ui.input.left_down && !ui.input.left_clicked) {
            self.drag = None;
            if moved {
                if let Some(parent) = target {
                    let current = scene.get(id).and_then(|e| e.parent);
                    if current != parent {
                        let p = parent.map_or(Value::Null, |p| json!(p.0));
                        self.requests.push(("set_parent", json!({"ids": [id.0], "parent": p})));
                    }
                }
            }
            self.drop_target = None;
        }
    }
}
