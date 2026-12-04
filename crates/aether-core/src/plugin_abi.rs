//! Stable C / Rust / WASM Plugin ABI v1 for third-party AetherEngine extensions.
//!
//! Provides a versioned `#[repr(C)]` host function table ([`AetherHostApiV1`]),
//! plugin descriptor ([`AetherPluginDescriptor`]), safe Rust trait ([`AetherPlugin`]),
//! and lifecycle-managed [`PluginRegistry`].

use std::ffi::c_char;

/// Current binary-compatible plugin ABI version.
pub const AETHER_PLUGIN_ABI_VERSION: u32 = 1;

/// C-ABI plugin metadata descriptor exported by native `.dll`/`.so`/`.dylib` or WASM plugins.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AetherPluginDescriptor {
    pub abi_version: u32,
    pub name: *const c_char,
    pub version: *const c_char,
    pub author: *const c_char,
    pub capabilities_mask: u64,
}

/// Bitmask flags describing capabilities requested by a plugin.
pub mod plugin_caps {
    pub const SCENE_READ: u64 = 1 << 0;
    pub const SCENE_WRITE: u64 = 1 << 1;
    pub const RENDER_PASS: u64 = 1 << 2;
    pub const EDITOR_PANEL: u64 = 1 << 3;
    pub const MCP_TOOL: u64 = 1 << 4;
    pub const AUDIO_DSP: u64 = 1 << 5;
}

/// C-ABI host callback table passed into plugins during `on_load`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AetherHostApiV1 {
    pub abi_version: u32,
    pub host_user_data: *mut std::ffi::c_void,
    pub log_utf8: Option<unsafe extern "C" fn(*mut std::ffi::c_void, u32, *const u8, usize)>,
    pub query_entity_count: Option<unsafe extern "C" fn(*mut std::ffi::c_void) -> u64>,
    pub spawn_named_entity:
        Option<unsafe extern "C" fn(*mut std::ffi::c_void, *const u8, usize) -> u64>,
}

/// Safe metadata snapshot for registered plugins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginInfo {
    pub id: String,
    pub version: String,
    pub author: String,
    pub abi_version: u32,
    pub capabilities_mask: u64,
    pub enabled: bool,
    pub ticks_executed: u64,
}

/// Safe Rust trait for in-process or bridged native/WASM AetherEngine plugins.
pub trait AetherPlugin: Send {
    fn info(&self) -> PluginInfo;
    fn on_load(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn on_tick(&mut self, _dt_sec: f32) {}
    fn on_unload(&mut self) {}
}

/// Registry enforcing ABI version checks, deterministic load order, and clean unload.
#[derive(Default)]
pub struct PluginRegistry {
    plugins: Vec<(PluginInfo, Box<dyn AetherPlugin>)>,
}

impl PluginRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, mut plugin: Box<dyn AetherPlugin>) -> Result<PluginInfo, String> {
        let info = plugin.info();
        if info.abi_version != AETHER_PLUGIN_ABI_VERSION {
            return Err(format!(
                "plugin '{}' ABI mismatch: got v{}, expected v{}",
                info.id, info.abi_version, AETHER_PLUGIN_ABI_VERSION
            ));
        }
        if info.id.trim().is_empty() {
            return Err("plugin id must not be empty".to_string());
        }
        if self.plugins.iter().any(|(existing, _)| existing.id == info.id) {
            return Err(format!("plugin '{}' is already registered", info.id));
        }
        plugin.on_load()?;
        self.plugins.push((info.clone(), plugin));
        Ok(info)
    }

    pub fn tick_all(&mut self, dt_sec: f32) {
        for (info, plugin) in &mut self.plugins {
            if info.enabled {
                plugin.on_tick(dt_sec);
                info.ticks_executed = info.ticks_executed.saturating_add(1);
            }
        }
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        if let Some((info, _)) = self.plugins.iter_mut().find(|(i, _)| i.id == id) {
            info.enabled = enabled;
            return true;
        }
        false
    }

    pub fn unload(&mut self, id: &str) -> bool {
        if let Some(pos) = self.plugins.iter().position(|(i, _)| i.id == id) {
            let (_, mut plugin) = self.plugins.remove(pos);
            plugin.on_unload();
            return true;
        }
        false
    }

    pub fn unload_all(&mut self) {
        let drained = std::mem::take(&mut self.plugins);
        for (_, mut plugin) in drained.into_iter().rev() {
            plugin.on_unload();
        }
    }

    pub fn list(&self) -> Vec<PluginInfo> {
        self.plugins.iter().map(|(i, _)| i.clone()).collect()
    }

    pub fn len(&self) -> usize {
        self.plugins.len()
    }

    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }
}

impl Drop for PluginRegistry {
    fn drop(&mut self) {
        self.unload_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    };

    struct DemoPlugin {
        id: String,
        abi: u32,
        ticks: Arc<AtomicU32>,
        unloaded: Arc<AtomicU32>,
    }

    impl AetherPlugin for DemoPlugin {
        fn info(&self) -> PluginInfo {
            PluginInfo {
                id: self.id.clone(),
                version: "1.0.0".to_string(),
                author: "Aether SDK".to_string(),
                abi_version: self.abi,
                capabilities_mask: plugin_caps::SCENE_READ | plugin_caps::EDITOR_PANEL,
                enabled: true,
                ticks_executed: 0,
            }
        }

        fn on_tick(&mut self, _dt_sec: f32) {
            self.ticks.fetch_add(1, Ordering::Relaxed);
        }

        fn on_unload(&mut self) {
            self.unloaded.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn plugin_abi_registry_enforces_version_and_lifecycle() {
        let ticks = Arc::new(AtomicU32::new(0));
        let unloaded = Arc::new(AtomicU32::new(0));
        let mut reg = PluginRegistry::new();

        // Reject incompatible ABI version
        let bad = DemoPlugin {
            id: "bad.plugin".to_string(),
            abi: 99,
            ticks: ticks.clone(),
            unloaded: unloaded.clone(),
        };
        assert!(reg.register(Box::new(bad)).is_err());
        assert!(reg.is_empty());

        // Accept ABI v1 plugin
        let good = DemoPlugin {
            id: "aether.demo".to_string(),
            abi: AETHER_PLUGIN_ABI_VERSION,
            ticks: ticks.clone(),
            unloaded: unloaded.clone(),
        };
        let info = reg.register(Box::new(good)).expect("register v1 plugin");
        assert_eq!(info.id, "aether.demo");
        reg.tick_all(1.0 / 60.0);
        reg.tick_all(1.0 / 60.0);
        assert_eq!(ticks.load(Ordering::Relaxed), 2);
        assert_eq!(reg.list()[0].ticks_executed, 2);

        assert!(reg.unload("aether.demo"));
        assert_eq!(unloaded.load(Ordering::Relaxed), 1);
        assert!(reg.is_empty());
    }
}
