//! `aether.stats`: the sample static (first-party, compiled-in) plugin.
//!
//! It shows the whole static-tier surface in a few lines: a manifest with declared capabilities,
//! a tick system that reads the scene through the host API, an agent tool (`stats.snapshot`) and
//! a frame counter preserved across reloads. It never writes to the scene (the editor ticks it
//! against the scene being edited), so it has no `world.write` capability. Both the editor and
//! the shipped player register it, so enabling/disabling it in a project is visible end to end.

use super::host::{AetherPlugin, PluginContext};
use super::manifest::PluginManifest;
use super::sched::{SystemDesc, SystemPhase};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

pub const STATS_PLUGIN_ID: &str = "aether.stats";

/// Counts frames and tracks the scene's entity count.
#[derive(Default)]
pub struct StatsPlugin {
    ticks: Arc<AtomicU64>,
    entities: Arc<AtomicU64>,
}

impl StatsPlugin {
    pub fn new() -> Self {
        Self::default()
    }
}

impl AetherPlugin for StatsPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut m = PluginManifest::new_static(STATS_PLUGIN_ID, "1.0.0");
        m.display_name = Some("Scene Stats".to_string());
        m.license = Some("MIT OR Apache-2.0".to_string());
        m.authors = vec!["Aether".to_string()];
        m.capabilities = ["systems.register", "tools.register", "world.read"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        m.contributes.agent_tools = vec!["stats.snapshot".to_string()];
        m.contributes.systems = vec!["publish".to_string()];
        m
    }

    fn build(&mut self, ctx: &mut PluginContext<'_>) -> Result<(), String> {
        let (ticks, entities) = (self.ticks.clone(), self.entities.clone());
        ctx.add_system(SystemDesc::new("publish", SystemPhase::PostUpdate), move |c| {
            ticks.fetch_add(1, Ordering::Relaxed);
            entities.store(c.world().entity_count(), Ordering::Relaxed);
            Ok(())
        })?;
        let (ticks, entities) = (self.ticks.clone(), self.entities.clone());
        ctx.add_tool("stats.snapshot", "Frames seen and entities counted by the stats plugin", move |_| {
            Ok(format!(
                "{{\"ticks\":{},\"entities\":{}}}",
                ticks.load(Ordering::Relaxed),
                entities.load(Ordering::Relaxed)
            ))
        })
    }

    fn save_state(&self) -> Option<Vec<u8>> {
        Some(self.ticks.load(Ordering::Relaxed).to_le_bytes().to_vec())
    }

    fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let bytes: [u8; 8] = data.try_into().map_err(|_| "stats state must be 8 bytes".to_string())?;
        self.ticks.store(u64::from_le_bytes(bytes), Ordering::Relaxed);
        Ok(())
    }

    fn status(&self) -> String {
        format!(
            "{} frames, {} entities",
            self.ticks.load(Ordering::Relaxed),
            self.entities.load(Ordering::Relaxed)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::{PluginRegistry, PluginTarget};
    use crate::world_doc::UnifiedScene;

    #[test]
    fn stats_plugin_reads_the_scene_and_survives_reload() {
        let mut reg = PluginRegistry::new(PluginTarget::Client);
        reg.add_static(Box::new(StatsPlugin::new())).unwrap();
        assert!(reg.activate().problems.is_empty());
        let mut scene = UnifiedScene::new("s");
        scene.spawn("a");
        for _ in 0..3 {
            reg.tick(0.016, &mut scene);
        }
        assert!(scene.game_vars.is_empty(), "stats must not write into the scene");
        assert_eq!(reg.call_tool("stats.snapshot", "{}", None).unwrap(), "{\"ticks\":3,\"entities\":1}");
        let report = reg.reload(STATS_PLUGIN_ID, None).unwrap();
        assert!(report.state_restored);
        assert!(reg.call_tool("stats.snapshot", "{}", None).unwrap().starts_with("{\"ticks\":3,"));
    }
}
