//! Editor chrome: a slim toolbar, one thin bottom strip, and side/bottom drawers that stay
//! closed until asked for, so the 3D viewport owns nearly the whole window by default.
//!
//! The state here is plain data (serializable, so the layout survives a restart). The same
//! module lists every panel, tool and view command as [`UiCommand`]s, which the toolbar,
//! the bottom strip and the command palette all draw from, so nothing is reachable from only
//! one place.

use crate::subsystems::{StudioTab, WorkspaceTool};
use crate::ui::{PanelId, Rect, StudioLayout};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Height of the slim top toolbar, in pixels.
pub const TOOLBAR_H: f32 = 34.0;
/// Height of the thin bottom strip (panel toggles, tools and the status line).
pub const STRIP_H: f32 = 28.0;
/// Seconds the "press F11 to leave" hint stays up after entering focus mode.
pub const FOCUS_HINT_SECS: f32 = 3.0;

/// The three docked drawers. Each is closed by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Drawer {
    /// The scene outliner, on the left.
    Outliner,
    /// The details of the selection, on the right.
    Inspector,
    /// The content browser and workspace file list, along the bottom.
    Content,
    /// Engine log and command line; shares the bottom drawer with the content browser.
    Console,
}

impl Drawer {
    pub const ALL: [Self; 4] = [
        Self::Outliner,
        Self::Inspector,
        Self::Content,
        Self::Console,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            Self::Outliner => "Outliner",
            Self::Inspector => "Details",
            Self::Content => "Content",
            Self::Console => "Console",
        }
    }

    /// The layout panel this drawer fills.
    pub const fn panel(self) -> PanelId {
        match self {
            Self::Outliner => PanelId::Outliner,
            Self::Inspector => PanelId::Inspector,
            Self::Content | Self::Console => PanelId::AssetBrowser,
        }
    }

    /// Name used by `--open-panel`.
    pub const fn cli_name(self) -> &'static str {
        match self {
            Self::Outliner => "outliner",
            Self::Inspector => "inspector",
            Self::Content => "content",
            Self::Console => "console",
        }
    }
}

/// Which drawers are open, whether focus mode hides everything, and the drawer sizes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChromeState {
    pub outliner_open: bool,
    pub inspector_open: bool,
    pub content_open: bool,
    /// The bottom drawer shows the console instead of the content browser.
    pub console_tab: bool,
    /// Hide the toolbar, the strip and every drawer; the viewport takes the whole window.
    pub focus: bool,
    pub left_w: f32,
    pub right_w: f32,
    pub bottom_h: f32,
    /// The welcome screen was dealt with (a template picked, or skipped).
    pub welcome_done: bool,
    /// The first-run hints were finished or dismissed for good.
    pub hints_done: bool,
    /// Project folders opened before, newest first.
    pub recent: Vec<String>,
    /// Seconds left on the focus-mode hint. Not saved.
    #[serde(skip)]
    pub focus_hint: f32,
}

impl Default for ChromeState {
    fn default() -> Self {
        Self {
            outliner_open: false,
            inspector_open: false,
            content_open: false,
            console_tab: false,
            focus: false,
            left_w: 260.0,
            right_w: 300.0,
            bottom_h: 210.0,
            welcome_done: false,
            hints_done: false,
            recent: Vec::new(),
            focus_hint: 0.0,
        }
    }
}

impl ChromeState {
    pub fn is_open(&self, drawer: Drawer) -> bool {
        match drawer {
            Drawer::Outliner => self.outliner_open,
            Drawer::Inspector => self.inspector_open,
            Drawer::Content => self.content_open && !self.console_tab,
            Drawer::Console => self.content_open && self.console_tab,
        }
    }

    pub fn set_open(&mut self, drawer: Drawer, open: bool) {
        match drawer {
            Drawer::Outliner => self.outliner_open = open,
            Drawer::Inspector => self.inspector_open = open,
            Drawer::Content | Drawer::Console => {
                let console = drawer == Drawer::Console;
                if open {
                    self.content_open = true;
                    self.console_tab = console;
                } else if self.is_open(drawer) {
                    self.content_open = false;
                }
            }
        }
        if open {
            // Asking for a panel while the chrome is hidden brings the chrome back.
            self.focus = false;
        }
    }

    pub fn toggle(&mut self, drawer: Drawer) {
        let open = !self.is_open(drawer);
        self.set_open(drawer, open);
    }

    pub fn set_focus(&mut self, focus: bool) {
        self.focus = focus;
        self.focus_hint = if focus { FOCUS_HINT_SECS } else { 0.0 };
    }

    pub fn toggle_focus(&mut self) {
        self.set_focus(!self.focus);
    }

    /// Back to the default layout: every drawer closed, chrome shown.
    pub fn reset(&mut self) {
        // First-run progress is not part of the layout.
        let (welcome_done, hints_done, recent) = (
            self.welcome_done,
            self.hints_done,
            std::mem::take(&mut self.recent),
        );
        *self = Self {
            welcome_done,
            hints_done,
            recent,
            ..Self::default()
        };
    }

    /// Remember a project folder as the most recent one.
    pub fn remember_project(&mut self, path: &str) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_string());
        self.recent.truncate(6);
    }

    /// Restore saved layout state. Unreadable or missing files give `None`.
    pub fn load(path: &Path) -> Option<Self> {
        let raw = std::fs::read_to_string(path).ok()?;
        let mut state: Self = serde_json::from_str(&raw).ok()?;
        state.left_w = state.left_w.clamp(120.0, 2000.0);
        state.right_w = state.right_w.clamp(120.0, 2000.0);
        state.bottom_h = state.bottom_h.clamp(80.0, 2000.0);
        Some(state)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| format!("write {}: {e}", path.display()))
    }

    /// Where the layout is kept between sessions.
    pub fn default_path() -> Option<PathBuf> {
        let base = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
            .or_else(|| std::env::var_os("APPDATA"))?;
        Some(PathBuf::from(base).join("AetherStudio").join("layout.json"))
    }

    /// The window split for `width` x `height`. Closed drawers get an empty rectangle and
    /// are listed in `hidden`, so the viewport takes their space.
    pub fn compute(&self, width: u32, height: u32) -> StudioLayout {
        let w = width.max(320) as f32;
        let h = height.max(240) as f32;
        let empty = |x: f32, y: f32| Rect::new(x, y, 0.0, 0.0);
        if self.focus {
            return StudioLayout {
                screen_width: width,
                screen_height: height,
                toolbar: empty(0.0, 0.0),
                outliner: empty(0.0, 0.0),
                viewport: Rect::new(0.0, 0.0, w, h),
                inspector: empty(w, 0.0),
                asset_browser: empty(0.0, h),
                status_bar: empty(0.0, h),
                hidden: vec![
                    PanelId::Toolbar,
                    PanelId::Outliner,
                    PanelId::Inspector,
                    PanelId::AssetBrowser,
                    PanelId::StatusBar,
                ],
            };
        }
        let toolbar_h = TOOLBAR_H;
        let status_h = STRIP_H;
        let body_h = (h - toolbar_h - status_h).max(120.0);
        let bottom_h = if self.content_open {
            self.bottom_h.clamp(80.0_f32.min(body_h * 0.45), body_h * 0.45)
        } else {
            0.0
        };
        let upper_h = (body_h - bottom_h).max(80.0);
        let side_max = w * 0.30;
        let left_w = if self.outliner_open {
            self.left_w.clamp(side_max.min(160.0), side_max)
        } else {
            0.0
        };
        let right_w = if self.inspector_open {
            self.right_w.clamp(side_max.min(180.0), side_max)
        } else {
            0.0
        };
        let mid_w = (w - left_w - right_w).max(80.0);
        let mut hidden = Vec::new();
        for drawer in [Drawer::Outliner, Drawer::Inspector, Drawer::Content] {
            let open = if drawer == Drawer::Content {
                self.content_open
            } else {
                self.is_open(drawer)
            };
            if !open {
                hidden.push(drawer.panel());
            }
        }
        StudioLayout {
            screen_width: width,
            screen_height: height,
            toolbar: Rect::new(0.0, 0.0, w, toolbar_h),
            outliner: if self.outliner_open {
                Rect::new(0.0, toolbar_h, left_w, upper_h)
            } else {
                empty(0.0, toolbar_h)
            },
            viewport: Rect::new(left_w, toolbar_h, mid_w, upper_h),
            inspector: if self.inspector_open {
                Rect::new(left_w + mid_w, toolbar_h, right_w, upper_h)
            } else {
                empty(w, toolbar_h)
            },
            asset_browser: if self.content_open {
                Rect::new(0.0, toolbar_h + upper_h, w, bottom_h)
            } else {
                empty(0.0, toolbar_h + upper_h)
            },
            status_bar: Rect::new(0.0, toolbar_h + body_h, w, status_h),
            hidden,
        }
    }
}

/// What a [`UiCommand`] does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiAction {
    ToggleDrawer(Drawer),
    ToggleTool(WorkspaceTool),
    SwitchTab(StudioTab),
    ToggleCineCamera,
    /// A graphics preset button: one of `game`, `ultra`, `pt`, `sky`.
    Preset(&'static str),
    ToggleFocus,
    ResetLayout,
    ShowAllPanels,
    HideAllPanels,
}

/// An editor action that is about the interface itself, not the scene.
#[derive(Clone, Copy, Debug)]
pub struct UiCommand {
    pub id: &'static str,
    pub title: &'static str,
    pub category: &'static str,
    /// The key that does the same, or "".
    pub keys: &'static str,
    pub action: UiAction,
}

const fn cmd(
    id: &'static str,
    title: &'static str,
    category: &'static str,
    keys: &'static str,
    action: UiAction,
) -> UiCommand {
    UiCommand {
        id,
        title,
        category,
        keys,
        action,
    }
}

/// Every panel, tool, view and layout command of the interface.
pub const UI_COMMANDS: &[UiCommand] = &[
    cmd("panel.outliner", "Toggle Outliner (scene hierarchy)", "Panel", "", UiAction::ToggleDrawer(Drawer::Outliner)),
    cmd("panel.inspector", "Toggle Details (inspector)", "Panel", "", UiAction::ToggleDrawer(Drawer::Inspector)),
    cmd("panel.content", "Toggle Content Browser", "Panel", "", UiAction::ToggleDrawer(Drawer::Content)),
    cmd("panel.console", "Toggle Console (output log)", "Panel", "", UiAction::ToggleDrawer(Drawer::Console)),
    cmd("panel.show_all", "Show All Panels", "Panel", "", UiAction::ShowAllPanels),
    cmd("panel.hide_all", "Hide All Panels", "Panel", "", UiAction::HideAllPanels),
    cmd("tool.material", "Material Graph", "Tool", "", UiAction::ToggleTool(WorkspaceTool::MaterialGraph)),
    cmd("tool.anim", "Animation Sequencer", "Tool", "", UiAction::ToggleTool(WorkspaceTool::AnimSequencer)),
    cmd("tool.terrain", "Terrain and Foliage", "Tool", "", UiAction::ToggleTool(WorkspaceTool::TerrainFoliage)),
    cmd("tool.ship", "Ship and Porter", "Tool", "", UiAction::ToggleTool(WorkspaceTool::ShipAndPorter)),
    cmd("tool.world", "World and VFX", "Tool", "", UiAction::ToggleTool(WorkspaceTool::WorldVfx)),
    cmd("tool.physics", "Physics and Characters", "Tool", "", UiAction::ToggleTool(WorkspaceTool::PhysicsChars)),
    cmd("tool.cinema_audio", "Cinema and Audio", "Tool", "", UiAction::ToggleTool(WorkspaceTool::CinemaAudio)),
    cmd("tool.vault", "Vault and Export", "Tool", "", UiAction::ToggleTool(WorkspaceTool::VaultExport)),
    cmd("tool.cine_camera", "CineCamera and ray tracing popover", "Tool", "", UiAction::ToggleCineCamera),
    cmd("tab.viewport", "Scene Viewport", "Tab", "", UiAction::SwitchTab(StudioTab::SceneViewport)),
    cmd("tab.blueprints", "Blueprint Graph", "Tab", "", UiAction::SwitchTab(StudioTab::BlueprintGraph)),
    cmd("tab.game_ui", "Game UI Editor", "Tab", "", UiAction::SwitchTab(StudioTab::GameUiEditor)),
    cmd("tab.ai", "AI Assistant chat", "Tab", "", UiAction::SwitchTab(StudioTab::AiAssistant)),
    cmd("tab.profiler", "Insights Profiler", "Tab", "", UiAction::SwitchTab(StudioTab::Profiler)),
    cmd("view.preset.game", "Viewport shows the shipped game image", "View", "", UiAction::Preset("game")),
    cmd("view.preset.ultra", "Viewport preview: Ultra preset", "View", "", UiAction::Preset("ultra")),
    cmd("view.preset.pt", "Viewport preview: path tracer", "View", "", UiAction::Preset("pt")),
    cmd("view.preset.sky", "Toggle physical sky", "View", "", UiAction::Preset("sky")),
    cmd("view.focus", "Focus Mode (hide all panels)", "View", "F11", UiAction::ToggleFocus),
    cmd("view.reset_layout", "Reset Layout to default", "View", "", UiAction::ResetLayout),
];

/// How well `query` matches `text`: every word must appear, either as a run of letters
/// (best, more so at the start of a word) or as letters in order ("otl" finds "Outliner").
/// `None` when some word does not match.
pub fn fuzzy_score(query: &str, text: &str) -> Option<u32> {
    let text = text.to_ascii_lowercase();
    let mut total = 0;
    for word in query.split_whitespace() {
        let word = word.to_ascii_lowercase();
        if let Some(at) = text.find(&word) {
            let starts_word = at == 0 || !text.as_bytes()[at - 1].is_ascii_alphanumeric();
            total += 100 + if starts_word { 40 } else { 0 };
            total += 20_u32.saturating_sub(u32::try_from(at).unwrap_or(u32::MAX) / 4);
        } else {
            let mut letters = word.chars();
            let mut next = letters.next();
            for c in text.chars() {
                if next == Some(c) {
                    next = letters.next();
                }
            }
            if next.is_some() {
                return None;
            }
            total += 10;
        }
    }
    Some(total)
}

impl UiCommand {
    /// The text the palette searches.
    pub fn haystack(&self) -> String {
        format!("{} {} {}", self.category, self.title, self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_viewport_is_at_least_eighty_percent_of_the_window() {
        let state = ChromeState::default();
        for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160)] {
            let layout = state.compute(w, h);
            layout.validate().expect("default layout is valid");
            let f = layout.viewport_fraction();
            assert!(f >= 0.80, "{w}x{h}: viewport is {f:.3} of the window");
        }
    }

    #[test]
    fn focus_mode_is_a_full_window_viewport() {
        let mut state = ChromeState::default();
        state.set_focus(true);
        for (w, h) in [(1280, 720), (1920, 1080)] {
            let layout = state.compute(w, h);
            layout.validate().expect("focus layout is valid");
            assert!((layout.viewport_fraction() - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn opening_every_drawer_still_validates_and_leaves_a_workable_viewport() {
        let mut state = ChromeState::default();
        for d in Drawer::ALL {
            state.set_open(d, true);
        }
        for (w, h) in [(320, 240), (1280, 720), (1920, 1080), (3840, 2160)] {
            let layout = state.compute(w, h);
            layout.validate().expect("open layout is valid");
            assert!(layout.viewport.w >= 80.0 && layout.viewport.h >= 80.0);
        }
    }

    #[test]
    fn layout_json_round_trips_and_ignores_unknown_or_missing_fields() {
        let mut state = ChromeState::default();
        state.set_open(Drawer::Inspector, true);
        state.left_w = 310.0;
        let json = serde_json::to_string(&state).unwrap();
        let back: ChromeState = serde_json::from_str(&json).unwrap();
        assert_eq!(back, state);
        let partial: ChromeState = serde_json::from_str("{\"content_open\":true}").unwrap();
        assert!(partial.content_open && !partial.inspector_open);
    }

    #[test]
    fn fuzzy_search_matches_words_and_letter_runs() {
        assert!(fuzzy_score("outl", "Panel Toggle Outliner").is_some());
        assert!(fuzzy_score("otl", "Panel Toggle Outliner").is_some());
        assert!(fuzzy_score("zzz", "Panel Toggle Outliner").is_none());
        let exact = fuzzy_score("outliner", "Panel Toggle Outliner").unwrap();
        let loose = fuzzy_score("otlnr", "Panel Toggle Outliner").unwrap();
        assert!(exact > loose);
    }

    #[test]
    fn command_ids_are_unique() {
        for (i, a) in UI_COMMANDS.iter().enumerate() {
            for b in &UI_COMMANDS[i + 1..] {
                assert_ne!(a.id, b.id);
            }
        }
    }
}
