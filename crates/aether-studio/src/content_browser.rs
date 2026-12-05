//! Content browser: the project's assets with thumbnails, search, background import with
//! progress, automatic reimport when a source file changes, and drag into the viewport.

use crate::chrome_ui::fit_text;
use crate::theme::{color, draw_icon, radius, space, type_scale, ButtonKind, Icon};
use crate::ui::{PanelId, Rect, UiBuilder};
use crate::ui_renderer::{UiDrawList, THUMB_PX, THUMB_SLOTS};
use aether_host::asset_import::DecodedImage;
use aether_host::content::{ContentEntry, ContentKind, ImportQueue, JobStatus};
use aether_host::editor_commands;
use aether_host::UnifiedBridge;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const TILE_W: f32 = 104.0;
const BAR_H: f32 = 22.0;
const JOB_H: f32 = 16.0;
const STALE_CHECK_S: f32 = 1.0;
pub const DRAG_THRESHOLD_PX: f32 = 4.0;

/// A tile being dragged out of the browser.
#[derive(Clone, Debug)]
pub struct AssetDrag {
    pub asset: String,
    pub name: String,
    pub start: [f32; 2],
}

impl AssetDrag {
    pub fn moved(&self, mouse: [f32; 2]) -> bool {
        (mouse[0] - self.start[0]).abs() > DRAG_THRESHOLD_PX
            || (mouse[1] - self.start[1]).abs() > DRAG_THRESHOLD_PX
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowserAction {
    ShowFiles,
    OpenProject,
    Import,
    Reimport,
    /// Put the selected asset in front of the camera.
    Place(String),
    /// Internal: a toggle that needs no outside work.
    Noop,
}

type Stamp = Option<(u64, SystemTime)>;

fn stamp(path: &Path) -> Stamp {
    let m = fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

struct Pending {
    content_dir: PathBuf,
    source: PathBuf,
}

#[derive(Default)]
pub struct ContentBrowser {
    /// Showing project content instead of the workspace file list.
    pub active: bool,
    pub query: String,
    pub typing: bool,
    pub kind: Option<ContentKind>,
    /// The folder shown, below `Content/`; empty for all of it.
    pub folder: String,
    /// Tile width in pixels.
    pub tile: f32,
    pub selected: Option<String>,
    pub drag: Option<AssetDrag>,
    /// First visible row of tiles.
    pub scroll: usize,
    pub manual_reimport_only: bool,
    pub last_status: String,
    queue: ImportQueue,
    pending: HashMap<u64, Pending>,
    /// Sources that failed to reimport, left alone until they change again.
    failed: HashMap<PathBuf, Stamp>,
    since_check: f32,
    /// Asset id to (thumbnail slot, revision drawn there).
    slots: HashMap<String, (usize, u32)>,
}

/// Fit an image into a square thumbnail, centred, keeping its proportions.
fn letterbox(image: &DecodedImage) -> Vec<u8> {
    let side = THUMB_PX as usize;
    let mut out = vec![0u8; side * side * 4];
    let (w, h) = (image.width as usize, image.height as usize);
    if w == 0 || h == 0 {
        return out;
    }
    let scale = side as f32 / w.max(h) as f32;
    let (dw, dh) = (
        ((w as f32 * scale) as usize).clamp(1, side),
        ((h as f32 * scale) as usize).clamp(1, side),
    );
    let (ox, oy) = ((side - dw) / 2, (side - dh) / 2);
    for y in 0..dh {
        let sy = (y * h / dh).min(h - 1);
        for x in 0..dw {
            let sx = (x * w / dw).min(w - 1);
            let from = (sy * w + sx) * 4;
            let to = ((oy + y) * side + ox + x) * 4;
            out[to..to + 4].copy_from_slice(&image.rgba[from..from + 4]);
        }
    }
    out
}

fn describe(e: &ContentEntry) -> String {
    let mut text = match e.kind {
        ContentKind::Mesh => format!("{}: mesh, {} triangles", e.name, e.triangles),
        _ => format!("{}: {}, {}x{}", e.name, e.kind.as_str(), e.width, e.height),
    };
    if let Some(note) = e.notes.first() {
        text.push_str(" - ");
        text.push_str(note);
    }
    text
}

impl ContentBrowser {
    /// A browser that opens on the project's content.
    pub fn new() -> Self {
        Self {
            active: true,
            ..Self::default()
        }
    }

    /// Start importing `source` on a worker thread.
    pub fn submit(&mut self, bridge: &mut UnifiedBridge, source: &Path) -> Result<(), String> {
        let request = bridge.content.plan(source)?;
        let pending = Pending {
            content_dir: request.content_dir.clone(),
            source: request.source.clone(),
        };
        let job = self.queue.submit(request);
        self.pending.insert(job, pending);
        Ok(())
    }

    pub fn pending(&self) -> usize {
        self.queue.pending()
    }

    pub fn jobs(&self) -> Vec<JobStatus> {
        self.queue.status()
    }

    /// Collect finished imports and queue reimports for changed sources. Never waits.
    pub fn tick(
        &mut self,
        bridge: &mut UnifiedBridge,
        dt: f32,
    ) -> Vec<Result<ContentEntry, String>> {
        let mut out = Vec::new();
        for done in self.queue.poll() {
            let Some(pending) = self.pending.remove(&done.job) else {
                continue;
            };
            let same_project = bridge
                .content
                .content_dir()
                .is_ok_and(|d| d == pending.content_dir);
            let result = if !same_project {
                Err(format!(
                    "{}: the project changed while it was importing; import it again",
                    done.id
                ))
            } else {
                done.result
                    .and_then(|p| editor_commands::commit_import(bridge, p))
                    .map_err(|e| format!("{}: {e}", done.id))
            };
            match &result {
                Ok(_) => {
                    self.failed.remove(&pending.source);
                }
                Err(_) => {
                    if same_project {
                        bridge.content.release(&done.id);
                    }
                    self.failed
                        .insert(pending.source.clone(), stamp(&pending.source));
                }
            }
            out.push(result);
        }

        self.since_check += dt;
        if !self.manual_reimport_only && self.since_check >= STALE_CHECK_S {
            self.since_check = 0.0;
            for id in bridge.content.stale() {
                let Some(source) = bridge.content.get(&id).map(|e| PathBuf::from(&e.source)) else {
                    continue;
                };
                let busy = self.pending.values().any(|p| p.source == source);
                let broken = self.failed.get(&source) == Some(&stamp(&source));
                if !busy && !broken {
                    if let Err(e) = self.submit(bridge, &source) {
                        out.push(Err(e));
                    }
                }
            }
        }
        out
    }

    pub fn wheel(&mut self, delta: f32) {
        if delta > 0.0 {
            self.scroll = self.scroll.saturating_sub(1);
        } else if delta < 0.0 {
            self.scroll += 1;
        }
    }

    fn type_into_query(&mut self, ui: &UiBuilder) {
        let before = self.query.len();
        self.query
            .extend(ui.input.typed_chars.iter().filter(|c| !c.is_control()));
        if ui.input.backspace {
            self.query.pop();
        }
        if ui.input.enter {
            self.typing = false;
        }
        if before != self.query.len() {
            self.scroll = 0;
        }
    }

    /// The slot holding this entry's thumbnail, uploading it if needed.
    fn thumbnail_slot(
        &mut self,
        ui: &mut UiBuilder,
        bridge: &UnifiedBridge,
        entry: &ContentEntry,
        visible: &[ContentEntry],
    ) -> Option<usize> {
        if let Some(&(slot, revision)) = self.slots.get(&entry.id) {
            if revision == entry.revision {
                return Some(slot);
            }
        }
        let slot = match self.slots.get(&entry.id) {
            Some(&(slot, _)) => slot,
            None => {
                let used: Vec<usize> = self.slots.values().map(|v| v.0).collect();
                match (0..THUMB_SLOTS).find(|s| !used.contains(s)) {
                    Some(free) => free,
                    None => {
                        let gone = self
                            .slots
                            .keys()
                            .find(|id| !visible.iter().any(|e| &e.id == *id))?
                            .clone();
                        self.slots.remove(&gone)?.0
                    }
                }
            }
        };
        let image = bridge.content.thumbnail(&entry.id)?;
        ui.draw.set_thumbnail(slot, letterbox(&image));
        self.slots.insert(entry.id.clone(), (slot, entry.revision));
        Some(slot)
    }

    pub fn render(
        &mut self,
        ui: &mut UiBuilder,
        bridge: &UnifiedBridge,
        bounds: Rect,
        read_only: bool,
    ) -> Option<BrowserAction> {
        let content = ui.panel_frame(PanelId::AssetBrowser, bounds, Some("Content Browser"));
        if !content.is_non_empty() || content.h < BAR_H {
            return None;
        }
        let mut action = None;
        if ui.input.left_clicked {
            self.typing = false;
        }
        if self.tile < 56.0 {
            self.tile = TILE_W;
        }
        let scale = ui.ui_scale * type_scale::BODY;
        let cap = ui.ui_scale * type_scale::CAPTION;
        let all: Vec<ContentEntry> = bridge
            .content
            .search("", None)
            .into_iter()
            .cloned()
            .collect();

        // Import notes are problems: they go to the Console's problems list.
        for e in &all {
            for note in &e.notes {
                crate::console::log_once(
                    &format!("note:{}:{note}", e.id),
                    crate::console::LogLevel::Warn,
                    format!("{}: {note}", e.name),
                );
            }
        }

        // Row 1: breadcrumb on the left, actions on the right.
        let bar_h = 26.0;
        let mut right = content.right();
        let actions: [(&str, &str, Option<Icon>, bool); 5] = [
            ("content.files", "Workspace files", Some(Icon::File), false),
            ("content.auto", "Auto reimport", None, !self.manual_reimport_only),
            ("content.reimport", "Reimport", None, false),
            ("content.project", "Open project", Some(Icon::Open), false),
            ("content.import", "Import", Some(Icon::Import), false),
        ];
        let mut widths = Vec::new();
        for (_, label, icon, _) in actions {
            let w = UiDrawList::measure_text_width(label, scale) + 22.0 + if icon.is_some() { 20.0 } else { 0.0 };
            widths.push(w);
        }
        let left_edge = content.x + 200.0;
        for (i, (id, label, icon, on)) in actions.into_iter().enumerate().rev() {
            let w = widths[i];
            right -= w;
            if right < left_edge {
                break;
            }
            let kind = if id == "content.import" { ButtonKind::Primary } else { ButtonKind::Normal };
            let kind = if kind == ButtonKind::Primary { ButtonKind::Normal } else { kind };
            let on = on && id == "content.auto";
            if ui.button_styled(
                PanelId::AssetBrowser,
                id,
                Rect::new(right, content.y, w, bar_h),
                label,
                on,
                kind,
                icon,
            ) && (!read_only || id == "content.files")
            {
                action = Some(match id {
                    "content.files" => BrowserAction::ShowFiles,
                    "content.project" => BrowserAction::OpenProject,
                    "content.import" => BrowserAction::Import,
                    "content.reimport" => BrowserAction::Reimport,
                    _ => {
                        self.manual_reimport_only = !self.manual_reimport_only;
                        BrowserAction::Noop
                    }
                });
            }
            right -= space::XS;
        }
        if action == Some(BrowserAction::Noop) {
            action = None;
        }
        let root_name = bridge
            .content
            .root()
            .and_then(|r| r.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_else(|| "No project".to_string());
        let mut crumbs = vec![root_name, "Content".to_string()];
        if !self.folder.is_empty() {
            crumbs.extend(self.folder.split('/').map(str::to_string));
        }
        let mut cx = content.x;
        draw_icon(
            &mut ui.draw,
            [cx, content.y + 5.0, 16.0, 16.0],
            color::TEXT_MUTED,
            Icon::Folder,
        );
        cx += 22.0;
        let last = crumbs.len() - 1;
        for (i, c) in crumbs.iter().enumerate() {
            let text = fit_text(c, scale, 120.0);
            let w = UiDrawList::measure_text_width(&text, scale);
            if cx + w > left_edge {
                break;
            }
            // Clicking a crumb below the root opens that folder.
            let target: Option<String> = match i {
                0 | 1 => Some(String::new()),
                _ => Some(crumbs[2..=i].join("/")),
            };
            let (_, clicked) = ui.hit(
                PanelId::AssetBrowser,
                &format!("content.crumb.{i}"),
                Rect::new(cx - 2.0, content.y + 2.0, w + 4.0, bar_h - 4.0),
            );
            ui.draw.push_text(
                cx,
                content.y + 6.0,
                scale,
                if i == last { color::TEXT } else { color::TEXT_MUTED },
                &text,
            );
            if clicked {
                if let Some(t) = target {
                    self.folder = t;
                    self.scroll = 0;
                }
            }
            cx += w;
            if i != last {
                draw_icon(
                    &mut ui.draw,
                    [cx + 2.0, content.y + 7.0, 12.0, 12.0],
                    color::TEXT_DISABLED,
                    Icon::ChevronRight,
                );
                cx += 18.0;
            }
        }

        // Row 2: type chips, search, size slider.
        let row2 = content.y + bar_h + space::SM;
        let count_of = |k: Option<ContentKind>| all.iter().filter(|e| k.is_none_or(|k| e.kind == k)).count();
        let mut x = content.x;
        let chips: [(&str, &str, Option<ContentKind>); 4] = [
            ("content.kind.all", "All", None),
            ("content.kind.mesh", "Meshes", Some(ContentKind::Mesh)),
            ("content.kind.texture", "Textures", Some(ContentKind::Texture)),
            ("content.kind.environment", "Environments", Some(ContentKind::Environment)),
        ];
        for (id, name, k) in chips {
            let label = format!("{name} {}", count_of(k));
            let w = UiDrawList::measure_text_width(&label, scale) + 22.0;
            if x + w > content.right() - 330.0 {
                break;
            }
            if ui.button_styled(
                PanelId::AssetBrowser,
                id,
                Rect::new(x, row2, w, 24.0),
                &label,
                self.kind == k,
                ButtonKind::Ghost,
                None,
            ) {
                self.kind = k;
                self.scroll = 0;
            }
            x += w + 2.0;
        }
        // Size slider at the far right, search before it.
        let slider = Rect::new(content.right() - 120.0, row2, 120.0, 24.0);
        let track = Rect::new(slider.x + 28.0, slider.y + 10.0, slider.w - 36.0, 4.0);
        draw_icon(
            &mut ui.draw,
            [slider.x + 4.0, slider.y + 5.0, 14.0, 14.0],
            color::TEXT_MUTED,
            Icon::Image,
        );
        let (_, _) = ui.hit(PanelId::AssetBrowser, "content.size", Rect::new(track.x - 4.0, slider.y, track.w + 8.0, slider.h));
        let over = Rect::new(track.x - 4.0, slider.y, track.w + 8.0, slider.h)
            .contains(ui.input.mouse_x, ui.input.mouse_y);
        if over && ui.input.left_down {
            let f = ((ui.input.mouse_x - track.x) / track.w).clamp(0.0, 1.0);
            self.tile = 64.0 + f * 96.0;
        }
        let f = ((self.tile - 64.0) / 96.0).clamp(0.0, 1.0);
        ui.draw.push_rect([track.x, track.y, track.w, track.h], color::SURFACE_2, color::CLEAR, 0.0, 2.0);
        ui.draw.push_rect([track.x, track.y, track.w * f, track.h], color::ACCENT, color::CLEAR, 0.0, 2.0);
        ui.draw.push_rect(
            [track.x + track.w * f - 6.0, track.y - 4.0, 12.0, 12.0],
            color::TEXT,
            color::CLEAR,
            0.0,
            6.0,
        );
        let search_x = x + space::SM;
        let search_w = (slider.x - space::SM - search_x).clamp(0.0, 260.0);
        if search_w >= 70.0
            && ui.text_field(
                PanelId::AssetBrowser,
                "content.search",
                Rect::new(slider.x - space::SM - search_w, row2, search_w, 24.0),
                &self.query,
                "Search content",
                self.typing,
            )
        {
            self.typing = true;
        }
        if self.typing {
            self.type_into_query(ui);
        }

        let jobs = self.queue.status();
        let job_rows = jobs.len().min(3);
        let footer = JOB_H * (job_rows as f32 + 1.0);
        let body_y = row2 + 24.0 + space::SM;
        let body_h = (content.bottom() - footer - body_y).max(0.0);

        // Folder tree on the left.
        let tree_w = if content.w > 520.0 { 150.0 } else { 0.0 };
        if tree_w > 0.0 && body_h > 24.0 {
            ui.draw.push_rect(
                [content.x, body_y, tree_w, body_h],
                color::SURFACE_0,
                color::CLEAR,
                0.0,
                radius::SM,
            );
            let mut folders: Vec<(String, usize)> = Vec::new();
            for e in &all {
                if let Some((dir, _)) = e.id.rsplit_once('/') {
                    let mut path = String::new();
                    for part in dir.split('/') {
                        if !path.is_empty() {
                            path.push('/');
                        }
                        path.push_str(part);
                        match folders.iter_mut().find(|(p, _)| *p == path) {
                            Some(f) => f.1 += 1,
                            None => folders.push((path.clone(), 1)),
                        }
                    }
                }
            }
            folders.sort();
            let mut rows: Vec<(String, String, usize, usize)> =
                vec![(String::new(), "All content".to_string(), all.len(), 0)];
            for (p, n) in folders {
                let depth = p.matches('/').count() + 1;
                let name = p.rsplit('/').next().unwrap_or(&p).to_string();
                rows.push((p, name, n, depth));
            }
            let mut ty = body_y + 4.0;
            for (i, (path, name, n, depth)) in rows.iter().enumerate() {
                if ty + 24.0 > body_y + body_h {
                    break;
                }
                let rect = Rect::new(content.x + 4.0, ty, tree_w - 8.0, 22.0);
                let on = self.folder == *path;
                let (hover, clicked) =
                    ui.hit(PanelId::AssetBrowser, &format!("content.folder.{i}"), rect);
                if on || hover {
                    ui.draw.push_rect(
                        [rect.x, rect.y, rect.w, rect.h],
                        if on { color::ACCENT_SOFT } else { [1.0, 1.0, 1.0, 0.05] },
                        color::CLEAR,
                        0.0,
                        radius::SM,
                    );
                }
                let ix = rect.x + 4.0 + *depth as f32 * 10.0;
                draw_icon(
                    &mut ui.draw,
                    [ix, rect.y + 4.0, 14.0, 14.0],
                    if on { color::ACCENT_HOVER } else { color::TEXT_MUTED },
                    Icon::Folder,
                );
                let label = format!("{name}  {n}");
                ui.draw.push_text(
                    ix + 20.0,
                    rect.y + 5.0,
                    cap,
                    if on { color::TEXT } else { color::TEXT_MUTED },
                    &fit_text(&label, cap, rect.right() - ix - 22.0),
                );
                if clicked {
                    self.folder = path.clone();
                    self.scroll = 0;
                }
                ty += 24.0;
            }
        }
        let grid = Rect::new(
            content.x + if tree_w > 0.0 { tree_w + space::SM } else { 0.0 },
            body_y,
            content.w - if tree_w > 0.0 { tree_w + space::SM } else { 0.0 },
            body_h,
        );

        let found: Vec<ContentEntry> = bridge
            .content
            .search(&self.query, self.kind)
            .into_iter()
            .filter(|e| {
                self.folder.is_empty()
                    || e.id
                        .rsplit_once('/')
                        .is_some_and(|(d, _)| d == self.folder || d.starts_with(&format!("{}/", self.folder)))
            })
            .cloned()
            .collect();
        if bridge.content.root().is_none() {
            empty_state(ui, grid, "No project open", "Choose Open project and pick a folder, or start from the welcome screen.");
        } else if found.is_empty() {
            let (a, b) = if bridge.content.is_empty() {
                ("This project has no assets yet", "Import files, or drop them on the window.")
            } else {
                ("Nothing matches", "Try another folder, type or search.")
            };
            empty_state(ui, grid, a, b);
        }
        let tile_w = self.tile;
        let thumb = tile_w - 20.0;
        let tile_h = thumb + 38.0;
        let columns = ((grid.w / (tile_w + 6.0)).floor() as usize).max(1);
        let rows = ((grid.h / (tile_h + 6.0)).floor() as usize).max(1);
        self.scroll = self
            .scroll
            .min(found.len().div_ceil(columns).saturating_sub(1));
        let visible: Vec<ContentEntry> = found
            .iter()
            .skip(self.scroll * columns)
            .take((rows * columns).min(THUMB_SLOTS))
            .cloned()
            .collect();
        for (i, entry) in visible.iter().enumerate() {
            let rect = Rect::new(
                grid.x + (i % columns) as f32 * (tile_w + 6.0),
                grid.y + (i / columns) as f32 * (tile_h + 6.0),
                tile_w,
                tile_h.min(grid.h),
            );
            if rect.right() > grid.right() + 0.5 || rect.h < 20.0 {
                continue;
            }
            let selected = self.selected.as_deref() == Some(entry.id.as_str());
            let (hover, clicked) = ui.hit(
                PanelId::AssetBrowser,
                &format!("content.item.{}", entry.id),
                rect,
            );
            ui.draw.push_rect(
                [rect.x, rect.y, rect.w, rect.h],
                if selected { color::ACCENT_SOFT } else if hover { color::SURFACE_HOVER } else { color::SURFACE_2 },
                if selected { color::ACCENT } else { color::CLEAR },
                1.0,
                radius::MD,
            );
            if clicked && !read_only {
                self.selected = Some(entry.id.clone());
                self.drag = Some(AssetDrag {
                    asset: entry.id.clone(),
                    name: entry.name.clone(),
                    start: [ui.input.mouse_x, ui.input.mouse_y],
                });
            }
            let picture = (rect.h - 36.0).min(thumb).max(8.0);
            let pr = Rect::new(rect.x + (rect.w - picture) * 0.5, rect.y + 6.0, picture, picture);
            match self.thumbnail_slot(ui, bridge, entry, &visible) {
                Some(slot) => ui.draw.push_thumbnail([pr.x, pr.y, pr.w, pr.h], slot),
                None => draw_icon(
                    &mut ui.draw,
                    [pr.x + pr.w * 0.25, pr.y + pr.h * 0.25, pr.w * 0.5, pr.h * 0.5],
                    color::TEXT_MUTED,
                    match entry.kind {
                        ContentKind::Mesh => Icon::Mesh,
                        _ => Icon::Image,
                    },
                ),
            }
            ui.draw.push_text(
                rect.x + 6.0,
                rect.bottom() - 28.0,
                cap,
                color::TEXT,
                &fit_text(&entry.name, cap, rect.w - 12.0),
            );
            // Same name elsewhere: say which folder this one is in.
            let dup = found.iter().filter(|o| o.name == entry.name).count() > 1;
            let sub = if dup {
                entry.id.rsplit_once('/').map_or("(root)", |(d, _)| d).to_string()
            } else {
                entry.kind.as_str().to_string()
            };
            ui.draw.push_text(
                rect.x + 6.0,
                rect.bottom() - 15.0,
                cap,
                if dup { color::WARN } else { color::TEXT_DISABLED },
                &fit_text(&sub, cap, rect.w - 12.0),
            );
        }
        if self.selected.is_some() {
            let place = Rect::new(content.right() - 70.0, content.bottom() - footer, 70.0, JOB_H);
            if footer >= JOB_H
                && ui.button_styled(
                    PanelId::AssetBrowser,
                    "content.place",
                    place,
                    "Place",
                    false,
                    ButtonKind::Normal,
                    None,
                )
                && !read_only
            {
                action = self.selected.clone().map(BrowserAction::Place);
            }
        }

        let mut y = content.bottom() - footer;
        for job in jobs.iter().take(job_rows) {
            let bar = Rect::new(content.x, y + 1.0, content.w.min(320.0), JOB_H - 2.0);
            ui.draw.push_rect(
                [bar.x, bar.y, bar.w * job.fraction.clamp(0.0, 1.0), bar.h],
                ui.palette.bg_button_active,
                [0.0; 4],
                0.0,
                2.0,
            );
            ui.label(
                bar.x + 4.0,
                bar.y,
                ui.palette.text_primary,
                &format!("{:>3.0}% {} ({})", job.fraction * 100.0, job.id, job.stage),
            );
            y += JOB_H;
        }
        let note = self
            .selected
            .as_deref()
            .and_then(|id| bridge.content.get(id))
            .map(describe)
            .unwrap_or_default();
        let status = if jobs.len() > job_rows {
            format!("{} more imports queued", jobs.len() - job_rows)
        } else if self.last_status.is_empty() {
            note
        } else {
            self.last_status.clone()
        };
        ui.draw.push_text(
            content.x,
            y + 2.0,
            cap,
            color::TEXT_MUTED,
            &fit_text(&status, cap, content.w - 80.0),
        );
        action
    }
}

/// A centred "nothing here" message with an icon.
fn empty_state(ui: &mut UiBuilder, area: Rect, title: &str, hint: &str) {
    let scale = ui.ui_scale * type_scale::BODY;
    let cap = ui.ui_scale * type_scale::CAPTION;
    let cx = area.x + area.w * 0.5;
    let cy = area.y + area.h * 0.5 - 30.0;
    draw_icon(&mut ui.draw, [cx - 16.0, cy - 8.0, 32.0, 32.0], color::TEXT_DISABLED, Icon::Folder);
    let tw = UiDrawList::measure_text_width(title, scale);
    ui.draw.push_text(cx - tw * 0.5, cy + 30.0, scale, color::TEXT, title);
    let hint = fit_text(hint, cap, area.w - 16.0);
    let hw = UiDrawList::measure_text_width(&hint, cap);
    ui.draw.push_text(cx - hw * 0.5, cy + 50.0, cap, color::TEXT_MUTED, &hint);
}
