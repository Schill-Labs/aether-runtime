//! Keeping the user's work safe: the Save / Don't save / Cancel prompt, periodic autosave,
//! rolling backups on save, and recovery after a crash or a killed process.

use crate::app::StudioApp;
use crate::console::{self, LogLevel};
use crate::templates::{apply_template, GameTemplate};
use crate::theme::{color, radius, type_scale, ButtonKind};
use crate::ui::{PanelId, Rect, StudioLayout, UiBuilder, UiInputState};
use crate::ui_renderer::UiDrawList;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// What the user asked for while there was unsaved work.
#[derive(Clone, Debug, PartialEq)]
pub enum Pending {
    New,
    OpenDialog,
    OpenPath(PathBuf),
    Quit,
    Template(GameTemplate),
}

impl Pending {
    fn verb(&self) -> &'static str {
        match self {
            Self::New => "start a new scene",
            Self::OpenDialog | Self::OpenPath(_) => "open another scene",
            Self::Quit => "close Aether Studio",
            Self::Template(_) => "load a template",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnsavedChoice {
    Save,
    Discard,
    Cancel,
}

/// Unsaved work found on disk that an earlier session left behind.
#[derive(Clone, Debug, PartialEq)]
pub struct RecoveryOffer {
    pub path: PathBuf,
    /// The scene file the work belongs to; none for a scene that was never saved.
    pub for_scene: Option<PathBuf>,
    /// Why Studio thinks it closed badly, when a crash report exists.
    pub reason: Option<String>,
    /// Age of the recovery file in seconds.
    pub age_secs: u64,
}

/// `<scene>.bak1.aether` ... `.bakN.aether`, newest first.
pub fn backup_path(scene: &Path, n: u32) -> PathBuf {
    let stem = scene.file_stem().map_or_else(String::new, |s| s.to_string_lossy().to_string());
    scene.with_file_name(format!("{stem}.bak{n}.aether"))
}

/// Before `scene` is overwritten, keep up to `keep` older copies.
pub fn rotate_backups(scene: &Path, keep: u32) {
    if keep == 0 || !scene.is_file() {
        return;
    }
    let _ = std::fs::remove_file(backup_path(scene, keep));
    for n in (1..keep).rev() {
        let from = backup_path(scene, n);
        if from.is_file() {
            let _ = std::fs::rename(&from, backup_path(scene, n + 1));
        }
    }
    let _ = std::fs::copy(scene, backup_path(scene, 1));
}

fn crash_report_path(recovery: &Path) -> PathBuf {
    recovery.with_extension("crash.txt")
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic".to_string()
    }
}

/// Write a crash report next to the recovery file when the process panics: the message, where,
/// a backtrace and the last lines of the Console.
pub fn install_crash_report_hook(report: PathBuf) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(move || {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let mut text = format!("Aether Studio panicked: {info}\n\n");
            text.push_str(&format!("{}\n\nLast log lines:\n", std::backtrace::Backtrace::force_capture()));
            let lines = console::lines();
            for line in lines.iter().rev().take(40).rev() {
                text.push_str(&format!("{:8.2} {:5} {}\n", line.at, line.level.tag(), line.text));
            }
            if let Some(dir) = report.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&report, text);
            previous(info);
        }));
    });
}

impl StudioApp {
    fn scene_label(&self) -> String {
        self.current_scene_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map_or_else(|| "Untitled scene".to_string(), |n| n.to_string_lossy().to_string())
    }

    /// The window title: scene name, a star when there is unsaved work.
    pub fn window_title(&self) -> String {
        let dirty = self.host.unified().editor.is_dirty();
        format!("{}{} - Aether Studio", self.scene_label(), if dirty { "*" } else { "" })
    }

    /// Something modal (a prompt, the welcome screen, the preferences window) has the pointer
    /// and keyboard.
    pub fn modal_open(&self) -> bool {
        self.unsaved.is_some()
            || self.recovery_offer.is_some()
            || self.prefs_panel.open
            || self.welcome_open()
    }

    /// `true` when the request can go ahead now. With unsaved work it opens the prompt
    /// instead (and keeps a recovery copy), and the request waits for the answer.
    pub fn ask_unsaved(&mut self, action: Pending) -> bool {
        self.record_panel_edits();
        if !self.host.unified().editor.is_dirty() {
            return true;
        }
        let path = self.recovery_path();
        if let Err(e) = self.host.unified().save_aether_file(&path) {
            console::log(LogLevel::Error, format!("recovery copy not written: {e}"));
        }
        self.unsaved = Some(action);
        false
    }

    pub fn resolve_unsaved(&mut self, choice: UnsavedChoice) {
        let Some(action) = self.unsaved.take() else {
            return;
        };
        match choice {
            UnsavedChoice::Cancel => {
                self.status_message = "Cancelled".to_string();
            }
            UnsavedChoice::Discard => self.perform(action),
            UnsavedChoice::Save => {
                self.save_scene_shortcut();
                self.record_panel_edits();
                if self.host.unified().editor.is_dirty() {
                    // The save did not happen (a cancelled dialog, an error): stay put.
                    self.status_message = "Not saved; staying here".to_string();
                } else {
                    self.perform(action);
                }
            }
        }
    }

    fn perform(&mut self, action: Pending) {
        match action {
            Pending::New => {
                self.command("scene_new", serde_json::json!({"discard": true}));
                self.clear_recovery_files();
            }
            Pending::OpenDialog => {
                if let Err(e) = self.open_aether_dialog() {
                    self.status_message = e;
                }
            }
            Pending::OpenPath(path) => {
                if let Err(e) = self.open_aether_path(&path) {
                    self.status_message = e;
                }
            }
            Pending::Quit => {
                self.clear_recovery_files();
                self.should_quit = true;
            }
            Pending::Template(t) => self.load_template(t),
        }
    }

    /// Replace the scene with a starter template.
    pub fn load_template(&mut self, template: GameTemplate) {
        apply_template(&mut self.host, template);
        self.outliner.sync_from_host(&self.host);
        self.mark_force_resync();
        self.shipped_view.mark_dirty();
        self.status_message = format!("Started from the {} template", template.label());
    }

    /// Load a template, asking first when there is unsaved work.
    pub fn load_template_asked(&mut self, template: GameTemplate) {
        if self.ask_unsaved(Pending::Template(template)) {
            self.load_template(template);
        }
    }

    pub(crate) fn clear_recovery_files(&mut self) {
        let path = self.recovery_path();
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(crash_report_path(&path));
        self.autosaved_serial = None;
    }

    /// Write the unsaved scene to the recovery file now.
    pub fn write_recovery(&mut self) -> Result<PathBuf, String> {
        let path = self.recovery_path();
        let started = Instant::now();
        let out = self.host.unified().save_aether_file(&path)?;
        console::log(
            LogLevel::Info,
            format!(
                "Autosaved {} objects in {:.1} ms",
                out["entities"].as_u64().unwrap_or(0),
                started.elapsed().as_secs_f64() * 1000.0
            ),
        );
        Ok(path)
    }

    /// Autosave unsaved work every `autosave_secs` seconds while it changes.
    pub fn autosave_tick(&mut self, dt: f32) {
        let secs = self.prefs.autosave_secs;
        if secs == 0 || self.pie.active || self.unsaved.is_some() {
            return;
        }
        self.record_panel_edits();
        let editor = &self.host.unified().editor;
        if !editor.is_dirty() {
            self.autosave_clock = 0.0;
            return;
        }
        let serial = editor.change_serial;
        if self.autosaved_serial == Some(serial) {
            return;
        }
        self.autosave_clock += dt;
        if self.autosave_clock >= secs as f32 {
            self.autosave_clock = 0.0;
            match self.write_recovery() {
                Ok(_) => self.autosaved_serial = Some(serial),
                Err(e) => {
                    console::log(LogLevel::Error, format!("autosave failed: {e}"));
                    self.autosaved_serial = Some(serial);
                }
            }
        }
    }

    /// Run `f`; if it panics, save the scene to the recovery file and carry on unwinding.
    pub fn guarded<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(self))) {
            Ok(r) => r,
            Err(payload) => {
                let reason = panic_text(&*payload);
                self.save_crash_recovery(&reason);
                std::panic::resume_unwind(payload)
            }
        }
    }

    /// Save the scene as it is right now, with the reason, for the next start to offer.
    pub fn save_crash_recovery(&mut self, reason: &str) {
        let path = self.recovery_path();
        let saved = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.host.unified().save_aether_file(&path)
        }));
        let note = match saved {
            Ok(Ok(_)) => format!("{reason}\n(scene saved to {})\n", path.display()),
            Ok(Err(e)) => format!("{reason}\n(scene not saved: {e})\n"),
            Err(_) => format!("{reason}\n(scene not saved: it could not be read)\n"),
        };
        let report = crash_report_path(&path);
        let existing = std::fs::read_to_string(&report).unwrap_or_default();
        let _ = std::fs::write(&report, format!("{note}\n{existing}"));
    }

    /// Unsaved work that an earlier session left in the workspace.
    pub fn find_recovery(&self) -> Option<RecoveryOffer> {
        let path = self.config.workspace_dir.join("unsaved.recovery.aether");
        Self::offer_for(path, None)
    }

    fn offer_for(path: PathBuf, for_scene: Option<PathBuf>) -> Option<RecoveryOffer> {
        let meta = std::fs::metadata(&path).ok().filter(|m| m.is_file())?;
        let age_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.elapsed().ok())
            .map_or(0, |d| d.as_secs());
        let reason = std::fs::read_to_string(crash_report_path(&path))
            .ok()
            .and_then(|t| t.lines().next().map(str::to_string));
        Some(RecoveryOffer { path, for_scene, reason, age_secs })
    }

    /// Offer what a previous session left behind (called at start-up).
    pub fn offer_recovery(&mut self) {
        if self.recovery_offer.is_none() {
            self.recovery_offer = self.find_recovery();
        }
    }

    /// After opening `scene`, offer a newer recovery copy of it.
    pub(crate) fn offer_scene_recovery(&mut self, scene: &Path) {
        let path = scene.with_extension("recovery.aether");
        let newer = match (std::fs::metadata(&path), std::fs::metadata(scene)) {
            (Ok(r), Ok(s)) => r.modified().ok() > s.modified().ok(),
            _ => false,
        };
        if newer {
            self.recovery_offer = Self::offer_for(path, Some(scene.to_path_buf()));
        }
    }

    /// Restore the offered work (and mark it unsaved), or throw it away.
    pub fn resolve_recovery(&mut self, restore: bool) {
        let Some(offer) = self.recovery_offer.take() else {
            return;
        };
        if !restore {
            let _ = std::fs::remove_file(&offer.path);
            let _ = std::fs::remove_file(crash_report_path(&offer.path));
            self.status_message = "Discarded the recovered work".to_string();
            return;
        }
        match self.open_aether_path(&offer.path) {
            Ok(()) => {
                self.current_scene_path = offer.for_scene;
                // It is not saved anywhere under its own name yet.
                self.host.unified_mut().editor.change_serial += 1;
                self.autosaved_serial = None;
                self.status_message = "Recovered unsaved work. Save it to keep it.".to_string();
            }
            Err(e) => self.status_message = format!("Could not recover: {e}"),
        }
    }

    /// Draw the prompt or the recovery offer; act on the answer.
    pub(crate) fn render_guard_dialogs(&mut self, layout: &StudioLayout, input: UiInputState) {
        let window = Rect::new(0.0, 0.0, layout.screen_width as f32, layout.screen_height as f32);
        let area = if layout.viewport.is_non_empty() { layout.viewport } else { window };
        if let Some(action) = self.unsaved.clone() {
            self.ui.input = input;
            let title = format!("Save changes to {}?", self.scene_label());
            let text = format!("Your changes will be lost if you {} without saving.", action.verb());
            let card = dialog_card(&mut self.ui, window, area, 480.0, 170.0, &title, &[&text]);
            let by = card.bottom() - 46.0;
            let ui = &mut self.ui;
            let mut choice = None;
            if ui.button_styled(PanelId::Viewport, "unsaved.save", Rect::new(card.x + 20.0, by, 130.0, 30.0), "Save", false, ButtonKind::Primary, None) {
                choice = Some(UnsavedChoice::Save);
            }
            if ui.button_styled(PanelId::Viewport, "unsaved.discard", Rect::new(card.x + 160.0, by, 130.0, 30.0), "Don't save", false, ButtonKind::Normal, None) {
                choice = Some(UnsavedChoice::Discard);
            }
            if ui.button_styled(PanelId::Viewport, "unsaved.cancel", Rect::new(card.right() - 150.0, by, 130.0, 30.0), "Cancel", false, ButtonKind::Ghost, None) {
                choice = Some(UnsavedChoice::Cancel);
            }
            self.text_input_focused = true;
            if let Some(choice) = choice {
                self.resolve_unsaved(choice);
            }
        } else if let Some(offer) = self.recovery_offer.clone() {
            self.ui.input = input;
            let when = if offer.age_secs < 90 {
                "moments ago".to_string()
            } else if offer.age_secs < 5400 {
                format!("{} minutes ago", offer.age_secs / 60)
            } else {
                format!("{} hours ago", offer.age_secs / 3600)
            };
            let line1 = format!("Studio did not close normally. Unsaved work from {when} was kept.");
            let line2 = offer.reason.clone().unwrap_or_default();
            let card = dialog_card(&mut self.ui, window, area, 520.0, 190.0, "Restore unsaved work?", &[&line1, &line2]);
            let by = card.bottom() - 46.0;
            let ui = &mut self.ui;
            let mut choice = None;
            if ui.button_styled(PanelId::Viewport, "recovery.restore", Rect::new(card.x + 20.0, by, 130.0, 30.0), "Restore", false, ButtonKind::Primary, None) {
                choice = Some(true);
            }
            if ui.button_styled(PanelId::Viewport, "recovery.discard", Rect::new(card.x + 160.0, by, 130.0, 30.0), "Discard", false, ButtonKind::Normal, None) {
                choice = Some(false);
            }
            self.text_input_focused = true;
            if let Some(restore) = choice {
                self.resolve_recovery(restore);
            }
        }
    }
}

/// A modal card with a title and lines of text; returns its rectangle.
pub fn dialog_card(ui: &mut UiBuilder, window: Rect, area: Rect, w: f32, h: f32, title: &str, lines: &[&str]) -> Rect {
    ui.draw.set_clip(None);
    ui.hit_regions.clear();
    ui.draw.push_rect([window.x, window.y, window.w, window.h], [0.04, 0.04, 0.05, 0.80], color::CLEAR, 0.0, 0.0);
    let w = w.min(area.w - 16.0);
    let h = h.min(area.h - 16.0);
    let card = Rect::new(area.x + (area.w - w) * 0.5, area.y + (area.h - h) * 0.5, w, h);
    ui.draw.push_rect([card.x, card.y, card.w, card.h], color::SURFACE_1, color::SEPARATOR, 1.0, radius::MD * 2.0);
    ui.draw.push_text(card.x + 20.0, card.y + 20.0, ui.ui_scale * type_scale::TITLE * 1.2, color::TEXT, title);
    let cap = ui.ui_scale * type_scale::BODY;
    let mut y = card.y + 54.0;
    for line in lines {
        let mut text = String::new();
        for word in line.split(' ') {
            let trial = if text.is_empty() { word.to_string() } else { format!("{text} {word}") };
            if UiDrawList::measure_text_width(&trial, cap) > card.w - 40.0 && !text.is_empty() {
                ui.draw.push_text(card.x + 20.0, y, cap, color::TEXT_MUTED, &text);
                y += 18.0;
                text = word.to_string();
            } else {
                text = trial;
            }
        }
        ui.draw.push_text(card.x + 20.0, y, cap, color::TEXT_MUTED, &text);
        y += 20.0;
    }
    card
}
