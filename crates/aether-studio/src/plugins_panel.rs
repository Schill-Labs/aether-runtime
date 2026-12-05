//! Plugins panel: lists installed plugins (first-party static and native) with version, tier,
//! state, signature and permissions, and lets the author enable/disable them (persisted in the
//! project's `aether-plugins.json`), rescan the plugins folder and hot-reload a plugin.
//!
//! Drawn inside the Ship panel when its `Plugins` button is toggled (the editor's tab count is
//! fixed). All decisions live in [`PluginsPanel`] methods that take the registry, so they are
//! testable without a window; [`PluginsPanel::render`] only draws and forwards clicks.

use crate::ui::{PanelId, Rect, UiBuilder};
use aether_core::plugin::{PluginInfo, PluginRegistry};
use std::path::PathBuf;

const ROW_H: f32 = 20.0;

/// UI state of the Plugins panel.
pub struct PluginsPanel {
    /// Plugin id whose details are shown.
    pub selected: Option<String>,
    /// First visible row.
    pub scroll: usize,
    /// Project folder holding `aether-plugins.json` and `plugins/`.
    pub project_dir: PathBuf,
    pub status: String,
    bound: bool,
}

impl Default for PluginsPanel {
    fn default() -> Self {
        Self {
            selected: None,
            scroll: 0,
            project_dir: PathBuf::from("."),
            status: String::new(),
            bound: false,
        }
    }
}

impl PluginsPanel {
    fn bind_project(&mut self, reg: &mut PluginRegistry) -> Result<(), String> {
        if !self.bound {
            reg.set_project_dir(&self.project_dir)?;
            self.bound = true;
        }
        Ok(())
    }

    /// Discover plugin folders in `<project>/plugins`, then activate anything new.
    pub fn rescan(&mut self, reg: &mut PluginRegistry) {
        if let Err(e) = self.bind_project(reg) {
            self.status = e;
            return;
        }
        let mut found = 0usize;
        let mut errors: Vec<String> = Vec::new();
        for r in reg.discover_dir(&self.project_dir.join("plugins")) {
            match r {
                Ok(_) => found += 1,
                Err(e) if e.contains("already registered") => {}
                Err(e) => errors.push(e),
            }
        }
        let report = reg.activate();
        errors.extend(report.problems.iter().map(|(id, why)| format!("{id}: {why}")));
        self.status = format!(
            "Rescan: {found} new, {} activated{}",
            report.activated.len(),
            errors.first().map(|e| format!(" | {e}")).unwrap_or_default()
        );
    }

    /// Flip a plugin's project enablement (persisted) and apply it immediately.
    pub fn toggle(&mut self, reg: &mut PluginRegistry, id: &str) {
        if let Err(e) = self.bind_project(reg) {
            self.status = e;
            return;
        }
        let enabled_now = reg.list().iter().find(|p| p.id == id).is_some_and(|p| p.enabled);
        match reg.set_enabled(id, !enabled_now) {
            Ok(report) => {
                self.status = format!(
                    "{} {id}{}",
                    if enabled_now { "Disabled" } else { "Enabled" },
                    report.problems.first().map(|(_, w)| format!(" | {w}")).unwrap_or_default()
                );
            }
            Err(e) => self.status = e,
        }
    }

    /// Hot-reload one plugin, keeping its state; reports the measured time.
    pub fn reload(&mut self, reg: &mut PluginRegistry, id: &str) {
        self.status = match reg.reload(id, None) {
            Ok(r) => format!("Reloaded {id} in {:.2} ms (state restored: {})", r.micros as f64 / 1000.0, r.state_restored),
            Err(e) => e,
        };
    }

    /// Reload every plugin whose binary changed on disk.
    pub fn reload_changed(&mut self, reg: &mut PluginRegistry) {
        let results = reg.poll_hot_reloads();
        let ok = results.iter().filter(|r| r.is_ok()).count();
        self.status = match results.iter().find_map(|r| r.as_ref().err()) {
            Some(e) => format!("{ok} reloaded | {e}"),
            None => format!("{ok} plugin(s) hot-reloaded"),
        };
    }

    /// One-line summary per plugin, used by the row text and by tests.
    pub fn row_text(p: &PluginInfo) -> String {
        format!(
            "{}  v{}  {}  {}  {}  {} cap",
            p.display_name,
            p.version,
            p.tier,
            p.state,
            p.signature,
            p.granted.len()
        )
    }

    /// Detail lines for the selected plugin.
    pub fn detail_lines(p: &PluginInfo) -> Vec<String> {
        let mut lines = vec![
            format!(
                "{}  |  deps: {}  |  ticks {}  systems {}  tools {}  reloads {} (last {:.2} ms)  refused calls {}",
                p.id,
                if p.dependencies.is_empty() { "none".to_string() } else { p.dependencies.join(", ") },
                p.ticks_executed,
                p.systems,
                p.tools,
                p.reload_count,
                p.last_reload_micros as f64 / 1000.0,
                p.denied_calls
            ),
            format!(
                "Permissions granted: {}  |  declared: {}",
                if p.granted.is_empty() { "none".to_string() } else { p.granted.join(", ") },
                if p.declared.is_empty() { "none".to_string() } else { p.declared.join(", ") },
            ),
        ];
        if !p.status_text.is_empty() {
            lines.push(format!("Status: {}", p.status_text));
        }
        if !p.state_detail.is_empty() {
            lines.push(format!("Problem: {}", p.state_detail));
        }
        lines
    }

    /// Draw the panel into `area` and apply clicks to `reg`.
    pub fn render(&mut self, ui: &mut UiBuilder, reg: &mut PluginRegistry, area: Rect) {
        if area.h < ROW_H * 3.0 || area.w < 260.0 {
            return;
        }
        let plugins = reg.list();
        let mut y = area.y;
        ui.label(
            area.x,
            y + 3.0,
            ui.palette.text_primary,
            &format!("Plugins ({})  |  project: {}", plugins.len(), self.project_dir.display()),
        );
        let mut bx = area.right() - 2.0 * 104.0 - 4.0;
        if ui.button(PanelId::Viewport, "plugins.rescan", Rect::new(bx, y, 100.0, 18.0), "Rescan", false) {
            self.rescan(reg);
        }
        bx += 104.0;
        if ui.button(PanelId::Viewport, "plugins.reload_changed", Rect::new(bx, y, 100.0, 18.0), "Reload changed", false) {
            self.reload_changed(reg);
        }
        y += ROW_H + 2.0;

        let detail_h = if self.selected.is_some() { ROW_H * 3.5 } else { 0.0 };
        let list_h = (area.bottom() - y - detail_h - ROW_H).max(ROW_H);
        let visible = ((list_h / ROW_H) as usize).max(1);
        self.scroll = self.scroll.min(plugins.len().saturating_sub(visible));
        if plugins.len() > visible {
            if ui.button(PanelId::Viewport, "plugins.up", Rect::new(area.right() - 24.0, y, 22.0, 18.0), "^", false) {
                self.scroll = self.scroll.saturating_sub(1);
            }
            if ui.button(PanelId::Viewport, "plugins.down", Rect::new(area.right() - 24.0, y + ROW_H, 22.0, 18.0), "v", false) {
                self.scroll = (self.scroll + 1).min(plugins.len() - visible);
            }
        }
        let right_pad = if plugins.len() > visible { 28.0 } else { 0.0 };
        let btn_w = 62.0;
        for p in plugins.iter().skip(self.scroll).take(visible) {
            let selected = self.selected.as_deref() == Some(p.id.as_str());
            let text_w = (area.w - 2.0 * btn_w - 12.0 - right_pad).max(80.0);
            if ui.button(
                PanelId::Viewport,
                &format!("plugins.sel.{}", p.id),
                Rect::new(area.x, y, text_w, 18.0),
                &Self::row_text(p),
                selected,
            ) {
                self.selected = Some(p.id.clone());
            }
            let toggle_x = area.x + text_w + 4.0;
            if ui.button(
                PanelId::Viewport,
                &format!("plugins.toggle.{}", p.id),
                Rect::new(toggle_x, y, btn_w, 18.0),
                if p.enabled { "Disable" } else { "Enable" },
                false,
            ) {
                self.toggle(reg, &p.id);
            }
            if p.state == "active"
                && ui.button(
                    PanelId::Viewport,
                    &format!("plugins.reload.{}", p.id),
                    Rect::new(toggle_x + btn_w + 4.0, y, btn_w, 18.0),
                    "Reload",
                    false,
                )
            {
                self.reload(reg, &p.id);
            }
            y += ROW_H;
        }
        if let Some(p) = self.selected.as_ref().and_then(|id| plugins.iter().find(|p| &p.id == id)) {
            let warn = matches!(p.state.as_str(), "blocked" | "failed");
            for (i, line) in Self::detail_lines(p).iter().enumerate() {
                let color = if warn && line.starts_with("Problem") { ui.palette.accent_amber } else { ui.palette.text_muted };
                ui.label(area.x, y + 2.0 + i as f32 * 15.0, color, line);
            }
        }
        if !self.status.is_empty() {
            ui.label(area.x, area.bottom() - 16.0, ui.palette.accent_amber, &self.status);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_core::plugin::stats::StatsPlugin;
    use aether_core::plugin::PluginTarget;

    fn registry_with_stats(dir: &std::path::Path) -> PluginRegistry {
        let mut reg = PluginRegistry::new(PluginTarget::Editor);
        reg.add_static(Box::new(StatsPlugin::new())).unwrap();
        let _ = dir;
        reg
    }

    #[test]
    fn panel_lists_toggles_persists_and_reloads() {
        let dir = std::env::temp_dir().join(format!("aether_plugins_panel_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut reg = registry_with_stats(&dir);
        let mut panel = PluginsPanel { project_dir: dir.clone(), ..Default::default() };
        panel.rescan(&mut reg);
        let info = reg.list();
        assert_eq!(info.len(), 1);
        let text = PluginsPanel::row_text(&info[0]);
        assert!(text.contains("Scene Stats") && text.contains("v1.0.0") && text.contains("static") && text.contains("active") && text.contains("first-party"), "{text}");
        let lines = PluginsPanel::detail_lines(&info[0]);
        assert!(lines[1].contains("world.read"), "{lines:?}");

        panel.toggle(&mut reg, "aether.stats");
        assert_eq!(reg.list()[0].state, "disabled");
        assert!(panel.status.starts_with("Disabled"));
        let saved = std::fs::read_to_string(dir.join("aether-plugins.json")).unwrap();
        assert!(saved.contains("\"enabled\": false"), "{saved}");

        panel.toggle(&mut reg, "aether.stats");
        assert_eq!(reg.list()[0].state, "active");
        panel.reload(&mut reg, "aether.stats");
        assert!(panel.status.starts_with("Reloaded aether.stats"), "{}", panel.status);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
