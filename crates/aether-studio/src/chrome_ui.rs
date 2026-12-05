//! Drawing and handling of the slim chrome: the toolbar, the bottom strip, the drawer close
//! buttons, the contextual card for the selection, and the interface commands the palette runs.

use crate::app::StudioApp;
use crate::chrome::{ChromeState, Drawer, UiAction, STRIP_H};
use crate::console::{self, log, LogLevel};
use crate::os_integration::enumerate_monitors;
use crate::subsystems::{StudioTab, WorkspaceTool};
use crate::ui::UiInputState;
use crate::ui::{PanelId, Rect, StudioLayout};
use crate::theme::{color, control_info, space, type_scale, ButtonKind, Icon};
use crate::ui_renderer::{UiDrawList, UiIcon};
use crate::viewport::TearOffKind;
use aether_render::{GizmoMode, GraphicsPreset};

/// `text` cut with "..." so it is at most `width` pixels wide at `scale`.
pub fn fit_text(text: &str, scale: f32, width: f32) -> String {
    if UiDrawList::measure_text_width(text, scale) <= width {
        return text.to_string();
    }
    let mut out = String::new();
    for c in text.chars() {
        let mut next = out.clone();
        next.push(c);
        next.push_str("...");
        if UiDrawList::measure_text_width(&next, scale) > width {
            break;
        }
        out.push(c);
    }
    out.push_str("...");
    out
}

impl StudioApp {
    /// Width of a toolbar or strip button for `label`: the text and some air.
    fn bw(&self, label: &str) -> f32 {
        (UiDrawList::measure_text_width(label, self.ui.ui_scale * 0.9) + 20.0).max(44.0)
    }

    /// A thin vertical rule between toolbar groups. Returns the x after it.
    fn separator(&mut self, x: f32, rect: Rect) -> f32 {
        let h = rect.h - 10.0;
        self.ui.draw.push_rect(
            [x + space::XS, rect.y + (rect.h - h) * 0.5, 1.0, h],
            color::SEPARATOR,
            color::CLEAR,
            0.0,
            0.0,
        );
        x + space::XS * 2.0 + 1.0
    }

    /// The slim top toolbar, in groups: file | edit | transform | view | editor tabs | looks,
    /// and at the right edge Play (the primary action), search and focus.
    pub(crate) fn render_toolbar(&mut self, layout: &StudioLayout) {
        if layout.hidden.contains(&PanelId::Toolbar) {
            return;
        }
        let tb = self.ui.panel_frame(PanelId::Toolbar, layout.toolbar, None);
        let top = layout.toolbar.y + 3.0;
        let th = layout.toolbar.h - 6.0;
        let icon_w = th + 2.0;
        let play_label = if self.pie.active { "Stop" } else { "Play" };
        let right_w = self.bw(play_label) + 12.0 + self.bw("Search") + 12.0 + icon_w + 3.0 * space::SM;
        let limit = tb.right() + 2.0 - right_w;
        let mut tx = tb.x + 2.0;
        let bar = layout.toolbar;
        let pie = self.pie.active;

        let groups: [&[(&str, bool)]; 3] = [
            &[("tb.open", false), ("tb.save", false), ("tb.import", false)],
            &[("tb.undo", false), ("tb.redo", false)],
            &[
                ("tb.move", !pie && self.gizmo.mode == GizmoMode::Translate),
                ("tb.rot", !pie && self.gizmo.mode == GizmoMode::Rotate),
                ("tb.scale", !pie && self.gizmo.mode == GizmoMode::Scale),
                ("tb.snap", !pie && self.gizmo.snap_enabled),
                ("tb.snap_menu", self.snap_menu_open),
                ("tb.tearoff", !self.viewport.tear_offs.is_empty()),
            ],
        ];
        'groups: for (gi, group) in groups.iter().enumerate() {
            if gi > 0 {
                tx = self.separator(tx, bar);
            }
            for &(id, active) in group.iter() {
                if tx + icon_w > limit {
                    break 'groups;
                }
                let icon = control_info(id).and_then(|i| i.2);
                if self.ui.button_styled(
                    PanelId::Toolbar,
                    id,
                    Rect::new(tx, top, icon_w, th),
                    "",
                    active,
                    ButtonKind::Ghost,
                    icon,
                ) {
                    self.toolbar_action(id);
                }
                tx += icon_w + 2.0;
            }
        }

        tx = self.separator(tx, bar);
        for tab in StudioTab::ALL {
            let tw = self.bw(tab.title());
            if tx + tw > limit {
                break;
            }
            if self.ui.button_styled(
                PanelId::Toolbar,
                &format!("tb.tab.{tab:?}"),
                Rect::new(tx, top, tw, th),
                tab.title(),
                self.active_tab == tab,
                ButtonKind::Ghost,
                None,
            ) {
                self.active_tab = tab;
            }
            tx += tw + 2.0;
        }

        // How the viewport is drawn. Only while there is room; the palette has them too.
        tx = self.separator(tx, bar);
        let preview = !self.viewport.shipped_look;
        let looks = [
            ("tb.preset.game", "Game", !preview),
            (
                "tb.preset.ultra",
                "Ultra",
                preview && self.viewport.graphics_preset == GraphicsPreset::UltraCinema,
            ),
            (
                "tb.preset.pt",
                "Path trace",
                preview && self.viewport.graphics_preset == GraphicsPreset::PathTracer,
            ),
            ("tb.preset.sky", "Sky", self.viewport.atmosphere_enabled),
        ];
        for (id, label, active) in looks {
            let pw = self.bw(label);
            if tx + pw > limit {
                break;
            }
            if self.ui.button_styled(
                PanelId::Toolbar,
                id,
                Rect::new(tx, top, pw, th),
                label,
                active,
                ButtonKind::Ghost,
                None,
            ) {
                self.apply_preset(id.trim_start_matches("tb.preset."));
            }
            tx += pw + 2.0;
        }

        // Right edge, from the right: focus, search, then Play.
        let mut rx = tb.right() + 2.0;
        rx -= icon_w + space::SM;
        if rx > tx && self.ui.button_styled(
            PanelId::Toolbar,
            "tb.focus",
            Rect::new(rx, top, icon_w, th),
            "",
            self.chrome.focus,
            ButtonKind::Ghost,
            Some(Icon::Focus),
        ) {
            self.run_ui_action(UiAction::ToggleFocus);
        }
        let sw = self.bw("Search") + 12.0;
        rx -= sw + 2.0;
        if rx > tx && self.ui.button_styled(
            PanelId::Toolbar,
            "tb.palette",
            Rect::new(rx, top, sw, th),
            "Search",
            self.palette.open,
            ButtonKind::Normal,
            Some(Icon::Search),
        ) {
            self.palette.show();
        }
        let pw = self.bw(play_label) + 12.0;
        rx -= pw + space::MD;
        if rx > tx {
            let (kind, icon) = if self.pie.active {
                (ButtonKind::Danger, Icon::Sdf(UiIcon::Stop))
            } else {
                (ButtonKind::Primary, Icon::Sdf(UiIcon::Play))
            };
            if self.ui.button_styled(
                PanelId::Toolbar,
                "tb.play",
                Rect::new(rx, top, pw, th),
                play_label,
                false,
                kind,
                Some(icon),
            ) {
                if self.pie.active {
                    let _ = self.exit_pie();
                } else {
                    let _ = self.enter_pie();
                }
            }
        }
    }

    fn toolbar_action(&mut self, id: &str) {
        if id == "tb.tearoff" {
            let mon_count = enumerate_monitors().len();
            let target_mon = if mon_count > 1 { 1 } else { 0 };
            let _ = self.viewport.spawn_tear_off(
                TearOffKind::SecondaryViewport,
                target_mon,
                800,
                540,
                self.config.present_mode,
                true,
            );
            return;
        }
        if self.pie.active {
            self.status_message = "Editor actions disabled during PIE".to_string();
            return;
        }
        match id {
            "tb.open" => {
                if self.ask_unsaved(crate::guard::Pending::OpenDialog) {
                    let _ = self.open_aether_dialog();
                }
            }
            "tb.save" => {
                let _ = self.save_aether_dialog();
            }
            "tb.import" => {
                let _ = self.import_asset_dialog();
            }
            "tb.undo" => {
                let _ = self.undo();
            }
            "tb.redo" => {
                let _ = self.redo();
            }
            "tb.move" => self.gizmo.set_mode(GizmoMode::Translate),
            "tb.rot" => self.gizmo.set_mode(GizmoMode::Rotate),
            "tb.scale" => self.gizmo.set_mode(GizmoMode::Scale),
            "tb.snap_menu" => self.snap_menu_open = !self.snap_menu_open,
            "tb.snap" => {
                self.gizmo.toggle_snap();
            }
            _ => {}
        }
    }

    /// One of the viewport look presets: `game`, `ultra`, `pt` or `sky`.
    pub(crate) fn apply_preset(&mut self, preset: &str) {
        match preset {
            "game" => match self.viewport.return_to_shipped(&self.config) {
                Ok(()) => {
                    self.shipped_view.renderer_changed();
                    self.status_message = "Viewport: the image the game ships".to_string();
                }
                Err(e) => self.status_message = e,
            },
            "ultra" => {
                self.viewport
                    .apply_graphics_preset(GraphicsPreset::UltraCinema, self.viewport.atmosphere_enabled);
                self.status_message = "Preview: Ultra preset (not what the game ships)".to_string();
            }
            "pt" => {
                self.viewport
                    .apply_graphics_preset(GraphicsPreset::PathTracer, self.viewport.atmosphere_enabled);
                self.status_message =
                    "Preview: path tracer preset (not what the game ships)".to_string();
            }
            "sky" => {
                let next_sky = !self.viewport.atmosphere_enabled;
                self.viewport
                    .apply_graphics_preset(self.viewport.graphics_preset, next_sky);
                self.status_message = format!(
                    "Bruneton Physical Sky: {}",
                    if next_sky { "ON" } else { "OFF" }
                );
            }
            _ => {}
        }
    }

    /// Turn a workspace tool on, or off when it is already the active one.
    pub(crate) fn toggle_tool(&mut self, tool: WorkspaceTool) {
        self.workspace_tool = if self.workspace_tool == tool {
            WorkspaceTool::None
        } else {
            tool
        };
    }

    /// Run an interface command: from the strip, the toolbar, a hotkey or the palette.
    pub fn run_ui_action(&mut self, action: UiAction) {
        match action {
            UiAction::ToggleDrawer(d) => {
                self.chrome.toggle(d);
                let state = if self.chrome.is_open(d) { "open" } else { "closed" };
                self.status_message = format!("{}: {state}", d.title());
            }
            UiAction::ToggleTool(tool) => {
                // Tools draw inside the scene viewport, so bring it forward.
                self.active_tab = StudioTab::SceneViewport;
                self.toggle_tool(tool);
                self.status_message = format!("Tool: {}", self.workspace_tool.label());
            }
            UiAction::SwitchTab(tab) => {
                self.active_tab = tab;
            }
            UiAction::ToggleCineCamera => {
                self.active_tab = StudioTab::SceneViewport;
                self.show_cine_popover = !self.show_cine_popover;
            }
            UiAction::Preset(p) => self.apply_preset(p),
            UiAction::ToggleFocus => {
                self.chrome.toggle_focus();
                self.status_message = if self.chrome.focus {
                    "Focus mode".to_string()
                } else {
                    "Panels shown".to_string()
                };
            }
            UiAction::ResetLayout => {
                self.chrome.reset();
                self.dock_layout = crate::dock_layout::DockLayoutState::default();
                self.status_message = "Layout reset to default".to_string();
            }
            UiAction::ShowAllPanels => {
                for d in [Drawer::Outliner, Drawer::Inspector, Drawer::Content] {
                    self.chrome.set_open(d, true);
                }
            }
            UiAction::HideAllPanels => {
                for d in Drawer::ALL {
                    self.chrome.set_open(d, false);
                }
            }
        }
    }

    /// The thin bottom strip: panel toggles, tool toggles (icons with tooltips), then the
    /// status line.
    pub(crate) fn render_strip(&mut self, layout: &StudioLayout) {
        if layout.hidden.contains(&PanelId::StatusBar) {
            return;
        }
        let sb = layout.status_bar;
        self.ui.panel_frame(PanelId::StatusBar, sb, None);
        let top = sb.y + 2.0;
        let bh = STRIP_H - 4.0;
        let mut x = sb.x + 3.0;

        for d in Drawer::ALL {
            let label = d.title();
            let bw = self.bw(label) + 18.0;
            if x + bw > sb.right() {
                break;
            }
            let id = format!("strip.panel.{}", d.cli_name());
            let icon = control_info(&id).and_then(|i| i.2);
            if self.ui.button_styled(
                PanelId::StatusBar,
                &id,
                Rect::new(x, top, bw, bh),
                label,
                self.chrome.is_open(d),
                ButtonKind::Ghost,
                icon,
            ) {
                self.run_ui_action(UiAction::ToggleDrawer(d));
            }
            x += bw + 2.0;
        }
        x = self.separator(x, sb);

        let tools = [
            ("tb.tool.mat", WorkspaceTool::MaterialGraph),
            ("tb.tool.anim", WorkspaceTool::AnimSequencer),
            ("tb.tool.terr", WorkspaceTool::TerrainFoliage),
            ("tb.tool.ship", WorkspaceTool::ShipAndPorter),
            ("tb.tool.world", WorkspaceTool::WorldVfx),
            ("tb.tool.phys", WorkspaceTool::PhysicsChars),
            ("tb.tool.cinemaaudio", WorkspaceTool::CinemaAudio),
            ("tb.tool.vault", WorkspaceTool::VaultExport),
        ];
        let iw = bh + 6.0;
        for (id, tool) in tools {
            if x + iw > sb.right() {
                break;
            }
            let icon = control_info(id).and_then(|i| i.2);
            if self.ui.button_styled(
                PanelId::StatusBar,
                id,
                Rect::new(x, top, iw, bh),
                "",
                self.workspace_tool == tool,
                ButtonKind::Ghost,
                icon,
            ) {
                self.run_ui_action(UiAction::ToggleTool(tool));
            }
            x += iw + 2.0;
        }
        if x + iw <= sb.right()
            && self.ui.button_styled(
                PanelId::StatusBar,
                "tb.tool.cine",
                Rect::new(x, top, iw, bh),
                "",
                self.show_cine_popover,
                ButtonKind::Ghost,
                Some(Icon::Camera),
            )
        {
            self.run_ui_action(UiAction::ToggleCineCamera);
        }
        x += iw + space::MD;

        // Only things that are true right now: each part is read from live state.
        let editor = &self.host.unified().editor;
        let snap = if self.gizmo.snap_enabled {
            format!(
                "snap on ({} m, {} deg)",
                trim_num(self.gizmo.translate_snap),
                trim_num(self.gizmo.rotate_snap_deg)
            )
        } else {
            "snap off".to_string()
        };
        let frame = if self.quiet_secs > 1.5 && self.prefs.render_on_demand {
            "idle, not drawing".to_string()
        } else {
            format!("{:.1} ms/frame", self.last_frame_ms)
        };
        let line = format!(
            "{} | {} objects, {} selected | undo {}/{}{} | {} | {} | {}",
            self.status_message,
            self.host.unified().scene.len(),
            self.outliner.selection.len(),
            editor.history.undo_len(),
            editor.history.redo_len(),
            if editor.is_dirty() { " | unsaved changes" } else { "" },
            snap,
            frame,
            self.viewport.look_label(),
        );
        let room = sb.right() - x - 6.0;
        if room > 40.0 {
            let scale = self.ui.ui_scale * type_scale::CAPTION;
            let line = fit_text(&line, scale, room);
            self.ui.draw.push_text(
                x,
                sb.y + (STRIP_H - 12.0 * self.ui.ui_scale) * 0.5,
                scale,
                color::TEXT_MUTED,
                &line,
            );
        }
    }

    /// A small close button in the top right corner of each open drawer.
    pub(crate) fn render_drawer_close_buttons(&mut self, layout: &StudioLayout) {
        for d in Drawer::ALL {
            if layout.hidden.contains(&d.panel()) || !self.chrome.is_open(d) {
                continue;
            }
            let panel = layout.panel_rect(d.panel());
            let rect = Rect::new(panel.right() - 24.0, panel.y + 3.0, 20.0, 20.0);
            if panel.w < 80.0 || !self.is_free(rect) {
                continue;
            }
            self.ui.draw.set_clip(Some(panel.clip_u32()));
            if self.ui.button(
                d.panel(),
                &format!("chrome.close.{}", d.cli_name()),
                rect,
                "x",
                false,
            ) {
                self.chrome.set_open(d, false);
            }
        }
    }

    /// A compact card in the corner of the viewport for the selected object, so the common
    /// edits are at hand without opening the Details panel.
    pub(crate) fn render_selection_card(&mut self, layout: &StudioLayout) {
        let vp = layout.viewport;
        if self.chrome.focus
            || self.chrome.inspector_open
            || self.workspace_tool != WorkspaceTool::None
            || self.show_cine_popover
            || vp.w < 640.0
            || vp.h < 300.0
        {
            return;
        }
        let Some(id) = self.outliner.primary_selection else {
            return;
        };
        let Some(entity) = self.host.unified().scene.get(id) else {
            return;
        };
        let name = fit_text(&entity.name, self.ui.ui_scale * 0.9, 212.0);
        let t = entity.transform.translation;
        let pos = format!("pos {:.2}  {:.2}  {:.2}", t[0], t[1], t[2]);
        let extra = self.outliner.selection.len().saturating_sub(1);
        let title = if extra > 0 {
            format!("{name} (+{extra})")
        } else {
            name
        };
        let card = Rect::new(vp.x + 8.0, vp.y + 50.0, 232.0, 66.0);
        if !self.is_free(card) {
            return;
        }
        self.ui.draw.set_clip(Some(vp.clip_u32()));
        self.ui.draw.push_rect(
            [card.x, card.y, card.w, card.h],
            [0.118, 0.118, 0.125, 0.90],
            self.ui.palette.border,
            1.0,
            6.0,
        );
        self.ui
            .label(card.x + 10.0, card.y + 6.0, self.ui.palette.text_primary, &title);
        self.ui
            .label(card.x + 10.0, card.y + 24.0, self.ui.palette.text_muted, &pos);
        let by = card.y + 42.0;
        let bw = 68.0;
        for (i, (id, label)) in [
            ("sel.details", "Details"),
            ("sel.frame", "Frame"),
            ("sel.duplicate", "Duplicate"),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = Rect::new(card.x + 8.0 + i as f32 * (bw + 4.0), by, bw, 18.0);
            if self.ui.button(PanelId::Viewport, id, rect, label, false) {
                match id {
                    "sel.details" => self.chrome.set_open(Drawer::Inspector, true),
                    "sel.frame" => self.focus_selection(),
                    _ => {
                        self.command("duplicate", serde_json::json!({}));
                    }
                }
            }
        }
    }

    /// A short hint right after entering focus mode, so nobody is stuck in a blank window.
    pub(crate) fn render_focus_hint(&mut self, layout: &StudioLayout) {
        if !self.chrome.focus || self.chrome.focus_hint <= 0.0 {
            return;
        }
        let text = "Focus mode: F11 or Esc shows the panels, Ctrl+K searches commands";
        let scale = self.ui.ui_scale * 0.9;
        let w = UiDrawList::measure_text_width(text, scale) + 24.0;
        let vp = layout.viewport;
        let r = Rect::new(vp.x + (vp.w - w) * 0.5, vp.bottom() - 40.0, w, 24.0);
        self.ui.draw.set_clip(Some(vp.clip_u32()));
        self.ui.draw.push_rect(
            [r.x, r.y, r.w, r.h],
            [0.08, 0.08, 0.09, 0.82],
            self.ui.palette.border,
            1.0,
            12.0,
        );
        self.ui.draw.push_text(
            r.x + 12.0,
            r.y + 5.0,
            scale,
            self.ui.palette.text_primary,
            text,
        );
    }

    /// Open the drawers and focus mode the command line asked for.
    pub(crate) fn apply_cli_layout(&mut self) {
        for name in self.config.open_panels.clone() {
            if name == "all" {
                self.run_ui_action(UiAction::ShowAllPanels);
            } else if let Some(d) = Drawer::ALL.iter().find(|d| d.cli_name() == name) {
                self.chrome.set_open(*d, true);
            }
        }
        if self.config.focus_mode {
            self.chrome.set_focus(true);
        }
    }

    /// Read the saved layout (if any) and then apply the command line over it.
    pub fn load_layout(&mut self) {
        if let Some(saved) = self.layout_path.as_deref().and_then(ChromeState::load) {
            self.chrome = saved;
            self.chrome.focus = false;
        }
        self.apply_cli_layout();
        self.chrome_saved = self.saved_form();
    }

    fn saved_form(&self) -> ChromeState {
        let mut s = self.chrome.clone();
        s.focus = false;
        s.focus_hint = 0.0;
        s
    }

    /// Write the layout when it changed. Focus mode is not kept: a restart shows the panels.
    pub(crate) fn persist_layout(&mut self) {
        let Some(path) = self.layout_path.clone() else {
            return;
        };
        let now = self.saved_form();
        if now == self.chrome_saved {
            return;
        }
        match now.save(&path) {
            Ok(()) => self.chrome_saved = now,
            Err(e) => {
                self.status_message = format!("Layout not saved: {e}");
                // Do not retry every frame.
                self.chrome_saved = now;
            }
        }
    }

    /// Copy each new status-bar message into the console log.
    pub(crate) fn mirror_status_to_log(&mut self) {
        if self.status_message == self.last_logged_status {
            return;
        }
        self.last_logged_status = self.status_message.clone();
        let lower = self.status_message.to_ascii_lowercase();
        let level = if lower.contains("fail") || lower.contains("error") || lower.contains("invalid") {
            LogLevel::Error
        } else if lower.contains("unsaved") || lower.contains("disabled") || lower.contains("not saved") {
            LogLevel::Warn
        } else {
            LogLevel::Info
        };
        log(level, self.status_message.clone());
    }

    /// Run a line typed in the console: an editor command with arguments, or anything the
    /// palette would find (panels, tools, views).
    pub fn run_console_line(&mut self, line: &str) {
        let line = line.trim();
        log(LogLevel::Command, line);
        let (head, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        if head == "help" {
            log(
                LogLevel::Info,
                "Type an editor command with arguments (spawn kind=cube), or words from any palette entry (toggle outliner, focus mode).",
            );
            return;
        }
        if head == "clear" {
            console::clear();
            return;
        }
        let report = |r: Result<serde_json::Value, String>| match r {
            Ok(v) => {
                let mut text = v.to_string();
                text.truncate(160);
                log(LogLevel::Info, format!("ok {text}"));
            }
            Err(e) => log(LogLevel::Error, e),
        };
        if let Some(spec) = aether_host::editor_commands::find(head) {
            match crate::command_palette::parse_arguments(spec, rest) {
                Ok(args) => {
                    let r = self.run_command(spec.name, args);
                    report(r);
                }
                Err(e) => log(LogLevel::Error, e),
            }
            return;
        }
        match crate::command_palette::entries(line).first().copied() {
            Some(crate::command_palette::Entry::Ui(c)) => {
                self.run_ui_action(c.action);
                log(LogLevel::Info, format!("{}: {}", c.category, c.title));
            }
            Some(crate::command_palette::Entry::Host(spec)) => {
                if spec.params.iter().any(|p| p.required) {
                    log(
                        LogLevel::Error,
                        format!("{} needs arguments: {}", spec.name, crate::command_palette::usage(spec)),
                    );
                } else {
                    let r = self.run_command(spec.name, serde_json::json!({}));
                    report(r);
                }
            }
            None => log(LogLevel::Error, format!("no command matches '{line}'")),
        }
    }
}

impl StudioApp {
    /// The welcome screen is up (first run, in a real session).
    pub fn welcome_open(&self) -> bool {
        self.onboarding && !self.chrome.welcome_done
    }

    /// A first-run hint is up.
    pub fn hints_open(&self) -> bool {
        self.onboarding
            && self.chrome.welcome_done
            && !self.chrome.hints_done
            && !self.chrome.focus
            && !self.palette.open
    }

    fn hit_rect(&self, id: &str) -> Option<Rect> {
        self.ui.hit_regions.iter().find(|r| r.id == id).map(|r| r.rect)
    }

    /// What hint `step` points at, in window space.
    fn hint_target(&self, layout: &StudioLayout, step: usize) -> Rect {
        let drawer = |panel: PanelId, rect: Rect, button: &str| {
            if layout.hidden.contains(&panel) {
                self.hit_rect(button).unwrap_or(layout.toolbar)
            } else {
                rect
            }
        };
        match step {
            0 => {
                let v = layout.viewport;
                Rect::new(v.x + v.w * 0.25, v.y + v.h * 0.25, v.w * 0.5, v.h * 0.5)
            }
            1 => drawer(PanelId::Outliner, layout.outliner, "strip.panel.outliner"),
            2 => drawer(PanelId::Inspector, layout.inspector, "strip.panel.details"),
            3 => match (self.hit_rect("tb.move"), self.hit_rect("tb.play")) {
                (Some(a), Some(b)) => Rect::new(a.x - 2.0, a.y, b.right() - a.x + 4.0, a.h),
                _ => layout.toolbar,
            },
            _ => self.hit_rect("tb.palette").unwrap_or(layout.toolbar),
        }
    }

    /// Read the saved preferences (if any) and put them to use.
    pub fn load_prefs(&mut self) {
        if let Some(path) = self.prefs_path.clone() {
            self.prefs = crate::prefs_panel::Prefs::load(&path);
        }
        self.prefs_saved = self.prefs.clone();
        self.apply_prefs();
    }

    /// Write the preferences when they changed.
    pub(crate) fn persist_prefs(&mut self) {
        // The toolbar's snap and the like change the live controls; follow them.
        if self.prefs == self.prefs_applied {
            self.sync_prefs_from_controls();
        }
        let Some(path) = self.prefs_path.clone() else {
            return;
        };
        if self.prefs == self.prefs_saved {
            return;
        }
        if let Err(e) = self.prefs.save(&path) {
            self.status_message = format!("Preferences not saved: {e}");
        }
        self.prefs_saved = self.prefs.clone();
    }

    /// The preferences window.
    pub(crate) fn render_prefs(&mut self, layout: &StudioLayout, input: UiInputState) {
        let window = Rect::new(0.0, 0.0, layout.screen_width as f32, layout.screen_height as f32);
        let area = if layout.viewport.is_non_empty() { layout.viewport } else { window };
        self.ui.input = input;
        let mut prefs = self.prefs.clone();
        let mut keymap = self.keymap.clone();
        let changed = self
            .prefs_panel
            .render(&mut self.ui, window, area, &mut prefs, &mut keymap);
        self.text_input_focused = true;
        if changed {
            prefs.bindings = keymap.overrides().clone();
            self.prefs = prefs;
        }
    }

    /// Draw the welcome screen or the hint overlay and act on what was picked.
    pub(crate) fn render_onboarding(&mut self, layout: &StudioLayout, input: UiInputState) {
        if self.pie.active {
            return;
        }
        let window = Rect::new(0.0, 0.0, layout.screen_width as f32, layout.screen_height as f32);
        if self.welcome_open() {
            self.ui.input = input;
            let recent = self.chrome.recent.clone();
            let picked = crate::welcome::render_welcome(&mut self.ui, window, layout.viewport, &recent);
            self.text_input_focused = true;
            if let Some(choice) = picked {
                self.welcome_choice(layout, choice);
            }
        } else if self.hints_open() {
            self.ui.input = input;
            let target = self.hint_target(layout, self.hint_step);
            let area = if layout.viewport.is_non_empty() { layout.viewport } else { window };
            match crate::welcome::render_hint(&mut self.ui, area, target, self.hint_step) {
                Some(crate::welcome::HintAction::Next) => self.hint_step += 1,
                Some(crate::welcome::HintAction::Back) => {
                    self.hint_step = self.hint_step.saturating_sub(1);
                }
                Some(crate::welcome::HintAction::Dismiss) => self.chrome.hints_done = true,
                None => {}
            }
        }
    }

    fn welcome_choice(&mut self, layout: &StudioLayout, choice: crate::welcome::WelcomeChoice) {
        use crate::welcome::WelcomeChoice as W;
        match choice {
            W::Empty => {
                self.command("scene_new", serde_json::json!({"discard": true}));
            }
            W::Template(t) => {
                self.load_template_asked(t);
            }
            W::OpenProject => {
                self.content_action(layout, crate::content_browser::BrowserAction::OpenProject);
            }
            W::OpenRecent(path) => {
                self.command("project_open", serde_json::json!({"path": path}));
            }
            W::Skip => {}
        }
        self.chrome.welcome_done = true;
        self.hint_step = 0;
    }
}

fn trim_num(v: f32) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}
