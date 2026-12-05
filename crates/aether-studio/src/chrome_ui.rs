//! Drawing and handling of the slim chrome: the toolbar, the bottom strip, the drawer close
//! buttons, the contextual card for the selection, and the interface commands the palette runs.

use crate::app::StudioApp;
use crate::chrome::{ChromeState, Drawer, UiAction, STRIP_H};
use crate::os_integration::enumerate_monitors;
use crate::subsystems::{StudioTab, WorkspaceTool};
use crate::ui::{PanelId, Rect, StudioLayout};
use crate::ui_renderer::UiDrawList;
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

    /// The slim top toolbar: file and edit actions, gizmo modes, the editor tabs, and at the
    /// right edge the search (command palette) and focus buttons.
    pub(crate) fn render_toolbar(&mut self, layout: &StudioLayout) {
        if layout.hidden.contains(&PanelId::Toolbar) {
            return;
        }
        let tb = self.ui.panel_frame(PanelId::Toolbar, layout.toolbar, None);
        let top = layout.toolbar.y + 2.0;
        let th = layout.toolbar.h - 4.0;
        let right_labels = ["Search ^K", "Focus F11"];
        let right_w: f32 = right_labels
            .iter()
            .map(|l| self.bw(l) + 4.0)
            .sum();
        let limit = tb.right() + 2.0 - right_w;
        let mut tx = tb.x + 2.0;

        let buttons = [
            ("tb.open", "Open", false),
            ("tb.save", "Save", false),
            ("tb.import", "Import", false),
            ("tb.undo", "Undo", false),
            ("tb.redo", "Redo", false),
            (
                "tb.move",
                "Move(W)",
                !self.pie.active && self.gizmo.mode == GizmoMode::Translate,
            ),
            (
                "tb.rot",
                "Rot(E)",
                !self.pie.active && self.gizmo.mode == GizmoMode::Rotate,
            ),
            (
                "tb.scale",
                "Scale(R)",
                !self.pie.active && self.gizmo.mode == GizmoMode::Scale,
            ),
            ("tb.snap", "Snap", !self.pie.active && self.gizmo.snap_enabled),
            ("tb.tearoff", "TearOff", !self.viewport.tear_offs.is_empty()),
        ];
        for (id, label, active) in buttons {
            let bw = self.bw(label);
            if tx + bw > limit {
                break;
            }
            if self
                .ui
                .button(PanelId::Toolbar, id, Rect::new(tx, top, bw, th), label, active)
            {
                self.toolbar_action(id);
            }
            tx += bw + 4.0;
        }

        for tab in StudioTab::ALL {
            let tw = self.bw(tab.title());
            if tx + tw > limit {
                break;
            }
            if self.ui.button(
                PanelId::Toolbar,
                &format!("tb.tab.{tab:?}"),
                Rect::new(tx, top, tw, th),
                tab.title(),
                self.active_tab == tab,
            ) {
                self.active_tab = tab;
            }
            tx += tw + 3.0;
        }

        // Graphics preset quick toggles, only while there is room; the palette has them too.
        let preview = !self.viewport.shipped_look;
        let preset_btns = [
            ("tb.preset.game", "Game", !preview),
            (
                "tb.preset.ultra",
                "Ultra",
                preview && self.viewport.graphics_preset == GraphicsPreset::UltraCinema,
            ),
            (
                "tb.preset.pt",
                "PT",
                preview && self.viewport.graphics_preset == GraphicsPreset::PathTracer,
            ),
            ("tb.preset.sky", "Sky", self.viewport.atmosphere_enabled),
        ];
        for (id, label, active) in preset_btns {
            let pw = 54.0;
            if tx + pw > limit {
                break;
            }
            if self
                .ui
                .button(PanelId::Toolbar, id, Rect::new(tx, top, pw, th), label, active)
            {
                self.apply_preset(id.trim_start_matches("tb.preset."));
            }
            tx += pw + 3.0;
        }

        // Right edge: search and focus.
        let mut rx = tb.right() + 2.0;
        for (id, label, active) in [
            ("tb.focus", right_labels[1], self.chrome.focus),
            ("tb.palette", right_labels[0], self.palette.open),
        ] {
            let bw = self.bw(label);
            rx -= bw + 4.0;
            if rx < tb.x {
                break;
            }
            if self
                .ui
                .button(PanelId::Toolbar, id, Rect::new(rx, top, bw, th), label, active)
            {
                if id == "tb.focus" {
                    self.run_ui_action(UiAction::ToggleFocus);
                } else {
                    self.palette.show();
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
                if self.confirm_discard("Open") {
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
                for d in Drawer::ALL {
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

    /// The thin bottom strip: panel toggles, tool toggles, then the status line.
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
            let bw = self.bw(label);
            if x + bw > sb.right() {
                break;
            }
            if self.ui.button(
                PanelId::StatusBar,
                &format!("strip.panel.{}", d.cli_name()),
                Rect::new(x, top, bw, bh),
                label,
                self.chrome.is_open(d),
            ) {
                self.run_ui_action(UiAction::ToggleDrawer(d));
            }
            x += bw + 3.0;
        }
        x += 6.0;

        let tools = [
            ("tb.tool.mat", "Mat", WorkspaceTool::MaterialGraph),
            ("tb.tool.anim", "Anim", WorkspaceTool::AnimSequencer),
            ("tb.tool.terr", "Terr", WorkspaceTool::TerrainFoliage),
            ("tb.tool.ship", "Ship", WorkspaceTool::ShipAndPorter),
            ("tb.tool.world", "World", WorkspaceTool::WorldVfx),
            ("tb.tool.phys", "Phys", WorkspaceTool::PhysicsChars),
            ("tb.tool.cinemaaudio", "Cine+", WorkspaceTool::CinemaAudio),
            ("tb.tool.vault", "Vault", WorkspaceTool::VaultExport),
        ];
        for (id, label, tool) in tools {
            let bw = self.bw(label);
            if x + bw > sb.right() {
                break;
            }
            if self.ui.button(
                PanelId::StatusBar,
                id,
                Rect::new(x, top, bw, bh),
                label,
                self.workspace_tool == tool,
            ) {
                self.run_ui_action(UiAction::ToggleTool(tool));
            }
            x += bw + 3.0;
        }
        let bw = self.bw("Cine");
        if x + bw <= sb.right()
            && self.ui.button(
                PanelId::StatusBar,
                "tb.tool.cine",
                Rect::new(x, top, bw, bh),
                "Cine",
                self.show_cine_popover,
            )
        {
            self.run_ui_action(UiAction::ToggleCineCamera);
        }
        x += bw + 10.0;

        let line = format!(
            "{} | {} entities | undo {}/{} | {} | {}",
            self.status_message,
            self.host.unified().scene.len(),
            self.host.unified().editor.history.undo_len(),
            self.host.unified().editor.history.redo_len(),
            self.viewport.look_label(),
            self.host.license().effective_tier().display_name(),
        );
        let room = sb.right() - x - 6.0;
        if room > 40.0 {
            let scale = self.ui.ui_scale * 0.9;
            let line = fit_text(&line, scale, room);
            self.ui.draw.push_text(
                x,
                sb.y + (STRIP_H - 12.6 * self.ui.ui_scale) * 0.5,
                scale,
                self.ui.palette.text_muted,
                &line,
            );
        }
    }

    /// A small close button in the top right corner of each open drawer.
    pub(crate) fn render_drawer_close_buttons(&mut self, layout: &StudioLayout) {
        for d in Drawer::ALL {
            if layout.hidden.contains(&d.panel()) {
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
}
