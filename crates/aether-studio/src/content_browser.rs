//! Content browser: the project's assets with thumbnails, search, background import with
//! progress, automatic reimport when a source file changes, and drag into the viewport.

use crate::ui::{PanelId, Rect, UiBuilder};
use crate::ui_renderer::{THUMB_PX, THUMB_SLOTS};
use aether_host::asset_import::DecodedImage;
use aether_host::content::{ContentEntry, ContentKind, ImportQueue, JobStatus};
use aether_host::editor_commands;
use aether_host::UnifiedBridge;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const TILE_W: f32 = 92.0;
const THUMB: f32 = 64.0;
const TILE_H: f32 = THUMB + 22.0;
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

fn fit_text(text: &str, width: f32) -> String {
    let mut out = text.to_string();
    while !out.is_empty() && crate::ui_renderer::UiDrawList::measure_text_width(&out, 0.8) > width {
        out.pop();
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

    fn next_kind(&mut self) {
        self.kind = match self.kind {
            None => Some(ContentKind::Mesh),
            Some(ContentKind::Mesh) => Some(ContentKind::Texture),
            Some(ContentKind::Texture) => Some(ContentKind::Environment),
            Some(ContentKind::Environment) => None,
        };
        self.scroll = 0;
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

        let mut x = content.x;
        let mut button = |ui: &mut UiBuilder, id: &str, w: f32, label: &str, on: bool| {
            if x + w > content.right() {
                return false;
            }
            let hit = ui.button(
                PanelId::AssetBrowser,
                id,
                Rect::new(x, content.y, w, BAR_H),
                label,
                on,
            );
            x += w + 4.0;
            hit
        };
        if button(ui, "content.files", 48.0, "Files", false) {
            action = Some(BrowserAction::ShowFiles);
        }
        if button(ui, "content.project", 72.0, "Project...", false) && !read_only {
            action = Some(BrowserAction::OpenProject);
        }
        if button(ui, "content.import", 68.0, "Import...", false) && !read_only {
            action = Some(BrowserAction::Import);
        }
        if button(ui, "content.reimport", 74.0, "Reimport", false) && !read_only {
            action = Some(BrowserAction::Reimport);
        }
        if button(ui, "content.auto", 52.0, "Auto", !self.manual_reimport_only) {
            self.manual_reimport_only = !self.manual_reimport_only;
        }
        let kind = format!("Kind: {}", self.kind.map_or("all", ContentKind::as_str));
        if button(ui, "content.kind", 128.0, &kind, self.kind.is_some()) {
            self.next_kind();
        }
        if self.selected.is_some()
            && button(ui, "content.place", 52.0, "Place", false)
            && !read_only
        {
            action = self.selected.clone().map(BrowserAction::Place);
        }
        let search_w = (content.right() - x).min(240.0);
        if search_w >= 60.0 {
            let label = if self.query.is_empty() && !self.typing {
                "Search...".to_string()
            } else {
                format!("{}{}", self.query, if self.typing { "_" } else { "" })
            };
            if ui.button(
                PanelId::AssetBrowser,
                "content.search",
                Rect::new(x, content.y, search_w, BAR_H),
                &label,
                self.typing,
            ) {
                self.typing = true;
            }
        }
        if self.typing {
            self.type_into_query(ui);
        }

        let jobs = self.queue.status();
        let job_rows = jobs.len().min(3);
        let footer = JOB_H * (job_rows as f32 + 1.0);
        let grid = Rect::new(
            content.x,
            content.y + BAR_H + 4.0,
            content.w,
            (content.h - BAR_H - 4.0 - footer).max(0.0),
        );

        let found: Vec<ContentEntry> = bridge
            .content
            .search(&self.query, self.kind)
            .into_iter()
            .cloned()
            .collect();
        if bridge.content.root().is_none() {
            ui.label(
                grid.x,
                grid.y + 4.0,
                ui.palette.text_muted,
                "No project open. Choose Project... and pick a folder.",
            );
        } else if found.is_empty() {
            let text = if bridge.content.is_empty() {
                "The project has no assets yet. Import, or drop files on the window."
            } else {
                "Nothing matches the search."
            };
            ui.label(grid.x, grid.y + 4.0, ui.palette.text_muted, text);
        }
        let columns = ((grid.w / (TILE_W + 4.0)).floor() as usize).max(1);
        // A short panel still shows one row, clipped, so it is never empty.
        let rows = ((grid.h / (TILE_H + 4.0)).floor() as usize).max(1);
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
                grid.x + (i % columns) as f32 * (TILE_W + 4.0),
                grid.y + (i / columns) as f32 * (TILE_H + 4.0),
                TILE_W,
                TILE_H.min(grid.h),
            );
            if rect.right() > grid.right() || rect.h < 20.0 {
                continue;
            }
            let selected = self.selected.as_deref() == Some(entry.id.as_str());
            if ui.button(
                PanelId::AssetBrowser,
                &format!("content.item.{}", entry.id),
                rect,
                "",
                selected,
            ) && !read_only
            {
                self.selected = Some(entry.id.clone());
                self.drag = Some(AssetDrag {
                    asset: entry.id.clone(),
                    name: entry.name.clone(),
                    start: [ui.input.mouse_x, ui.input.mouse_y],
                });
            }
            let picture = (rect.h - 20.0).min(THUMB);
            if let Some(slot) = self.thumbnail_slot(ui, bridge, entry, &visible) {
                ui.draw.push_thumbnail(
                    [
                        rect.x + (rect.w - picture) * 0.5,
                        rect.y + 2.0,
                        picture,
                        picture,
                    ],
                    slot,
                );
            }
            ui.label(
                rect.x + 3.0,
                rect.bottom() - 17.0,
                ui.palette.text_primary,
                &fit_text(&entry.name, rect.w - 6.0),
            );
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
        ui.label(content.x, y, ui.palette.text_muted, &status);
        action
    }
}
