//! Plugin system core: manifest, three plugin tiers behind one registry, dependency and version
//! resolution, capability enforcement, state-preserving hot reload and package signing.
//!
//! Tiers:
//! 1. **Static** first-party plugins implement [`AetherPlugin`] and are compiled in.
//! 2. **Native** plugins are shared libraries behind the versioned C ABI in [`abi`]
//!    (Windows `LoadLibrary`, unix `dlopen`).
//! 3. **Sandbox** (Luau) plugins: the slot exists in [`manifest::PluginKind::Luau`]; the runtime
//!    is work package X2. There is no WASM tier: `Cargo.lock` has no WASM runtime.

pub mod abi;
pub mod host;
mod loader;
pub mod manifest;
pub mod package;
pub mod perms;
pub mod registry;
pub mod resolve;
pub mod sched;
pub mod semver;
pub mod sign;
pub mod stats;

pub use abi::{AetherHostApiV1, AetherHostV2, AetherPluginDescriptor, AetherPluginV2, AETHER_PLUGIN_ABI_VERSION};
pub use host::{AetherPlugin, ImporterInfo, LogEntry, PluginContext, PluginWorld, SystemCtx, SystemInfo, ToolInfo};
pub use manifest::{
    current_os, manifest_schema_json, DepSpec, ModuleDecl, ModuleKind, PluginKind, PluginManifest, PluginTarget,
    ENGINE_VERSION, MANIFEST_FILE,
};
pub use package::{
    sign_package, verify_package, PluginLock, ProjectPluginSettings, SignatureStatus, LOCK_FILE, SETTINGS_FILE,
};
pub use perms::{plugin_caps, Capability, PermissionSet};
pub use registry::{ActivationReport, PluginInfo, PluginRegistry, PluginState, ReloadReport};
pub use resolve::{resolve, Candidate, Resolution, ResolveError, ResolveInput};
pub use sched::{SystemDesc, SystemPhase, SystemRegistrar};
pub use semver::{Version, VersionReq};
