//! The Studio's side of the one command system: selection hand-over, running commands, recording
//! what older panels write directly, keyboard shortcuts and box selection.

use crate::app::StudioApp;
use crate::content_browser::BrowserAction;
use crate::os_integration::{DropDispatchResult, DroppedAssetKind, FileFilter};
use crate::ui::{Rect, StudioLayout, UiInputState};
use crate::viewport::window_to_output_pixel;
use aether_core::world_doc::EntityId;
use aether_editor::Space;
use aether_host::content::ContentKind;
use aether_render::GizmoMode;
use glam::Vec3;
use serde_json::{json, Value};
use std::path::Path;

const VK_ESCAPE: u32 = 0x1B;
const VK_F11: u32 = 0x7A;
const VK_DELETE: u32 = 0x2E;
const VK_CONTROL: u32 = 0x11;
const VK_SHIFT: u32 = 0x10;
const BOX_THRESHOLD_PX: f32 = 4.0;
/// How far in front of the camera an asset lands when the pointer is not over the ground.
const PLACE_DISTANCE_M: f32 = 5.0;
const MAX_GROUND_DISTANCE_M: f32 = 200.0;

const fn key(c: char) -> u32 {
    c as u32
}

impl StudioApp {
    /// Make the editor session's selection match the outliner's, primary last.
    pub(crate) fn push_selection(&mut self) {
        let mut selection: Vec<EntityId> = self.outliner.selection.clone();
        if let Some(primary) = self.outliner.primary_selection {
            selection.retain(|&id| id != primary);
            selection.push(primary);
        }
        let bridge = self.host.unified_mut();
        selection.retain(|id| bridge.scene.entities.contains_key(id));
        bridge.editor.selection = selection;
    }

    pub(crate) fn pull_selection(&mut self) {
        let bridge = self.host.unified_mut();
        bridge.editor.prune_selection(&bridge.scene);
        let selection = bridge.editor.selection.clone();
        bridge.selected_entity = selection.last().copied();
        self.outliner.primary_selection = selection.last().copied();
        self.outliner.selection = selection;
    }

    /// Turn writes that went around the command system into an undo entry.
    pub fn record_panel_edits(&mut self) -> bool {
        // While a sequence plays or is scrubbed the frames are one preview, recorded when it ends.
        let previewing = self.anim_sequencer.playing
            || self.anim_sequencer.scrubbing_playhead
            || self.anim_sequencer.dragging_keyframe.is_some();
        if self.pie.active || previewing {
            return false;
        }
        let bridge = self.host.unified_mut();
        bridge.editor.track_external(&bridge.scene);
        bridge.editor.has_unseen_changes(&bridge.scene)
            && bridge.editor.absorb_external(&bridge.scene, "panel edit")
    }

    /// Run an editor command by name, exactly as an agent's `ed_<name>` tool would.
    pub fn run_command(&mut self, name: &str, args: Value) -> Result<Value, String> {
        if self.pie.active {
            return Err("stop play-in-editor before editing".into());
        }
        if self.gizmo.dragging {
            return Err("finish the drag first".into());
        }
        self.push_selection();
        self.record_panel_edits();
        let opened = (name == "project_open")
            .then(|| args.get("path").and_then(|p| p.as_str()).map(str::to_string))
            .flatten();
        let result = self.host.user_editor_command(name, args);
        // The command (an undo, say) may have changed the weather; that is not a new change
        // made through the session.
        self.forget_session_weather();
        self.pull_selection();
        self.outliner.sync_from_host(&self.host);
        if let (Some(path), true) = (opened, result.is_ok()) {
            self.chrome.remember_project(&path);
        }
        self.current_scene_path = match name {
            "scene_new" | "scene_open" | "scene_save" if result.is_ok() => {
                self.host.unified().scene_path.clone()
            }
            _ => self.current_scene_path.take(),
        };
        self.mark_force_resync();
        result
    }

    /// [`StudioApp::run_command`] for interactive use: the outcome goes to the status bar.
    pub fn command(&mut self, name: &str, args: Value) -> bool {
        match self.run_command(name, args) {
            Ok(_) => {
                self.status_message = aether_host::editor_commands::find(name)
                    .map_or_else(|| name.to_string(), |c| c.title.to_string());
                true
            }
            Err(e) => {
                self.status_message = e;
                false
            }
        }
    }

    fn history_step(&mut self, name: &str, label: &str) -> Result<bool, String> {
        if self.pie.active {
            self.status_message = format!("{label} disabled during PIE");
            return Ok(false);
        }
        if self.gizmo.dragging {
            return Ok(false);
        }
        let out = self.run_command(name, json!({}))?;
        let changed = out["applied"].as_u64().unwrap_or(0) > 0;
        if changed {
            self.status_message = label.to_string();
        }
        Ok(changed)
    }

    pub fn undo(&mut self) -> Result<bool, String> {
        self.history_step("undo", "Undo")
    }

    pub fn redo(&mut self) -> Result<bool, String> {
        self.history_step("redo", "Redo")
    }

    /// `true` the second time the same destructive request is made with unsaved changes.
    pub(crate) fn confirm_discard(&mut self, what: &'static str) -> bool {
        self.record_panel_edits();
        let armed = Some((what, self.host.unified().editor.change_serial));
        if !self.host.unified().editor.is_dirty() || self.discard_armed == armed {
            self.discard_armed = None;
            return true;
        }
        self.discard_armed = armed;
        self.status_message = format!("Unsaved changes. Choose {what} again to discard them.");
        false
    }

    /// Close the program. With unsaved changes the first request writes a recovery copy and asks
    /// again.
    pub fn request_quit(&mut self) -> bool {
        self.record_panel_edits();
        let armed = Some(("Close", self.host.unified().editor.change_serial));
        if self.host.unified().editor.is_dirty() && self.discard_armed != armed {
            let path = self.recovery_path();
            let saved = self.host.unified().save_aether_file(&path);
            self.discard_armed = armed;
            self.status_message = match saved {
                Ok(_) => format!(
                    "Unsaved changes (recovery copy: {}). Close again to quit.",
                    path.display()
                ),
                Err(e) => format!("Unsaved changes and no recovery copy ({e}). Close again."),
            };
            return false;
        }
        self.should_quit = true;
        true
    }

    pub fn recovery_path(&self) -> std::path::PathBuf {
        match &self.current_scene_path {
            Some(p) => p.with_extension("recovery.aether"),
            None => self.config.workspace_dir.join("unsaved.recovery.aether"),
        }
    }

    pub(crate) fn save_scene_shortcut(&mut self) {
        if self.current_scene_path.is_some() {
            let path = self.current_scene_path.clone();
            self.command("scene_save", json!({"path": path}));
        } else if let Err(e) = self.save_aether_dialog() {
            self.status_message = e;
        }
    }

    pub(crate) fn focus_selection(&mut self) {
        let Some(id) = self.outliner.primary_selection else {
            return;
        };
        let scene = &self.host.unified().scene;
        if let Some(entity) = scene.get(id) {
            let m = entity.world_matrix;
            let radius = entity
                .transform
                .scale
                .iter()
                .fold(0.5f32, |a, b| a.max(b.abs()));
            self.viewport
                .camera
                .focus_on_point([m[3][0], m[3][1], m[3][2]], radius * 1.5);
            self.mark_camera_dirty();
        }
    }

    pub fn toggle_space(&mut self) {
        self.gizmo.space = match self.gizmo.space {
            Space::World => Space::Local,
            Space::Local => Space::World,
        };
        self.status_message = format!("Gizmo space: {:?}", self.gizmo.space);
    }

    fn escape(&mut self) {
        if self.welcome_open() {
            self.chrome.welcome_done = true;
        } else if self.palette.open {
            self.palette.close();
        } else if self.chrome.focus {
            self.chrome.set_focus(false);
        } else if self.content.typing {
            self.content.typing = false;
        } else if self.details.is_typing() {
            self.details.cancel();
        } else if self.pie.active {
            let _ = self.exit_pie();
        } else if self.gizmo.dragging {
            let _ = self.gizmo.cancel_drag_esc(&mut self.host);
            self.status_message = "Drag cancelled".to_string();
            self.mark_force_resync();
        } else if self.box_select.take().is_none() {
            self.outliner.select_single(&mut self.host, None);
        }
    }

    /// Keyboard shortcuts for the keys that went down this frame.
    pub(crate) fn handle_shortcuts(&mut self, input: &UiInputState) {
        if input.just_pressed_keys.contains(&VK_ESCAPE) {
            self.escape();
            return;
        }
        let ctrl = input.ctrl || input.pressed_keys.contains(&VK_CONTROL);
        let shift = input.shift || input.pressed_keys.contains(&VK_SHIFT);
        if input.just_pressed_keys.contains(&VK_F11) {
            self.run_ui_action(crate::chrome::UiAction::ToggleFocus);
            return;
        }
        let palette_key = input.just_pressed_keys.contains(&key('P'))
            || input.just_pressed_keys.contains(&key('K'));
        if ctrl && palette_key && !self.pie.active {
            self.details.cancel();
            self.palette.show();
            return;
        }
        if self.pie.active
            || self.palette.open
            || self.details.is_typing()
            || self.text_input_focused
        {
            return;
        }
        let pressed: Vec<u32> = input.just_pressed_keys.iter().copied().collect();
        for vk in pressed {
            if ctrl {
                match vk {
                    v if v == key('Z') && shift => {
                        let _ = self.redo();
                    }
                    v if v == key('Z') => {
                        let _ = self.undo();
                    }
                    v if v == key('Y') => {
                        let _ = self.redo();
                    }
                    v if v == key('D') => {
                        self.command("duplicate", json!({}));
                    }
                    v if v == key('C') => {
                        self.command("copy", json!({}));
                    }
                    v if v == key('X') => {
                        self.command("cut", json!({}));
                    }
                    v if v == key('V') => {
                        self.command("paste", json!({}));
                    }
                    v if v == key('G') && shift => {
                        self.command("ungroup", json!({}));
                    }
                    v if v == key('G') => {
                        self.command("group", json!({}));
                    }
                    v if v == key('A') => {
                        self.command("select_all", json!({}));
                    }
                    v if v == key('S') => self.save_scene_shortcut(),
                    v if v == key('N') && self.confirm_discard("New") => {
                        self.command("scene_new", json!({"discard": true}));
                    }
                    _ => {}
                }
            } else if !input.right_down {
                // With the right button held, W, A, S and D fly the camera instead.
                match vk {
                    VK_DELETE => {
                        self.command("delete", json!({}));
                    }
                    v if v == key('W') => self.gizmo.set_mode(GizmoMode::Translate),
                    v if v == key('E') => self.gizmo.set_mode(GizmoMode::Rotate),
                    v if v == key('R') => self.gizmo.set_mode(GizmoMode::Scale),
                    v if v == key('X') => self.toggle_space(),
                    v if v == key('F') => self.focus_selection(),
                    _ => {}
                }
            }
        }
    }

    pub(crate) fn fly_camera(&mut self, input: &UiInputState, dt: f32) {
        if !input.right_down || self.pie.active {
            return;
        }
        let held = |c: char| f32::from(u8::from(input.pressed_keys.contains(&key(c))));
        let forward = held('W') - held('S');
        let right = held('D') - held('A');
        let up = held('E') - held('Q');
        if forward != 0.0 || right != 0.0 || up != 0.0 {
            let sprint = input.pressed_keys.contains(&VK_SHIFT);
            self.viewport
                .camera
                .fly_step(dt, forward, right, up, sprint);
            self.mark_camera_dirty();
        }
    }

    /// The box being dragged, if it has grown past a click.
    pub fn box_rect(&self, mouse: [f32; 2]) -> Option<Rect> {
        let start = self.box_select?;
        let (x0, x1) = (start[0].min(mouse[0]), start[0].max(mouse[0]));
        let (y0, y1) = (start[1].min(mouse[1]), start[1].max(mouse[1]));
        (x1 - x0 > BOX_THRESHOLD_PX || y1 - y0 > BOX_THRESHOLD_PX)
            .then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
    }

    /// Finish a box drag at `mouse` in window pixels.
    pub(crate) fn finish_box(&mut self, mouse: [f32; 2], extend: bool) {
        let rect = self.box_rect(mouse);
        self.box_select = None;
        let Some(rect) = rect else {
            return;
        };
        let (width, height) = self.viewport.current_size;
        let camera = self.viewport.camera.to_render_camera();
        {
            let view = &mut self.host.unified_mut().editor.view;
            view.eye = camera.eye;
            view.target = camera.target;
            view.up = camera.up;
            view.fovy_deg = camera.fovy_deg;
            view.znear = camera.znear;
            view.zfar = camera.zfar;
            view.width = width as f32;
            view.height = height as f32;
        }
        self.command(
            "select_box",
            json!({
                "x0": rect.x, "y0": rect.y, "x1": rect.right(), "y1": rect.bottom(),
                "mode": if extend { "add" } else { "replace" },
            }),
        );
        self.status_message = format!("Selected {}", self.outliner.selection.len());
    }

    fn window_handle(&self) -> isize {
        self.viewport
            .primary_window
            .as_ref()
            .map_or(0, crate::win32_shell::Win32Window::hwnd_raw)
    }

    /// Queue a background import into the open project.
    pub fn import_content(&mut self, source: &Path) -> Result<(), String> {
        self.content.submit(self.host.unified_mut(), source)?;
        self.content.active = true;
        self.content.last_status.clear();
        self.status_message = format!("Importing {}", source.display());
        Ok(())
    }

    pub(crate) fn import_content_dialog(&mut self) -> Result<(), String> {
        let hwnd = self.window_handle();
        match self
            .dialogs
            .open_file(hwnd, "Import into project", &FileFilter::content_files())?
        {
            Some(path) => self.import_content(&path),
            None => Ok(()),
        }
    }

    /// A file dropped on the window goes into the open project, if there is one.
    pub(crate) fn drop_into_project(
        &mut self,
        path: &Path,
        kind: DroppedAssetKind,
    ) -> Option<DropDispatchResult> {
        self.host.unified().content.root()?;
        ContentKind::of_path(path)?;
        let (ok, message) = match self.import_content(path) {
            Ok(()) => (true, self.status_message.clone()),
            Err(e) => (false, e),
        };
        Some(DropDispatchResult {
            path: path.display().to_string(),
            kind,
            imported_entities: 0,
            ok,
            message,
        })
    }

    pub(crate) fn tick_content(&mut self, dt: f32) {
        if self.pie.active {
            return;
        }
        for result in self.content.tick(self.host.unified_mut(), dt) {
            match result {
                Ok(entry) => {
                    self.status_message = format!("Imported {}", entry.name);
                    self.content.last_status = self.status_message.clone();
                    self.shipped_view.mark_dirty();
                    self.mark_force_resync();
                }
                Err(e) => {
                    self.status_message = format!("Import failed: {e}");
                    self.content.last_status = self.status_message.clone();
                }
            }
        }
    }

    pub(crate) fn content_action(&mut self, layout: &StudioLayout, action: BrowserAction) {
        self.content.last_status.clear();
        match action {
            BrowserAction::Noop => {}
            BrowserAction::ShowFiles => self.content.active = false,
            BrowserAction::OpenProject => {
                let hwnd = self.window_handle();
                match self.dialogs.pick_folder(hwnd, "Open project folder") {
                    Ok(Some(path)) => {
                        self.command("project_open", json!({"path": path}));
                    }
                    Ok(None) => {}
                    Err(e) => self.status_message = e,
                }
            }
            BrowserAction::Import => {
                if let Err(e) = self.import_content_dialog() {
                    self.status_message = e;
                }
            }
            BrowserAction::Reimport => {
                let stale = self.host.unified().content.stale();
                for id in &stale {
                    let source = self
                        .host
                        .unified()
                        .content
                        .get(id)
                        .map(|e| std::path::PathBuf::from(&e.source));
                    if let Some(Err(e)) = source.map(|s| self.import_content(&s)) {
                        self.status_message = e;
                    }
                }
                if stale.is_empty() {
                    self.status_message = "No source file has changed".to_string();
                }
            }
            BrowserAction::Place(asset) => {
                let v = layout.viewport;
                self.use_asset(layout, &asset, [v.x + v.w * 0.5, v.y + v.h * 0.5]);
            }
        }
    }

    /// Finish a drag out of the content browser at `mouse` in window pixels.
    pub(crate) fn finish_asset_drag(&mut self, layout: &StudioLayout, mouse: [f32; 2]) {
        let Some(drag) = self.content.drag.take() else {
            return;
        };
        if drag.moved(mouse) && layout.viewport.contains(mouse[0], mouse[1]) && !self.pie.active {
            self.use_asset(layout, &drag.asset, mouse);
        }
    }

    /// Where the ray through a window pixel meets the ground, or a point in front of the
    /// camera when it does not.
    pub fn drop_point(&self, window: (u32, u32), mouse: [f32; 2]) -> [f32; 3] {
        let camera = self.viewport.camera.to_render_camera();
        let eye = Vec3::from(camera.eye);
        let forward = (Vec3::from(camera.target) - eye).normalize_or_zero();
        let right = forward.cross(Vec3::from(camera.up)).normalize_or_zero();
        let up = right.cross(forward);
        // The picture covers the whole window; the panels are drawn over it.
        let (w, h) = (window.0.max(1), window.1.max(1));
        let x = mouse[0] / w as f32 * 2.0 - 1.0;
        let y = 1.0 - mouse[1] / h as f32 * 2.0;
        let tan = (camera.fovy_deg.to_radians() * 0.5).tan();
        let ray = (forward + right * x * tan * (w as f32 / h.max(1) as f32) + up * y * tan)
            .normalize_or_zero();
        if ray.y < -1e-3 && eye.y > 0.0 {
            let t = -eye.y / ray.y;
            if t < MAX_GROUND_DISTANCE_M {
                let p = eye + ray * t;
                return [p.x, 0.0, p.z];
            }
        }
        (eye + ray * PLACE_DISTANCE_M).into()
    }

    /// Place a mesh, put a texture on the object under the pointer, or set the sky.
    fn use_asset(&mut self, layout: &StudioLayout, asset: &str, mouse: [f32; 2]) {
        let Some(kind) = self.host.unified().content.get(asset).map(|e| e.kind) else {
            return;
        };
        match kind {
            ContentKind::Mesh => {
                let window = (layout.screen_width, layout.screen_height);
                let position = self.drop_point(window, mouse);
                self.command("asset_place", json!({"asset": asset, "position": position}));
            }
            ContentKind::Environment => {
                self.command("asset_environment", json!({"asset": asset}));
            }
            ContentKind::Texture => {
                let size = self.viewport.current_size;
                let picked =
                    window_to_output_pixel(mouse[0], mouse[1], layout.viewport, size, size)
                        .and_then(|[x, y]| {
                            let renderer = self.viewport.active_renderer_mut()?;
                            self.gizmo.pick_entity_at_pixel(renderer, x, y)
                        })
                        .or(self.outliner.primary_selection);
                let material = picked
                    .and_then(|id| self.host.unified().scene.get(id))
                    .and_then(|e| e.material);
                match material {
                    Some(m) => {
                        self.command(
                            "asset_texture",
                            json!({"material": m.0, "slot": "base_color", "asset": asset}),
                        );
                    }
                    None => {
                        self.status_message =
                            "Drop a texture on an object that has a material".to_string();
                    }
                }
            }
        }
    }
}
