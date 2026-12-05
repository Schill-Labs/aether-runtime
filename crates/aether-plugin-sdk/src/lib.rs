//! Aether plugin SDK: safe Rust wrappers over the native plugin C ABI (v2).
//!
//! The crate has no dependencies, so a plugin `cdylib` links nothing from the engine. Write a
//! type implementing [`Plugin`], then export it with [`export_plugin!`]:
//!
//! ```ignore
//! use aether_plugin_sdk::{export_plugin, Host, Phase, Plugin};
//!
//! struct Counter { ticks: u64 }
//! impl Plugin for Counter {
//!     const ID: &'static str = "com.example.counter";
//!     const VERSION: &'static str = "1.0.0";
//!     fn create(host: &Host) -> Result<Self, String> {
//!         host.register_system("count", Phase::Update, |_dt| Ok(()))?;
//!         Ok(Self { ticks: 0 })
//!     }
//! }
//! export_plugin!(Counter);
//! ```
//!
//! The matching C header is [`c_header`] (checked in as `include/aether_plugin.h`).
//!
//! The struct layouts here must equal the host's (`aether_core::plugin::abi`); the
//! `abi_matches_host` integration test compares sizes and field offsets.

use std::ffi::{c_char, c_void, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;

pub mod header;
pub use header::c_header;

/// The ABI revision this SDK targets.
pub const ABI_VERSION: u32 = 2;

pub const HOST_OK: i32 = 0;
pub const HOST_ERR_DENIED: i32 = -1;
pub const HOST_ERR_NO_WORLD: i32 = -2;
pub const HOST_ERR_INVALID: i32 = -3;
pub const HOST_ERR_NOT_FOUND: i32 = -4;
pub const HOST_ERR_FAULTED: i32 = -5;
pub const HOST_ERR_REJECTED: i32 = -6;

pub type FnSystem = unsafe extern "C" fn(*mut c_void, f32) -> i32;
pub type FnTool = unsafe extern "C" fn(*mut c_void, *const u8, usize) -> i32;
pub type FnImporter = unsafe extern "C" fn(*mut c_void, *const u8, usize, *const u8, usize) -> i32;

/// Host function table (append-only; see the C header for documentation of each entry).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AetherHostV2 {
    pub struct_size: u32,
    pub abi_version: u32,
    pub ctx: *mut c_void,
    pub log: Option<unsafe extern "C" fn(*mut c_void, u32, *const u8, usize)>,
    pub output: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize) -> i32>,
    pub register_system:
        Option<unsafe extern "C" fn(*mut c_void, *const u8, usize, u32, FnSystem, *mut c_void) -> i32>,
    pub register_tool: Option<
        unsafe extern "C" fn(*mut c_void, *const u8, usize, *const u8, usize, FnTool, *mut c_void) -> i32,
    >,
    pub register_importer:
        Option<unsafe extern "C" fn(*mut c_void, *const u8, usize, FnImporter, *mut c_void) -> i32>,
    pub world_entity_count: Option<unsafe extern "C" fn(*mut c_void, *mut u64) -> i32>,
    pub world_find_entity: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut u64) -> i32>,
    pub world_get_position: Option<unsafe extern "C" fn(*mut c_void, u64, *mut f32) -> i32>,
    pub world_spawn_entity: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut u64) -> i32>,
    pub world_set_position: Option<unsafe extern "C" fn(*mut c_void, u64, *const f32) -> i32>,
    pub world_get_scalar: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut f64) -> i32>,
    pub world_set_scalar: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize, f64) -> i32>,
}

/// Plugin table returned from `aether_plugin_entry`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AetherPluginV2 {
    pub struct_size: u32,
    pub abi_version: u32,
    pub id: *const c_char,
    pub version: *const c_char,
    pub author: *const c_char,
    pub capabilities_mask: u64,
    pub create: Option<unsafe extern "C" fn(*const AetherHostV2) -> *mut c_void>,
    pub destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    pub tick: Option<unsafe extern "C" fn(*mut c_void, f32) -> i32>,
    pub status: Option<unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> usize>,
    pub save_state: Option<unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> usize>,
    pub load_state: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize) -> i32>,
}

/// Tick phase for registered systems.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    PreUpdate = 0,
    Update = 1,
    PostUpdate = 2,
}

/// Log severity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Trace = 0,
    Info = 1,
    Warn = 2,
    Error = 3,
}

/// A host function returned an error code (see the `HOST_ERR_*` constants).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostError(pub i32);

impl HostError {
    /// The plugin lacks the capability the call needs.
    pub fn is_denied(self) -> bool {
        self.0 == HOST_ERR_DENIED
    }
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match self.0 {
            HOST_ERR_DENIED => "denied (missing capability)",
            HOST_ERR_NO_WORLD => "no scene available right now",
            HOST_ERR_INVALID => "invalid argument",
            HOST_ERR_NOT_FOUND => "not found",
            HOST_ERR_FAULTED => "plugin faulted",
            HOST_ERR_REJECTED => "rejected",
            _ => "unknown host error",
        };
        write!(f, "host error {}: {what}", self.0)
    }
}

impl std::error::Error for HostError {}

impl From<HostError> for String {
    fn from(e: HostError) -> String {
        e.to_string()
    }
}

fn check(rc: i32) -> Result<(), HostError> {
    if rc == HOST_OK {
        Ok(())
    } else {
        Err(HostError(rc))
    }
}

/// Handle to the host. Copyable; valid for the plugin's lifetime.
#[derive(Clone, Copy)]
pub struct Host {
    raw: *const AetherHostV2,
}

// SAFETY: the host table is immutable and its functions are callable from the host's thread; the
// engine drives plugins from a single thread at a time.
unsafe impl Send for Host {}

type Dropper = (*mut c_void, unsafe fn(*mut c_void));
struct Closures(Vec<Dropper>);
// SAFETY: only touched under the mutex; the pointers are leaked boxes owned by this library.
unsafe impl Send for Closures {}
static CLOSURES: Mutex<Closures> = Mutex::new(Closures(Vec::new()));

fn keep<T>(boxed: Box<T>) -> *mut c_void {
    unsafe fn drop_box<T>(p: *mut c_void) {
        drop(unsafe { Box::from_raw(p as *mut T) });
    }
    let ptr = Box::into_raw(boxed) as *mut c_void;
    if let Ok(mut c) = CLOSURES.lock() {
        c.0.push((ptr, drop_box::<T>));
    }
    ptr
}

fn free_closures() {
    if let Ok(mut c) = CLOSURES.lock() {
        for (ptr, drop_fn) in c.0.drain(..) {
            unsafe { drop_fn(ptr) };
        }
    }
}

struct SystemBox {
    host: Host,
    f: Box<dyn FnMut(f32) -> Result<(), String>>,
}

type ToolFn = Box<dyn FnMut(&str) -> Result<String, String>>;
type ImporterFn = Box<dyn FnMut(&str, &[u8]) -> Result<Vec<u8>, String>>;

struct ToolBox {
    host: Host,
    f: ToolFn,
}

struct ImporterBox {
    host: Host,
    f: ImporterFn,
}

unsafe extern "C" fn system_trampoline(user: *mut c_void, dt: f32) -> i32 {
    let b = unsafe { &mut *(user as *mut SystemBox) };
    match catch_unwind(AssertUnwindSafe(|| (b.f)(dt))) {
        Ok(Ok(())) => 0,
        Ok(Err(e)) => {
            b.host.log(Level::Error, &format!("system error: {e}"));
            1
        }
        Err(_) => {
            b.host.log(Level::Error, "system panicked");
            2
        }
    }
}

unsafe extern "C" fn tool_trampoline(user: *mut c_void, args: *const u8, len: usize) -> i32 {
    let b = unsafe { &mut *(user as *mut ToolBox) };
    let text = if args.is_null() {
        ""
    } else {
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(args, len) }).unwrap_or("")
    };
    match catch_unwind(AssertUnwindSafe(|| (b.f)(text))) {
        Ok(Ok(out)) => {
            b.host.output(out.as_bytes());
            0
        }
        Ok(Err(e)) => {
            b.host.output(e.as_bytes());
            1
        }
        Err(_) => {
            b.host.output(b"tool panicked");
            2
        }
    }
}

unsafe extern "C" fn importer_trampoline(
    user: *mut c_void,
    path: *const u8,
    path_len: usize,
    data: *const u8,
    data_len: usize,
) -> i32 {
    let b = unsafe { &mut *(user as *mut ImporterBox) };
    let path = if path.is_null() {
        ""
    } else {
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(path, path_len) }).unwrap_or("")
    };
    let data: &[u8] = if data.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(data, data_len) } };
    match catch_unwind(AssertUnwindSafe(|| (b.f)(path, data))) {
        Ok(Ok(out)) => {
            b.host.output(&out);
            0
        }
        Ok(Err(e)) => {
            b.host.log(Level::Error, &format!("importer error: {e}"));
            1
        }
        Err(_) => 2,
    }
}

impl Host {
    /// Wrap the raw table pointer given to `create`.
    ///
    /// # Safety
    /// `raw` must be the pointer the host passed to the plugin, valid for the plugin's lifetime.
    pub unsafe fn from_raw(raw: *const AetherHostV2) -> Self {
        Self { raw }
    }

    fn table(&self) -> &AetherHostV2 {
        unsafe { &*self.raw }
    }

    /// Log a message (always allowed).
    pub fn log(&self, level: Level, message: &str) {
        let t = self.table();
        if let Some(f) = t.log {
            unsafe { f(t.ctx, level as u32, message.as_ptr(), message.len()) };
        }
    }

    fn output(&self, bytes: &[u8]) {
        let t = self.table();
        if let Some(f) = t.output {
            unsafe { f(t.ctx, bytes.as_ptr(), bytes.len()) };
        }
    }

    /// Register a per-frame system. Needs the `systems.register` capability.
    pub fn register_system(
        &self,
        name: &str,
        phase: Phase,
        f: impl FnMut(f32) -> Result<(), String> + 'static,
    ) -> Result<(), HostError> {
        let t = self.table();
        let reg = t.register_system.ok_or(HostError(HOST_ERR_INVALID))?;
        let user = keep(Box::new(SystemBox { host: *self, f: Box::new(f) }));
        check(unsafe { reg(t.ctx, name.as_ptr(), name.len(), phase as u32, system_trampoline, user) })
    }

    /// Register an agent/MCP tool: `f` gets the JSON argument text and returns result text.
    /// Needs the `tools.register` capability.
    pub fn register_tool(
        &self,
        name: &str,
        description: &str,
        f: impl FnMut(&str) -> Result<String, String> + 'static,
    ) -> Result<(), HostError> {
        let t = self.table();
        let reg = t.register_tool.ok_or(HostError(HOST_ERR_INVALID))?;
        let user = keep(Box::new(ToolBox { host: *self, f: Box::new(f) }));
        check(unsafe {
            reg(t.ctx, name.as_ptr(), name.len(), description.as_ptr(), description.len(), tool_trampoline, user)
        })
    }

    /// Register an asset importer for a file extension (".tmx" or "tmx"). Needs `assets.import`.
    pub fn register_importer(
        &self,
        extension: &str,
        f: impl FnMut(&str, &[u8]) -> Result<Vec<u8>, String> + 'static,
    ) -> Result<(), HostError> {
        let t = self.table();
        let reg = t.register_importer.ok_or(HostError(HOST_ERR_INVALID))?;
        let user = keep(Box::new(ImporterBox { host: *self, f: Box::new(f) }));
        check(unsafe { reg(t.ctx, extension.as_ptr(), extension.len(), importer_trampoline, user) })
    }

    /// Scene access through handles. Only valid inside systems and tools.
    pub fn world(&self) -> World {
        World { host: *self }
    }
}

/// Scene access (permission-checked by the host on every call).
#[derive(Clone, Copy)]
pub struct World {
    host: Host,
}

impl World {
    /// Needs `world.read`.
    pub fn entity_count(&self) -> Result<u64, HostError> {
        let t = self.host.table();
        let f = t.world_entity_count.ok_or(HostError(HOST_ERR_INVALID))?;
        let mut out = 0u64;
        check(unsafe { f(t.ctx, &mut out) })?;
        Ok(out)
    }

    /// Needs `world.read`.
    pub fn find_entity(&self, name: &str) -> Result<u64, HostError> {
        let t = self.host.table();
        let f = t.world_find_entity.ok_or(HostError(HOST_ERR_INVALID))?;
        let mut out = 0u64;
        check(unsafe { f(t.ctx, name.as_ptr(), name.len(), &mut out) })?;
        Ok(out)
    }

    /// Needs `world.read`.
    pub fn position(&self, entity: u64) -> Result<[f32; 3], HostError> {
        let t = self.host.table();
        let f = t.world_get_position.ok_or(HostError(HOST_ERR_INVALID))?;
        let mut out = [0f32; 3];
        check(unsafe { f(t.ctx, entity, out.as_mut_ptr()) })?;
        Ok(out)
    }

    /// Needs `world.write`.
    pub fn spawn_entity(&self, name: &str) -> Result<u64, HostError> {
        let t = self.host.table();
        let f = t.world_spawn_entity.ok_or(HostError(HOST_ERR_INVALID))?;
        let mut out = 0u64;
        check(unsafe { f(t.ctx, name.as_ptr(), name.len(), &mut out) })?;
        Ok(out)
    }

    /// Needs `world.write`.
    pub fn set_position(&self, entity: u64, pos: [f32; 3]) -> Result<(), HostError> {
        let t = self.host.table();
        let f = t.world_set_position.ok_or(HostError(HOST_ERR_INVALID))?;
        check(unsafe { f(t.ctx, entity, pos.as_ptr()) })
    }

    /// Needs `world.read`.
    pub fn scalar(&self, name: &str) -> Result<f64, HostError> {
        let t = self.host.table();
        let f = t.world_get_scalar.ok_or(HostError(HOST_ERR_INVALID))?;
        let mut out = 0f64;
        check(unsafe { f(t.ctx, name.as_ptr(), name.len(), &mut out) })?;
        Ok(out)
    }

    /// Needs `world.write`.
    pub fn set_scalar(&self, name: &str, value: f64) -> Result<(), HostError> {
        let t = self.host.table();
        let f = t.world_set_scalar.ok_or(HostError(HOST_ERR_INVALID))?;
        check(unsafe { f(t.ctx, name.as_ptr(), name.len(), value) })
    }
}

/// Implement this and call [`export_plugin!`].
pub trait Plugin: Sized + 'static {
    const ID: &'static str;
    const VERSION: &'static str;
    const AUTHOR: &'static str = "";
    /// Legacy v1 capability bits (informational).
    const CAPABILITIES_MASK: u64 = 0;

    /// Initialise; register systems, tools and importers here.
    fn create(host: &Host) -> Result<Self, String>;

    /// Optional per-frame hook, run in addition to registered systems.
    fn tick(&mut self, _host: &Host, _dt: f32) -> Result<(), String> {
        Ok(())
    }

    fn status(&self) -> String {
        String::new()
    }

    /// Serialize private state for hot reload. Must have no side effects (the host calls it twice).
    fn save_state(&self) -> Option<Vec<u8>> {
        None
    }

    /// Restore state saved by the previous build.
    fn load_state(&mut self, _data: &[u8]) -> Result<(), String> {
        Ok(())
    }
}

struct Instance<P: Plugin> {
    plugin: Option<P>,
    host: Host,
}

#[doc(hidden)]
pub mod rt {
    use super::*;

    pub unsafe extern "C" fn create<P: Plugin>(host: *const AetherHostV2) -> *mut c_void {
        let host = unsafe { Host::from_raw(host) };
        let plugin = match catch_unwind(AssertUnwindSafe(|| P::create(&host))) {
            Ok(Ok(p)) => Some(p),
            Ok(Err(e)) => {
                host.log(Level::Error, &format!("create failed: {e}"));
                None
            }
            Err(_) => {
                host.log(Level::Error, "create panicked");
                None
            }
        };
        Box::into_raw(Box::new(Instance { plugin, host })) as *mut c_void
    }

    pub unsafe extern "C" fn destroy<P: Plugin>(state: *mut c_void) {
        if !state.is_null() {
            drop(unsafe { Box::from_raw(state as *mut Instance<P>) });
        }
        free_closures();
    }

    pub unsafe extern "C" fn tick<P: Plugin>(state: *mut c_void, dt: f32) -> i32 {
        let Some(inst) = (unsafe { (state as *mut Instance<P>).as_mut() }) else { return 1 };
        let host = inst.host;
        let Some(p) = inst.plugin.as_mut() else { return 1 };
        match catch_unwind(AssertUnwindSafe(|| p.tick(&host, dt))) {
            Ok(Ok(())) => 0,
            Ok(Err(e)) => {
                host.log(Level::Error, &format!("tick error: {e}"));
                1
            }
            Err(_) => 2,
        }
    }

    unsafe fn write_bytes(bytes: &[u8], out: *mut u8, cap: usize) -> usize {
        if !out.is_null() && cap >= bytes.len() {
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len()) };
        }
        bytes.len()
    }

    pub unsafe extern "C" fn status<P: Plugin>(state: *mut c_void, out: *mut u8, cap: usize) -> usize {
        let Some(inst) = (unsafe { (state as *mut Instance<P>).as_ref() }) else { return 0 };
        let Some(p) = inst.plugin.as_ref() else { return 0 };
        let text = catch_unwind(AssertUnwindSafe(|| p.status())).unwrap_or_default();
        let bytes = text.as_bytes();
        let n = bytes.len().min(cap);
        unsafe { write_bytes(&bytes[..n], out, cap) }
    }

    pub unsafe extern "C" fn save_state<P: Plugin>(state: *mut c_void, out: *mut u8, cap: usize) -> usize {
        let Some(inst) = (unsafe { (state as *mut Instance<P>).as_ref() }) else { return 0 };
        let Some(p) = inst.plugin.as_ref() else { return 0 };
        match catch_unwind(AssertUnwindSafe(|| p.save_state())) {
            Ok(Some(bytes)) => unsafe { write_bytes(&bytes, out, cap) },
            _ => 0,
        }
    }

    pub unsafe extern "C" fn load_state<P: Plugin>(state: *mut c_void, data: *const u8, len: usize) -> i32 {
        let Some(inst) = (unsafe { (state as *mut Instance<P>).as_mut() }) else { return 1 };
        let Some(p) = inst.plugin.as_mut() else { return 1 };
        let bytes: &[u8] = if data.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(data, len) } };
        match catch_unwind(AssertUnwindSafe(|| p.load_state(bytes))) {
            Ok(Ok(())) => 0,
            _ => 1,
        }
    }

    /// Build the table for `P`, or `None` when the host is too old for this SDK.
    #[allow(clippy::not_unsafe_ptr_arg_deref)] // the host pointer is validated via `as_ref` and the ABI check
    pub fn build_table<P: Plugin>(host: *const AetherHostV2) -> Option<AetherPluginV2> {
        let h = unsafe { host.as_ref()? };
        if h.abi_version < ABI_VERSION || (h.struct_size as usize) < std::mem::size_of::<AetherHostV2>() {
            return None;
        }
        // Leaked once per library load; the OS reclaims it when the library unloads.
        let leak = |s: &str| CString::new(s).unwrap_or_default().into_raw() as *const c_char;
        Some(AetherPluginV2 {
            struct_size: std::mem::size_of::<AetherPluginV2>() as u32,
            abi_version: ABI_VERSION,
            id: leak(P::ID),
            version: leak(P::VERSION),
            author: leak(P::AUTHOR),
            capabilities_mask: P::CAPABILITIES_MASK,
            create: Some(create::<P>),
            destroy: Some(destroy::<P>),
            tick: Some(tick::<P>),
            status: Some(status::<P>),
            save_state: Some(save_state::<P>),
            load_state: Some(load_state::<P>),
        })
    }

    /// Storage for the exported table (a `static` in the plugin library).
    pub struct TableCell(pub std::sync::OnceLock<Option<AetherPluginV2>>);

    // SAFETY: the table holds function pointers and leaked C strings, immutable after init.
    unsafe impl Sync for TableCell {}

    impl TableCell {
        pub const fn new() -> Self {
            Self(std::sync::OnceLock::new())
        }

        pub fn get<P: Plugin>(&'static self, host: *const AetherHostV2) -> *const AetherPluginV2 {
            match self.0.get_or_init(|| build_table::<P>(host)) {
                Some(t) => t as *const AetherPluginV2,
                None => std::ptr::null(),
            }
        }
    }

    impl Default for TableCell {
        fn default() -> Self {
            Self::new()
        }
    }
}

/// Export `$ty` as the plugin of this library (defines `aether_plugin_entry`).
#[macro_export]
macro_rules! export_plugin {
    ($ty:ty) => {
        /// Plugin entry point looked up by the engine.
        ///
        /// # Safety
        /// Called by the host with a valid host table pointer.
        #[no_mangle]
        pub unsafe extern "C" fn aether_plugin_entry(
            host: *const $crate::AetherHostV2,
        ) -> *const $crate::AetherPluginV2 {
            static TABLE: $crate::rt::TableCell = $crate::rt::TableCell::new();
            TABLE.get::<$ty>(host)
        }
    };
}
