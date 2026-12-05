//! Compatibility shim: the plugin ABI and registry now live in [`crate::plugin`]
//! (`plugin/{abi,host,loader,manifest,package,perms,registry,resolve,sched,semver,sign}.rs`).
//! This module only re-exports the names older callers used.

pub use crate::plugin::{
    plugin_caps, AetherHostApiV1, AetherPlugin, AetherPluginDescriptor, PluginInfo, PluginRegistry,
    AETHER_PLUGIN_ABI_VERSION,
};
