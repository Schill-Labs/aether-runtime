//! The versioned C ABI between the engine and native plugins.
//!
//! * **v2 (current)**: a plugin exports `aether_plugin_entry(const AetherHostV2*) ->
//!   const AetherPluginV2*`. Both tables start with `u32 struct_size; u32 abi_version` and are
//!   append-only: new fields are only ever added at the end, so an older plugin keeps working
//!   against a newer host, and a plugin can check `host->struct_size` before using a newer field.
//! * **v1 (legacy)**: the original five exports (`aether_plugin_descriptor/create/tick/destroy/
//!   status`) with a three-callback host table. The loader still accepts v1 libraries; their
//!   callbacks are now wired to the same permission-checked host functions.
//!
//! The C header for plugin authors is `include/aether_plugin.h` in the `aether-plugin-sdk`
//! crate, generated from the same layouts and checked against these structs by a test.
//!
//! Every host function takes the per-plugin `ctx` pointer from `AetherHostV2::ctx` as its first
//! argument. The host identifies the calling plugin from it and enforces that plugin's
//! capabilities: a call without the capability returns [`HOST_ERR_DENIED`] and has no effect.

use std::ffi::{c_char, c_void};

/// Oldest native ABI revision the host still loads.
pub const ABI_MIN_SUPPORTED: u32 = 1;
/// Current native ABI revision.
pub const AETHER_PLUGIN_ABI_VERSION: u32 = 2;

pub const PLUGIN_ENTRY_SYMBOL: &std::ffi::CStr = c"aether_plugin_entry";
pub const PLUGIN_SYMBOL_DESCRIPTOR: &std::ffi::CStr = c"aether_plugin_descriptor";
pub const PLUGIN_SYMBOL_CREATE: &std::ffi::CStr = c"aether_plugin_create";
pub const PLUGIN_SYMBOL_TICK: &std::ffi::CStr = c"aether_plugin_tick";
pub const PLUGIN_SYMBOL_DESTROY: &std::ffi::CStr = c"aether_plugin_destroy";
pub const PLUGIN_SYMBOL_STATUS: &std::ffi::CStr = c"aether_plugin_status";

/// Success.
pub const HOST_OK: i32 = 0;
/// The calling plugin does not hold the capability this function needs.
pub const HOST_ERR_DENIED: i32 = -1;
/// The call needs scene access but no tick/world window is open.
pub const HOST_ERR_NO_WORLD: i32 = -2;
/// Null pointer, bad UTF-8 or out-of-range argument.
pub const HOST_ERR_INVALID: i32 = -3;
/// The handle or name does not exist.
pub const HOST_ERR_NOT_FOUND: i32 = -4;
/// The plugin is faulted or shutting down.
pub const HOST_ERR_FAULTED: i32 = -5;
/// Registration refused (duplicate name or registration window closed).
pub const HOST_ERR_REJECTED: i32 = -6;

/// Tick phases for registered systems.
pub const PHASE_PRE_UPDATE: u32 = 0;
pub const PHASE_UPDATE: u32 = 1;
pub const PHASE_POST_UPDATE: u32 = 2;

/// `int32_t system(void* user, float dt)`: return 0 on success; non-zero faults the plugin.
pub type FnSystem = unsafe extern "C" fn(*mut c_void, f32) -> i32;
/// `int32_t tool(void* user, const uint8_t* args_json, size_t len)`: write the result with
/// `host->output`, return 0 on success.
pub type FnTool = unsafe extern "C" fn(*mut c_void, *const u8, usize) -> i32;
/// `int32_t importer(void* user, path, path_len, data, data_len)`: write the result with
/// `host->output`, return 0 on success.
pub type FnImporter = unsafe extern "C" fn(*mut c_void, *const u8, usize, *const u8, usize) -> i32;

/// Host function table handed to a v2 plugin. Append-only.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AetherHostV2 {
    pub struct_size: u32,
    pub abi_version: u32,
    /// Opaque per-plugin context; pass it as the first argument of every host function.
    pub ctx: *mut c_void,
    /// Always allowed. `level`: 0 trace, 1 info, 2 warn, 3 error.
    pub log: Option<unsafe extern "C" fn(*mut c_void, u32, *const u8, usize)>,
    /// Append bytes to the result of the tool/importer currently running.
    pub output: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize) -> i32>,
    /// Needs `systems.register`. Arguments: name, name_len, phase, callback, user.
    pub register_system:
        Option<unsafe extern "C" fn(*mut c_void, *const u8, usize, u32, FnSystem, *mut c_void) -> i32>,
    /// Needs `tools.register`. Arguments: name, name_len, description, description_len, cb, user.
    pub register_tool: Option<
        unsafe extern "C" fn(*mut c_void, *const u8, usize, *const u8, usize, FnTool, *mut c_void) -> i32,
    >,
    /// Needs `assets.import`. Arguments: extension (e.g. ".tmx"), len, callback, user.
    pub register_importer:
        Option<unsafe extern "C" fn(*mut c_void, *const u8, usize, FnImporter, *mut c_void) -> i32>,
    /// Needs `world.read`. Writes the entity count through the out pointer.
    pub world_entity_count: Option<unsafe extern "C" fn(*mut c_void, *mut u64) -> i32>,
    /// Needs `world.read`. Finds an entity handle by name.
    pub world_find_entity: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut u64) -> i32>,
    /// Needs `world.read`. Writes x, y, z through the out pointer (three floats).
    pub world_get_position: Option<unsafe extern "C" fn(*mut c_void, u64, *mut f32) -> i32>,
    /// Needs `world.write`. Spawns a named entity and returns its handle.
    pub world_spawn_entity: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut u64) -> i32>,
    /// Needs `world.write`. Reads x, y, z from the pointer (three floats).
    pub world_set_position: Option<unsafe extern "C" fn(*mut c_void, u64, *const f32) -> i32>,
    /// Needs `world.read`. Reads a named scene scalar (game variable).
    pub world_get_scalar: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut f64) -> i32>,
    /// Needs `world.write`. Writes a named scene scalar (game variable).
    pub world_set_scalar: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize, f64) -> i32>,
}

/// Plugin table returned by `aether_plugin_entry`. Append-only. Optional entries may be null.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AetherPluginV2 {
    pub struct_size: u32,
    pub abi_version: u32,
    pub id: *const c_char,
    pub version: *const c_char,
    pub author: *const c_char,
    /// Legacy capability bits (informational; the manifest's capability strings are authoritative).
    pub capabilities_mask: u64,
    /// Required. Returns the plugin state pointer (may be null). May call registration functions.
    pub create: Option<unsafe extern "C" fn(*const AetherHostV2) -> *mut c_void>,
    /// Required. Releases the state.
    pub destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    /// Optional per-frame hook (in addition to registered systems). Non-zero return faults.
    pub tick: Option<unsafe extern "C" fn(*mut c_void, f32) -> i32>,
    /// Optional human-readable status line; returns bytes written (at most `cap`).
    pub status: Option<unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> usize>,
    /// Optional hot-reload state serializer. Returns the size needed; writes only when
    /// `cap >= size`. Must be free of side effects (the host calls it twice).
    pub save_state: Option<unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> usize>,
    /// Optional hot-reload state restore, called right after `create` of the new build.
    pub load_state: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize) -> i32>,
}

pub type FnPluginEntry = unsafe extern "C" fn(*const AetherHostV2) -> *const AetherPluginV2;

// ---- legacy v1 -------------------------------------------------------------------------------

/// C-ABI plugin metadata descriptor exported by v1 libraries.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AetherPluginDescriptor {
    pub abi_version: u32,
    pub name: *const c_char,
    pub version: *const c_char,
    pub author: *const c_char,
    pub capabilities_mask: u64,
}

/// Host callback table passed into v1 plugins during `aether_plugin_create`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AetherHostApiV1 {
    pub abi_version: u32,
    pub host_user_data: *mut c_void,
    pub log_utf8: Option<unsafe extern "C" fn(*mut c_void, u32, *const u8, usize)>,
    pub query_entity_count: Option<unsafe extern "C" fn(*mut c_void) -> u64>,
    pub spawn_named_entity: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize) -> u64>,
}

impl Default for AetherHostApiV1 {
    fn default() -> Self {
        Self {
            abi_version: 1,
            host_user_data: std::ptr::null_mut(),
            log_utf8: None,
            query_entity_count: None,
            spawn_named_entity: None,
        }
    }
}

pub(crate) type FnV1Descriptor = unsafe extern "C" fn() -> *const AetherPluginDescriptor;
pub(crate) type FnV1Create = unsafe extern "C" fn(*const AetherHostApiV1) -> *mut c_void;
pub(crate) type FnV1Tick = unsafe extern "C" fn(*mut c_void, f32);
pub(crate) type FnV1Destroy = unsafe extern "C" fn(*mut c_void);
pub(crate) type FnV1Status = unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> usize;

/// Layout facts the SDK crate's header generator checks against (`size_of` / field offsets).
pub fn abi_layout_summary() -> Vec<(&'static str, usize)> {
    use std::mem::{offset_of, size_of};
    vec![
        ("AetherHostV2.size", size_of::<AetherHostV2>()),
        ("AetherHostV2.ctx", offset_of!(AetherHostV2, ctx)),
        ("AetherHostV2.log", offset_of!(AetherHostV2, log)),
        ("AetherHostV2.world_set_scalar", offset_of!(AetherHostV2, world_set_scalar)),
        ("AetherPluginV2.size", size_of::<AetherPluginV2>()),
        ("AetherPluginV2.capabilities_mask", offset_of!(AetherPluginV2, capabilities_mask)),
        ("AetherPluginV2.create", offset_of!(AetherPluginV2, create)),
        ("AetherPluginV2.load_state", offset_of!(AetherPluginV2, load_state)),
    ]
}
