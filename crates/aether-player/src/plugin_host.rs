//! Plugin loading for the shipped player: discovers plugin folders next to the executable,
//! activates them in dependency order, ticks them every frame and shuts them down in reverse
//! when the player exits (on drop).
//!
//! Layout next to `aether-player`:
//! ```text
//! aether-plugins.json            project plugin settings (enable/disable, grants, trust store)
//! plugins/<id>/aether-plugin.json + bin/<os>/<library>
//! ```
//! `AETHER_PLUGIN_ROOT` overrides the folder that holds `aether-plugins.json` and `plugins/`.
//! The player never writes the lockfile or settings: shipping a build is read-only.

use aether_core::plugin::stats::StatsPlugin;
use aether_core::plugin::{ActivationReport, PluginRegistry, PluginTarget};
use aether_core::world_doc::UnifiedScene;
use std::path::{Path, PathBuf};

/// Env var that overrides where the player looks for plugins.
pub const PLUGIN_ROOT_ENV: &str = "AETHER_PLUGIN_ROOT";

/// Registry plus the activation result, owned by the player's main loop.
pub struct PlayerPlugins {
    registry: PluginRegistry,
    report: ActivationReport,
}

impl PlayerPlugins {
    /// Load first-party and installed plugins for `target` from the default root.
    pub fn load(target: PluginTarget) -> Self {
        Self::load_from(&default_root(), target)
    }

    pub fn load_from(root: &Path, target: PluginTarget) -> Self {
        let mut registry = PluginRegistry::new(target);
        if let Err(e) = registry.set_project_dir_readonly(root) {
            eprintln!("aether-player: plugin settings ignored: {e}");
        }
        if let Err(e) = registry.add_static(Box::new(StatsPlugin::new())) {
            eprintln!("aether-player: first-party plugin rejected: {e}");
        }
        for r in registry.discover_dir(&root.join("plugins")) {
            if let Err(e) = r {
                eprintln!("aether-player: plugin skipped: {e}");
            }
        }
        let report = registry.activate();
        for (id, why) in &report.problems {
            eprintln!("aether-player: plugin '{id}' not active: {why}");
        }
        Self { registry, report }
    }

    /// Run every plugin system for this frame against the live scene.
    pub fn tick(&mut self, dt: f32, scene: &mut UnifiedScene) {
        self.registry.tick(dt, scene);
    }

    pub fn registry(&self) -> &PluginRegistry {
        &self.registry
    }

    pub fn registry_mut(&mut self) -> &mut PluginRegistry {
        &mut self.registry
    }

    pub fn report(&self) -> &ActivationReport {
        &self.report
    }
}

/// `AETHER_PLUGIN_ROOT`, else the executable's folder.
pub fn default_root() -> PathBuf {
    if let Some(p) = std::env::var_os(PLUGIN_ROOT_ENV) {
        return PathBuf::from(p);
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_activates_static_plugin_ticks_it_and_honours_project_disable() {
        let root = std::env::temp_dir().join(format!("aether_player_plugins_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let mut p = PlayerPlugins::load_from(&root, PluginTarget::Client);
        assert_eq!(p.report().activated, vec!["aether.stats"]);
        let mut scene = UnifiedScene::new("player");
        scene.spawn("hero");
        p.tick(1.0 / 60.0, &mut scene);
        p.tick(1.0 / 60.0, &mut scene);
        let info = p.registry().list();
        assert_eq!(info[0].state, "active");
        assert_eq!(info[0].ticks_executed, 2);
        assert_eq!(p.registry_mut().call_tool("stats.snapshot", "{}", None).unwrap(), "{\"ticks\":2,\"entities\":1}");
        drop(p);
        assert!(!root.join("aether-plugins.lock").exists(), "the player must not write into the install");

        // A shipped project can disable a plugin through aether-plugins.json.
        std::fs::write(root.join("aether-plugins.json"), r#"{"plugins":{"aether.stats":{"enabled":false}}}"#).unwrap();
        let p = PlayerPlugins::load_from(&root, PluginTarget::Client);
        assert!(p.report().activated.is_empty());
        assert_eq!(p.registry().list()[0].state, "disabled");
        let _ = std::fs::remove_dir_all(&root);
    }
}
