//! Sample native plugin built on `aether-plugin-sdk`.
//!
//! * a per-frame system that counts ticks and reads the scene's entity count,
//! * agent tools: `sample.status`, `sample.spawn` (needs `world.write`), `sample.panic`,
//! * an importer for `.sample` files (upper-cases the bytes),
//! * `save_state`/`load_state` so the tick counter survives a hot reload.
//!
//! Build:  cargo build --release   (then copy the library into
//! `<project>/plugins/aether.sample.native/bin/<os>/sample_native.<dll|so|dylib>` next to
//! `aether-plugin.json`). The integration test in `crates/aether-plugin-sdk/tests` builds it
//! twice with different `SAMPLE_BUILD_TAG` values to exercise hot reload.

use aether_plugin_sdk::{export_plugin, Host, Level, Phase, Plugin};
use std::cell::Cell;
use std::rc::Rc;

/// Distinguishes builds in the hot-reload test (set with `SAMPLE_BUILD_TAG=v2 rustc ...`).
const BUILD_TAG: &str = match option_env!("SAMPLE_BUILD_TAG") {
    Some(t) => t,
    None => "dev",
};

struct Sample {
    ticks: Rc<Cell<u64>>,
    entities: Rc<Cell<u64>>,
}

impl Plugin for Sample {
    const ID: &'static str = "aether.sample.native";
    const VERSION: &'static str = BUILD_TAG;
    const AUTHOR: &'static str = "Aether";

    fn create(host: &Host) -> Result<Self, String> {
        let ticks = Rc::new(Cell::new(0u64));
        let entities = Rc::new(Cell::new(0u64));

        let (t, e, h) = (ticks.clone(), entities.clone(), *host);
        host.register_system("count", Phase::Update, move |_dt| {
            t.set(t.get() + 1);
            if let Ok(n) = h.world().entity_count() {
                e.set(n);
            }
            Ok(())
        })?;

        let (t, e, tag) = (ticks.clone(), entities.clone(), BUILD_TAG);
        host.register_tool("sample.status", "Report the sample plugin's build, tick count and entity count", move |_args| {
            Ok(format!("{{\"build\":\"{tag}\",\"ticks\":{},\"entities\":{}}}", t.get(), e.get()))
        })?;

        let h = *host;
        host.register_tool("sample.spawn", "Spawn an entity named 'sample' (needs world.write)", move |_args| {
            match h.world().spawn_entity("sample") {
                Ok(handle) => Ok(format!("{{\"spawned\":{handle}}}")),
                Err(e) => Err(format!("{{\"refused\":{},\"denied\":{}}}", e.0, e.is_denied())),
            }
        })?;

        // Deliberate: exercises panic isolation. The SDK catches this at the FFI boundary and the host
        // reports a tool error; crates/aether-plugin-sdk/tests/native_plugin.rs asserts the host survives.
        host.register_tool("sample.panic", "Panic inside a tool (the SDK contains it)", |_args| {
            panic!("sample.panic requested");
        })?;

        host.register_importer(".sample", |_path, data| Ok(data.to_ascii_uppercase()))?;

        host.log(Level::Info, &format!("sample plugin {BUILD_TAG} created"));
        Ok(Self { ticks, entities })
    }

    fn status(&self) -> String {
        format!("{BUILD_TAG}:ticks={}", self.ticks.get())
    }

    fn save_state(&self) -> Option<Vec<u8>> {
        Some(self.ticks.get().to_le_bytes().to_vec())
    }

    fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let bytes: [u8; 8] = data.try_into().map_err(|_| "state must be 8 bytes".to_string())?;
        self.ticks.set(u64::from_le_bytes(bytes));
        Ok(())
    }
}

export_plugin!(Sample);
