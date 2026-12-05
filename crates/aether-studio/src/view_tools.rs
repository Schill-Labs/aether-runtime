//! Working with the editor view: saved camera views (bookmarks), piloting a camera object,
//! the grid overlay, snap settings, and placing objects on surfaces.

use crate::app::StudioApp;
use crate::console::{self, LogLevel};
use crate::prefs_panel::{checkbox, step_value, stepper, trim};
use crate::theme::{color, radius, type_scale};
use crate::ui::{Rect, StudioLayout};
use aether_core::world_doc::{EntityId, UnifiedScene};
use aether_editor::math::{euler_deg_from_quat, local_for_world, parent_world, world_aabb, world_matrix};
use aether_editor::ViewCamera;
use glam::{Mat4, Quat, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;

/// A saved editor view.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub fovy_deg: f32,
}

/// Remembers the camera to return to when a pilot session is cancelled.
#[derive(Clone, Debug, PartialEq)]
pub struct Pilot {
    pub entity: EntityId,
    pub name: String,
    pub before: crate::viewport::ViewportCamera,
}

pub const BOOKMARK_SLOTS: usize = 9;

fn ray_box(origin: Vec3, dir: Vec3, min: Vec3, max: Vec3) -> Option<(f32, Vec3)> {
    let inv = dir.recip();
    let t0 = (min - origin) * inv;
    let t1 = (max - origin) * inv;
    let near_v = t0.min(t1);
    let far_v = t0.max(t1);
    let near = near_v.max_element();
    let far = far_v.min_element();
    if far.is_nan() || far < near.max(0.0) || !near.is_finite() {
        return None;
    }
    // The face the ray enters through is the axis with the latest near time.
    let normal = if near_v.x >= near_v.y && near_v.x >= near_v.z {
        Vec3::new(-dir.x.signum(), 0.0, 0.0)
    } else if near_v.y >= near_v.z {
        Vec3::new(0.0, -dir.y.signum(), 0.0)
    } else {
        Vec3::new(0.0, 0.0, -dir.z.signum())
    };
    Some((near.max(0.0), normal))
}

/// The nearest visible surface a ray meets: its point and outward normal. Objects in
/// `exclude` (the thing being placed and its children) are ignored; the scene's ground
/// plane counts as a surface.
pub fn surface_hit(
    scene: &UnifiedScene,
    origin: Vec3,
    dir: Vec3,
    exclude: &[EntityId],
) -> Option<(Vec3, Vec3)> {
    let mut best: Option<(f32, Vec3)> = None;
    for e in scene.entities.values() {
        if !e.visible || e.tags.contains("root") || exclude.contains(&e.id) {
            continue;
        }
        if e.mesh.is_none() {
            continue;
        }
        // A child of an excluded object moves with it.
        let mut p = e.parent;
        let mut skip = false;
        while let Some(pid) = p {
            if exclude.contains(&pid) {
                skip = true;
                break;
            }
            p = scene.entities.get(&pid).and_then(|x| x.parent);
        }
        if skip {
            continue;
        }
        let (lo, hi) = world_aabb(e, world_matrix(scene, e.id));
        if let Some((t, n)) = ray_box(origin, dir, lo, hi) {
            if best.is_none_or(|(bt, _)| t < bt) {
                best = Some((t, n));
            }
        }
    }
    let ground = scene.ground_plane_y.unwrap_or(0.0);
    if dir.y < -1e-4 && origin.y > ground {
        let t = (ground - origin.y) / dir.y;
        if best.is_none_or(|(bt, _)| t < bt) {
            best = Some((t, Vec3::Y));
        }
    }
    best.map(|(t, n)| (origin + dir * t, n))
}

/// The lowest point of an entity's world bounds.
fn bottom_y(scene: &UnifiedScene, id: EntityId) -> Option<f32> {
    let e = scene.entities.get(&id)?;
    Some(world_aabb(e, world_matrix(scene, id)).0.y)
}

impl StudioApp {
    fn view_camera(&self) -> ViewCamera {
        let cam = self.viewport.camera.to_render_camera();
        let (w, h) = self.viewport.current_size;
        ViewCamera {
            eye: cam.eye,
            target: cam.target,
            up: cam.up,
            fovy_deg: cam.fovy_deg,
            znear: cam.znear,
            zfar: cam.zfar,
            width: w.max(1) as f32,
            height: h.max(1) as f32,
        }
    }

    /// Give the editor session the camera Studio is showing, so camera commands start from it.
    pub(crate) fn push_view(&mut self) {
        let view = self.view_camera();
        self.host.unified_mut().editor.view = view;
        self.pushed_view = Some(view);
    }

    /// If a command moved the session view (look through camera, frame selection), follow it.
    pub(crate) fn pull_view(&mut self) {
        let Some(pushed) = self.pushed_view.take() else {
            return;
        };
        let now = self.host.unified().editor.view;
        let moved = now.eye != pushed.eye || now.target != pushed.target || now.fovy_deg != pushed.fovy_deg;
        if moved {
            self.viewport.camera.set_eye_target(now.eye, now.target);
            self.viewport.camera.fovy_deg = now.fovy_deg;
            self.mark_camera_dirty();
        }
    }

    // ---- bookmarks ----

    fn bookmarks_file(&self) -> PathBuf {
        match &self.current_scene_path {
            Some(p) => p.with_extension("views.json"),
            None => self.config.workspace_dir.join("views.json"),
        }
    }

    /// Read the saved views of the open scene (called when it changes).
    pub(crate) fn load_bookmarks(&mut self) {
        let file = self.bookmarks_file();
        let loaded: Vec<Option<Bookmark>> = std::fs::read_to_string(&file)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        self.bookmarks = (0..BOOKMARK_SLOTS)
            .map(|i| loaded.get(i).cloned().flatten())
            .collect();
        self.bookmarks_file_loaded = Some(file);
    }

    fn ensure_bookmarks(&mut self) {
        if self.bookmarks_file_loaded.as_ref() != Some(&self.bookmarks_file()) {
            self.load_bookmarks();
        }
    }

    pub(crate) fn save_bookmarks(&mut self) {
        if self.bookmarks.iter().all(Option::is_none) {
            return;
        }
        let file = self.bookmarks_file();
        match serde_json::to_string_pretty(&self.bookmarks) {
            Ok(text) => {
                if let Err(e) = std::fs::write(&file, text) {
                    console::log(LogLevel::Error, format!("views not saved: {e}"));
                }
            }
            Err(e) => console::log(LogLevel::Error, format!("views not saved: {e}")),
        }
        self.bookmarks_file_loaded = Some(file);
    }

    /// Save the current view in slot `n` (1 to 9).
    pub fn bookmark_set(&mut self, n: usize) {
        self.ensure_bookmarks();
        let Some(slot) = n.checked_sub(1).filter(|i| *i < BOOKMARK_SLOTS) else {
            return;
        };
        let view = self.view_camera();
        self.bookmarks[slot] = Some(Bookmark { eye: view.eye, target: view.target, fovy_deg: view.fovy_deg });
        self.save_bookmarks();
        self.status_message = format!("Saved view {n}");
    }

    /// Go to the view saved in slot `n`.
    pub fn bookmark_goto(&mut self, n: usize) {
        self.ensure_bookmarks();
        let Some(slot) = n.checked_sub(1).filter(|i| *i < BOOKMARK_SLOTS) else {
            return;
        };
        match self.bookmarks[slot].clone() {
            Some(b) => {
                self.viewport.camera.set_eye_target(b.eye, b.target);
                self.viewport.camera.fovy_deg = b.fovy_deg;
                self.mark_camera_dirty();
                self.status_message = format!("View {n}");
            }
            None => self.status_message = format!("View {n} is empty (Ctrl+{n} saves one)"),
        }
    }

    // ---- pilot ----

    /// Look through the selected camera (or the active one); call again to keep the changes.
    pub fn pilot_toggle(&mut self) {
        if self.pilot.is_some() {
            self.pilot_eject(true);
            return;
        }
        let scene = &self.host.unified().scene;
        let target = self
            .outliner
            .primary_selection
            .filter(|id| scene.get(*id).is_some_and(|e| e.camera.is_some()))
            .or(scene.active_camera);
        let Some(id) = target else {
            self.status_message = "Select a camera to pilot".to_string();
            return;
        };
        let name = scene.get(id).map_or_else(String::new, |e| e.name.clone());
        let before = self.viewport.camera.clone();
        match self.run_command("view_from_camera", json!({"id": id})) {
            Ok(_) => {
                self.pilot = Some(Pilot { entity: id, name, before });
                self.status_message = "Piloting. Fly with the right mouse button; Shift+P keeps the view, Esc cancels".to_string();
            }
            Err(e) => self.status_message = e,
        }
    }

    /// Leave pilot mode. `commit` writes the view's position and direction to the camera in one
    /// undo step; otherwise the old view returns and nothing changes.
    pub fn pilot_eject(&mut self, commit: bool) {
        let Some(pilot) = self.pilot.take() else {
            return;
        };
        if !commit {
            self.viewport.camera = pilot.before;
            self.mark_camera_dirty();
            self.status_message = "Pilot cancelled".to_string();
            return;
        }
        let view = self.view_camera();
        let scene = &self.host.unified().scene;
        let world = glam::camera::rh::view::look_at_mat4(Vec3::from_array(view.eye), Vec3::from_array(view.target), Vec3::Y)
            .inverse();
        let (local, _) = local_for_world(parent_world(scene, pilot.entity), world);
        let rotation = euler_deg_from_quat(Quat::from_array(local.rotation).to_array());
        let commands = json!([
            {"name": "set", "args": {"ids": [pilot.entity], "field": "transform.translation", "value": local.translation}},
            {"name": "set", "args": {"ids": [pilot.entity], "field": "transform.rotation_deg", "value": rotation}},
        ]);
        match self.run_command("batch", json!({"commands": commands, "label": "Pilot camera"})) {
            Ok(_) => self.status_message = format!("{} moved to the view", pilot.name),
            Err(e) => self.status_message = e,
        }
    }

    // ---- placing on surfaces ----

    /// Put the selection on whatever is below it (another object or the ground).
    pub fn drop_to_floor(&mut self, align: bool) {
        let ids = self.outliner.selection.clone();
        if ids.is_empty() {
            self.status_message = "Select something to drop".to_string();
            return;
        }
        let mut commands = Vec::new();
        for &id in &ids {
            let scene = &self.host.unified().scene;
            let Some(e) = scene.get(id) else { continue };
            let w = world_matrix(scene, id);
            let (lo, hi) = world_aabb(e, w);
            let mut exclude = ids.clone();
            exclude.push(id);
            // Start a little inside the object so it does not hit itself.
            let origin = Vec3::new((lo.x + hi.x) * 0.5, lo.y + 0.01, (lo.z + hi.z) * 0.5);
            let Some((point, normal)) = surface_hit(scene, origin, Vec3::NEG_Y, &exclude) else {
                continue;
            };
            let dy = point.y - bottom_y(scene, id).unwrap_or(lo.y);
            let new_world_pos = Vec3::new(w.w_axis.x, w.w_axis.y + dy, w.w_axis.z);
            let mut world = w;
            world.w_axis = new_world_pos.extend(1.0);
            if align && normal.dot(Vec3::Y) < 0.999 {
                let (s, r, _) = w.to_scale_rotation_translation();
                let turn = Quat::from_rotation_arc(Vec3::Y, normal);
                world = Mat4::from_scale_rotation_translation(s, turn * r, new_world_pos);
            }
            let (local, _) = local_for_world(parent_world(scene, id), world);
            commands.push(json!({"name": "set", "args": {"ids": [id], "field": "transform.translation", "value": local.translation}}));
            if align {
                let rot = euler_deg_from_quat(local.rotation);
                commands.push(json!({"name": "set", "args": {"ids": [id], "field": "transform.rotation_deg", "value": rot}}));
            }
        }
        if commands.is_empty() {
            self.status_message = "Nothing below to drop onto".to_string();
            return;
        }
        match self.run_command("batch", json!({"commands": commands, "label": "Drop to floor"})) {
            Ok(_) => self.status_message = "Dropped to the surface below".to_string(),
            Err(e) => self.status_message = e,
        }
    }

    // ---- grid and snapping ----

    pub fn toggle_grid(&mut self) {
        self.prefs.show_grid = !self.prefs.show_grid;
        self.status_message = format!("Grid {}", if self.prefs.show_grid { "shown" } else { "hidden" });
    }

    pub fn toggle_snap(&mut self) {
        let on = self.gizmo.toggle_snap();
        self.prefs.snap_enabled = on;
        self.status_message = format!("Snapping {}", if on { "on" } else { "off" });
    }

    /// Copy preference values into the live controllers when they changed.
    pub(crate) fn apply_prefs(&mut self) {
        if self.prefs == self.prefs_applied {
            return;
        }
        let p = self.prefs.clone();
        self.gizmo.snap_enabled = p.snap_enabled;
        self.gizmo.translate_snap = p.snap_translate_m;
        self.gizmo.rotate_snap_deg = p.snap_rotate_deg;
        self.gizmo.scale_snap = p.snap_scale;
        self.viewport.camera.fly_speed = p.camera_speed;
        self.ui.ui_scale = p.ui_scale;
        self.keymap = crate::keymap::Keymap::from_overrides(&p.bindings);
        self.prefs_applied = p;
        self.mark_force_resync();
    }

    /// The preferences that follow what the user did with the toolbar this session.
    pub(crate) fn sync_prefs_from_controls(&mut self) {
        self.prefs.snap_enabled = self.gizmo.snap_enabled;
        self.prefs.snap_translate_m = self.gizmo.translate_snap;
        self.prefs.snap_rotate_deg = self.gizmo.rotate_snap_deg;
        self.prefs.snap_scale = self.gizmo.scale_snap;
    }

    /// Dots on the ground at grid spacing, fading with distance.
    pub(crate) fn draw_grid(&mut self, layout: &StudioLayout) {
        if !self.prefs.show_grid || self.pie.active || !layout.viewport.is_non_empty() {
            return;
        }
        let cam = self.view_camera();
        let vp = cam.view_proj();
        let ground = self.host.unified().scene.ground_plane_y.unwrap_or(0.0);
        let project = |p: Vec3| -> Option<[f32; 2]> {
            let c: Vec4 = vp * p.extend(1.0);
            if c.w <= cam.znear * 0.5 {
                return None;
            }
            Some([(c.x / c.w * 0.5 + 0.5) * cam.width, (0.5 - c.y / c.w * 0.5) * cam.height])
        };
        let base = if self.gizmo.translate_snap > 0.0 { self.gizmo.translate_snap } else { 1.0 };
        let centre = Vec3::from_array(self.viewport.camera.target);
        // Widen the spacing until neighbouring dots are at least 14 px apart.
        let mut step = base;
        for _ in 0..8 {
            let a = project(Vec3::new(centre.x, ground, centre.z));
            let b = project(Vec3::new(centre.x + step, ground, centre.z));
            let c = project(Vec3::new(centre.x, ground, centre.z + step));
            let gap = match (a, b, c) {
                (Some(a), Some(b), Some(c)) => {
                    ((b[0] - a[0]).hypot(b[1] - a[1])).min((c[0] - a[0]).hypot(c[1] - a[1]))
                }
                _ => 20.0,
            };
            if gap >= 14.0 {
                break;
            }
            step = step_value(step, true).max(step * 2.0);
        }
        let n = 22i32;
        let cx = (centre.x / step).round() as i32;
        let cz = (centre.z / step).round() as i32;
        let vp_rect = layout.viewport;
        self.ui.draw.set_clip(Some(vp_rect.clip_u32()));
        for ix in -n..=n {
            for iz in -n..=n {
                let (gx, gz) = ((cx + ix) as f32 * step, (cz + iz) as f32 * step);
                let Some([sx, sy]) = project(Vec3::new(gx, ground, gz)) else { continue };
                if !vp_rect.contains(sx, sy) {
                    continue;
                }
                let d = ((ix * ix + iz * iz) as f32).sqrt() / n as f32;
                let fade = (1.0 - d).clamp(0.0, 1.0);
                let on_x = cz + iz == 0;
                let on_z = cx + ix == 0;
                let (c, size) = if on_x {
                    ([0.95, 0.35, 0.35, 0.55 * fade + 0.15], 3.0)
                } else if on_z {
                    ([0.35, 0.55, 0.95, 0.55 * fade + 0.15], 3.0)
                } else {
                    ([0.85, 0.88, 0.95, 0.45 * fade], 2.0)
                };
                self.ui.draw.push_rect([sx - size * 0.5, sy - size * 0.5, size, size], c, color::CLEAR, 0.0, size * 0.5);
            }
        }
    }

    /// Jiggle chains, colliders and wind over the viewport (the "Show jiggle" preference).
    pub(crate) fn draw_jiggle(&mut self, layout: &StudioLayout, dt: f32) {
        if !self.prefs.show_jiggle || !layout.viewport.is_non_empty() {
            return;
        }
        let cam = self.view_camera();
        let vp = cam.view_proj();
        let eye = Vec3::from_array(cam.eye);
        let forward = (Vec3::from_array(cam.target) - eye).normalize_or_zero();
        let right = forward.cross(Vec3::from_array(cam.up)).normalize_or_zero();
        let scene = &self.host.unified().scene;
        self.jiggle_overlay.update(scene, dt.clamp(0.0, 0.1), eye);
        let weather = &scene.weather;
        let wind = (weather.wind_speed > 1.0e-3).then(|| {
            Vec3::new(
                weather.wind_direction_xz[0] * weather.wind_speed,
                0.0,
                weather.wind_direction_xz[1] * weather.wind_speed,
            )
        });
        let project = |p: Vec3| -> Option<[f32; 2]> {
            let c: Vec4 = vp * p.extend(1.0);
            if c.w <= cam.znear * 0.5 {
                return None;
            }
            Some([(c.x / c.w * 0.5 + 0.5) * cam.width, (0.5 - c.y / c.w * 0.5) * cam.height])
        };
        // (start, end, colour) in world space; rings as many short segments
        let mut segments: Vec<(Vec3, Vec3, [f32; 4])> = Vec::new();
        const CHAIN: [f32; 4] = [1.0, 0.62, 0.2, 0.95];
        const COLLIDER: [f32; 4] = [0.3, 0.85, 1.0, 0.85];
        const WIND: [f32; 4] = [0.6, 1.0, 0.6, 0.9];
        let up = right.cross(forward).normalize_or_zero();
        let ring = |out: &mut Vec<(Vec3, Vec3, [f32; 4])>, c: Vec3, r: f32| {
            let mut prev = c + right * r;
            for i in 1..=24 {
                let a = i as f32 / 24.0 * std::f32::consts::TAU;
                let p = c + right * (r * a.cos()) + up * (r * a.sin());
                out.push((prev, p, COLLIDER));
                prev = p;
            }
        };
        self.jiggle_overlay.for_each_prims(|_, prims| {
            let mut first_line = None;
            for prim in prims {
                match *prim {
                    aether_core::jiggle::JiggleDebugPrim::Line { a, b } => {
                        first_line.get_or_insert(a);
                        segments.push((a, b, CHAIN));
                    }
                    aether_core::jiggle::JiggleDebugPrim::Sphere { center, radius } => ring(&mut segments, center, radius),
                    aether_core::jiggle::JiggleDebugPrim::Capsule { a, b, radius } => {
                        ring(&mut segments, a, radius);
                        ring(&mut segments, b, radius);
                        segments.push((a + right * radius, b + right * radius, COLLIDER));
                        segments.push((a - right * radius, b - right * radius, COLLIDER));
                    }
                    aether_core::jiggle::JiggleDebugPrim::Plane { point, normal } => {
                        segments.push((point, point + normal * 0.2, COLLIDER));
                    }
                }
            }
            if let (Some(w), Some(root)) = (wind, first_line) {
                let tip = root + w.clamp_length_max(1.2) * 0.25;
                segments.push((root, tip, WIND));
            }
        });
        let vp_rect = layout.viewport;
        self.ui.draw.set_clip(Some(vp_rect.clip_u32()));
        for (a, b, c) in segments {
            let (Some(pa), Some(pb)) = (project(a), project(b)) else { continue };
            let len = (pb[0] - pa[0]).hypot(pb[1] - pa[1]);
            let n = ((len / 3.0).ceil() as usize).clamp(1, 240);
            for i in 0..=n {
                let t = i as f32 / n as f32;
                let (sx, sy) = (pa[0] + (pb[0] - pa[0]) * t, pa[1] + (pb[1] - pa[1]) * t);
                if vp_rect.contains(sx, sy) {
                    self.ui.draw.push_rect([sx - 1.25, sy - 1.25, 2.5, 2.5], c, color::CLEAR, 0.0, 1.25);
                }
            }
        }
    }

    /// The snap settings window under the toolbar's snap button.
    pub(crate) fn render_snap_menu(&mut self, layout: &StudioLayout) {
        if !self.snap_menu_open || !layout.viewport.is_non_empty() {
            return;
        }
        let anchor = self
            .ui
            .hit_regions
            .iter()
            .find(|r| r.id == "tb.snap_menu")
            .map(|r| r.rect)
            .unwrap_or(Rect::new(layout.viewport.x + 8.0, layout.viewport.y, 20.0, 20.0));
        let vp = layout.viewport;
        let (w, h) = (264.0f32.min(vp.w - 8.0), 176.0f32.min(vp.h - 8.0));
        let x = anchor.x.clamp(vp.x + 4.0, (vp.right() - w - 4.0).max(vp.x));
        let pop = Rect::new(x, vp.y + 6.0, w, h);
        let input = &self.ui.input;
        if input.left_clicked && !pop.contains(input.mouse_x, input.mouse_y) && !anchor.contains(input.mouse_x, input.mouse_y) {
            self.snap_menu_open = false;
            return;
        }
        self.ui.draw.set_clip(None);
        self.ui.hit_regions.retain(|r| r.rect.intersect(&pop).is_none() || r.id == "tb.snap_menu");
        self.ui.draw.push_rect([pop.x, pop.y, pop.w, pop.h], color::SURFACE_1, color::SEPARATOR, 1.0, radius::MD);
        let body = self.ui.ui_scale * type_scale::BODY;
        self.ui.draw.push_text(pop.x + 12.0, pop.y + 10.0, self.ui.ui_scale * type_scale::TITLE, color::TEXT, "Snapping and grid");
        let mut y = pop.y + 36.0;
        let mut changed = false;
        let on = self.gizmo.snap_enabled;
        self.ui.draw.push_text(pop.x + 12.0, y + 5.0, body, color::TEXT, "Snap on");
        if checkbox(&mut self.ui, "snap.on", Rect::new(pop.right() - 36.0, y, 24.0, 24.0), on) {
            self.toggle_snap();
        }
        y += 28.0;
        let grid = self.prefs.show_grid;
        self.ui.draw.push_text(pop.x + 12.0, y + 5.0, body, color::TEXT, "Show grid");
        if checkbox(&mut self.ui, "snap.grid", Rect::new(pop.right() - 36.0, y, 24.0, 24.0), grid) {
            self.toggle_grid();
        }
        y += 28.0;
        let rows: [(&str, &str, String); 3] = [
            ("snap.move", "Grid step", format!("{} m", trim(self.gizmo.translate_snap))),
            ("snap.rotate", "Angle step", format!("{} deg", trim(self.gizmo.rotate_snap_deg))),
            ("snap.scale", "Scale step", trim(self.gizmo.scale_snap)),
        ];
        for (id, label, text) in rows {
            self.ui.draw.push_text(pop.x + 12.0, y + 5.0, body, color::TEXT, label);
            let r = Rect::new(pop.right() - 142.0, y, 130.0, 24.0);
            let (dec, inc) = stepper(&mut self.ui, id, r, &text);
            if dec || inc {
                let up = inc;
                match id {
                    "snap.move" => self.gizmo.translate_snap = step_value(self.gizmo.translate_snap, up),
                    "snap.rotate" => {
                        self.gizmo.rotate_snap_deg = if up { self.gizmo.rotate_snap_deg + 5.0 } else { (self.gizmo.rotate_snap_deg - 5.0).max(1.0) };
                    }
                    _ => self.gizmo.scale_snap = step_value(self.gizmo.scale_snap, up),
                }
                changed = true;
            }
            y += 28.0;
        }
        if changed {
            // The editor session keeps the same numbers, so commands and the gizmo agree.
            let s = json!({
                "enabled": self.gizmo.snap_enabled,
                "translate_m": self.gizmo.translate_snap,
                "rotate_deg": self.gizmo.rotate_snap_deg,
                "scale": self.gizmo.scale_snap,
            });
            let _ = self.run_command("snap_set", s);
        }
    }
}
