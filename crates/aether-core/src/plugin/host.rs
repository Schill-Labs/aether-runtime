//! Host side of the plugin API: the per-plugin call context, the permission-checked host
//! functions behind the C tables, the registrations plugins make, and the safe Rust
//! [`AetherPlugin`] trait for static first-party plugins.

use super::abi::*;
use super::manifest::PluginManifest;
use super::perms::{Capability, PermissionSet};
use super::sched::{SystemDesc, SystemPhase, SystemRegistrar};
use crate::world_doc::{EntityId, GameVarValue, UnifiedScene};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

// ---- scene access --------------------------------------------------------------------------

/// Scene data plugins can reach through opaque `u64` handles. Implemented for [`UnifiedScene`];
/// tests and servers can supply their own.
pub trait PluginWorld {
    fn entity_count(&self) -> u64;
    fn spawn_entity(&mut self, name: &str) -> u64;
    fn find_entity(&self, name: &str) -> Option<u64>;
    fn get_position(&self, handle: u64) -> Option<[f32; 3]>;
    fn set_position(&mut self, handle: u64, pos: [f32; 3]) -> bool;
    fn get_scalar(&self, name: &str) -> Option<f64>;
    fn set_scalar(&mut self, name: &str, value: f64);
}

impl PluginWorld for UnifiedScene {
    fn entity_count(&self) -> u64 {
        self.entities.len() as u64
    }

    fn spawn_entity(&mut self, name: &str) -> u64 {
        self.spawn(name).0
    }

    fn find_entity(&self, name: &str) -> Option<u64> {
        self.entities.values().find(|e| e.name == name).map(|e| e.id.0)
    }

    fn get_position(&self, handle: u64) -> Option<[f32; 3]> {
        self.get(EntityId(handle)).map(|e| e.transform.translation)
    }

    fn set_position(&mut self, handle: u64, pos: [f32; 3]) -> bool {
        match self.get_mut(EntityId(handle)) {
            Some(e) => {
                e.transform.translation = pos;
                true
            }
            None => false,
        }
    }

    fn get_scalar(&self, name: &str) -> Option<f64> {
        match self.game_vars.get(name)? {
            GameVarValue::Number(n) => Some(*n as f64),
            GameVarValue::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            GameVarValue::Str(_) => None,
        }
    }

    fn set_scalar(&mut self, name: &str, value: f64) {
        self.game_vars.insert(name.to_string(), GameVarValue::Number(value as f32));
    }
}

struct WorldSlot(Option<*mut (dyn PluginWorld + 'static)>);
// SAFETY: the pointer is only set for the duration of a single-threaded tick/tool call on the
// thread that owns the `&mut dyn PluginWorld` it came from, and cleared before that borrow ends.
unsafe impl Send for WorldSlot {}

/// Closes the world window when dropped.
pub(crate) struct WorldWindow<'a> {
    shared: &'a HostShared,
}

impl Drop for WorldWindow<'_> {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.shared.world.lock() {
            slot.0 = None;
        }
    }
}

// ---- registrations -------------------------------------------------------------------------

pub(crate) struct SendPtr(pub *mut c_void);
// SAFETY: plugin `user` pointers are only dereferenced by the plugin's own callbacks, which the
// registry calls from one thread at a time.
unsafe impl Send for SendPtr {}

/// Per-system context handed to Rust systems.
pub struct SystemCtx<'a> {
    pub dt: f32,
    pub plugin_id: &'a str,
    world: *mut (dyn PluginWorld + 'static),
    _marker: std::marker::PhantomData<&'a mut dyn PluginWorld>,
}

impl SystemCtx<'_> {
    /// The scene for this tick.
    pub fn world(&mut self) -> &mut dyn PluginWorld {
        // SAFETY: `world` came from the `&mut dyn PluginWorld` borrowed by `PluginRegistry::tick`,
        // which outlives this context and is not used elsewhere while systems run.
        unsafe { &mut *self.world }
    }
}

pub(crate) type RustSystem = Box<dyn FnMut(&mut SystemCtx<'_>) -> Result<(), String> + Send>;
pub(crate) type RustTool = Box<dyn FnMut(&str) -> Result<String, String> + Send>;
pub(crate) type RustImporter = Box<dyn FnMut(&str, &[u8]) -> Result<Vec<u8>, String> + Send>;

pub(crate) enum SystemImpl {
    Native { cb: FnSystem, user: SendPtr },
    Rust(RustSystem),
}

pub(crate) enum ToolImpl {
    Native { cb: FnTool, user: SendPtr },
    Rust(RustTool),
}

pub(crate) enum ImporterImpl {
    Native { cb: FnImporter, user: SendPtr },
    Rust(RustImporter),
}

pub(crate) enum Registration {
    System { plugin: String, desc: SystemDesc, imp: SystemImpl },
    Tool { plugin: String, name: String, description: String, imp: ToolImpl },
    Importer { plugin: String, extension: String, imp: ImporterImpl },
}

/// A registered tool as listed to the agent surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
    pub plugin: String,
}

/// A registered importer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImporterInfo {
    pub extension: String,
    pub plugin: String,
}

/// A registered system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemInfo {
    pub plugin: String,
    pub name: String,
    pub phase: SystemPhase,
}

/// One captured log line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogEntry {
    pub plugin: String,
    pub level: u32,
    pub message: String,
}

const LOG_CAPACITY: usize = 512;
const MAX_NAME_LEN: usize = 128;
const MAX_STRING_LEN: usize = 1 << 20;

/// State shared by all plugin call contexts of one registry.
pub(crate) struct HostShared {
    world: Mutex<WorldSlot>,
    pending: Mutex<Vec<Registration>>,
    names: Mutex<BTreeSet<String>>,
    log: Mutex<VecDeque<LogEntry>>,
    output: Mutex<Vec<u8>>,
    resources: Mutex<BTreeMap<String, serde_json::Value>>,
}

impl HostShared {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            world: Mutex::new(WorldSlot(None)),
            pending: Mutex::new(Vec::new()),
            names: Mutex::new(BTreeSet::new()),
            log: Mutex::new(VecDeque::new()),
            output: Mutex::new(Vec::new()),
            resources: Mutex::new(BTreeMap::new()),
        })
    }

    /// Make `world` reachable from host functions until the returned guard drops.
    pub(crate) fn open_world(&self, world: &mut dyn PluginWorld) -> (WorldWindow<'_>, *mut (dyn PluginWorld + 'static)) {
        let raw: *mut (dyn PluginWorld + '_) = world;
        // SAFETY: lifetime erasure; the guard clears the slot before the borrow can end and the
        // caller must not use `world` again until the guard is dropped.
        let raw: *mut (dyn PluginWorld + 'static) = unsafe { std::mem::transmute(raw) };
        if let Ok(mut slot) = self.world.lock() {
            slot.0 = Some(raw);
        }
        (WorldWindow { shared: self }, raw)
    }

    pub(crate) fn take_pending(&self) -> Vec<Registration> {
        self.pending.lock().map(|mut p| std::mem::take(&mut *p)).unwrap_or_default()
    }

    pub(crate) fn release_name(&self, key: &str) {
        if let Ok(mut n) = self.names.lock() {
            n.remove(key);
        }
    }

    pub(crate) fn push_log(&self, plugin: &str, level: u32, message: String) {
        if let Ok(mut log) = self.log.lock() {
            if log.len() >= LOG_CAPACITY {
                log.pop_front();
            }
            log.push_back(LogEntry { plugin: plugin.to_string(), level, message });
        }
    }

    pub(crate) fn recent_logs(&self) -> Vec<LogEntry> {
        self.log.lock().map(|l| l.iter().cloned().collect()).unwrap_or_default()
    }

    pub(crate) fn take_output(&self) -> Vec<u8> {
        self.output.lock().map(|mut o| std::mem::take(&mut *o)).unwrap_or_default()
    }

    pub(crate) fn clear_output(&self) {
        if let Ok(mut o) = self.output.lock() {
            o.clear();
        }
    }
}

/// Per-plugin context; its address is the `ctx` pointer plugins hold. Boxed by the registry so
/// the address stays stable for the plugin's life.
pub(crate) struct PluginCallCtx {
    pub plugin_id: String,
    pub perms: RwLock<PermissionSet>,
    pub shared: Arc<HostShared>,
    pub denied: AtomicU64,
    pub faulted: AtomicBool,
}

impl PluginCallCtx {
    pub(crate) fn new(plugin_id: &str, perms: PermissionSet, shared: Arc<HostShared>) -> Box<Self> {
        Box::new(Self {
            plugin_id: plugin_id.to_string(),
            perms: RwLock::new(perms),
            shared,
            denied: AtomicU64::new(0),
            faulted: AtomicBool::new(false),
        })
    }

    pub(crate) fn as_ptr(&self) -> *mut c_void {
        self as *const Self as *mut c_void
    }

    fn require(&self, cap: &Capability) -> Result<(), i32> {
        if self.faulted.load(Ordering::Relaxed) {
            return Err(HOST_ERR_FAULTED);
        }
        let allowed = self.perms.read().map(|p| p.allows(cap)).unwrap_or(false);
        if allowed {
            Ok(())
        } else {
            self.denied.fetch_add(1, Ordering::Relaxed);
            self.shared.push_log(&self.plugin_id, 2, format!("refused host call: missing capability '{cap}'"));
            Err(HOST_ERR_DENIED)
        }
    }

    fn with_world<R>(&self, f: impl FnOnce(&mut dyn PluginWorld) -> R) -> Result<R, i32> {
        let ptr = self.shared.world.lock().ok().and_then(|s| s.0).ok_or(HOST_ERR_NO_WORLD)?;
        // SAFETY: the slot is only populated while `PluginRegistry::tick`/`call_tool` hold the
        // matching `&mut dyn PluginWorld` and run on this thread; no other reference is live.
        Ok(f(unsafe { &mut *ptr }))
    }

    fn claim_name(&self, key: String) -> Result<(), i32> {
        let mut names = self.shared.names.lock().map_err(|_| HOST_ERR_REJECTED)?;
        if names.insert(key) {
            Ok(())
        } else {
            Err(HOST_ERR_REJECTED)
        }
    }

    fn queue(&self, r: Registration) {
        if let Ok(mut p) = self.shared.pending.lock() {
            p.push(r);
        }
    }
}

fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_NAME_LEN
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':' | '/'))
}

unsafe fn ctx_ref<'a>(ctx: *mut c_void) -> Option<&'a PluginCallCtx> {
    // SAFETY: caller passes the pointer the host gave the plugin (a live boxed PluginCallCtx).
    unsafe { (ctx as *const PluginCallCtx).as_ref() }
}

unsafe fn str_arg<'a>(ptr: *const u8, len: usize) -> Option<&'a str> {
    if ptr.is_null() || len > MAX_STRING_LEN {
        return None;
    }
    // SAFETY: caller-provided (ptr, len) pair; null and absurd lengths are rejected above.
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) }).ok()
}

macro_rules! host_fn_prelude {
    ($ctx:ident, $c:ident) => {
        let Some($c) = (unsafe { ctx_ref($ctx) }) else {
            return HOST_ERR_INVALID;
        };
    };
}

pub(crate) unsafe extern "C" fn host_log(ctx: *mut c_void, level: u32, msg: *const u8, len: usize) {
    let Some(c) = (unsafe { ctx_ref(ctx) }) else { return };
    if let Some(text) = unsafe { str_arg(msg, len) } {
        c.shared.push_log(&c.plugin_id, level.min(3), text.to_string());
    }
}

pub(crate) unsafe extern "C" fn host_output(ctx: *mut c_void, data: *const u8, len: usize) -> i32 {
    host_fn_prelude!(ctx, c);
    if data.is_null() && len > 0 || len > MAX_STRING_LEN {
        return HOST_ERR_INVALID;
    }
    let bytes: &[u8] = if len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(data, len) } };
    match c.shared.output.lock() {
        Ok(mut o) if o.len() + len <= 16 * MAX_STRING_LEN => {
            o.extend_from_slice(bytes);
            HOST_OK
        }
        _ => HOST_ERR_REJECTED,
    }
}

pub(crate) unsafe extern "C" fn host_register_system(
    ctx: *mut c_void,
    name: *const u8,
    name_len: usize,
    phase: u32,
    cb: FnSystem,
    user: *mut c_void,
) -> i32 {
    host_fn_prelude!(ctx, c);
    if let Err(e) = c.require(&Capability::SystemsRegister) {
        return e;
    }
    let (Some(name), Some(phase)) = (unsafe { str_arg(name, name_len) }, SystemPhase::from_u32(phase)) else {
        return HOST_ERR_INVALID;
    };
    if !valid_name(name) {
        return HOST_ERR_INVALID;
    }
    if let Err(e) = c.claim_name(format!("system:{}::{name}", c.plugin_id)) {
        return e;
    }
    c.queue(Registration::System {
        plugin: c.plugin_id.clone(),
        desc: SystemDesc::new(name, phase),
        imp: SystemImpl::Native { cb, user: SendPtr(user) },
    });
    HOST_OK
}

pub(crate) unsafe extern "C" fn host_register_tool(
    ctx: *mut c_void,
    name: *const u8,
    name_len: usize,
    desc: *const u8,
    desc_len: usize,
    cb: FnTool,
    user: *mut c_void,
) -> i32 {
    host_fn_prelude!(ctx, c);
    if let Err(e) = c.require(&Capability::ToolsRegister) {
        return e;
    }
    let (Some(name), Some(desc)) = (unsafe { str_arg(name, name_len) }, unsafe { str_arg(desc, desc_len) }) else {
        return HOST_ERR_INVALID;
    };
    if !valid_name(name) {
        return HOST_ERR_INVALID;
    }
    if let Err(e) = c.claim_name(format!("tool:{name}")) {
        return e;
    }
    c.queue(Registration::Tool {
        plugin: c.plugin_id.clone(),
        name: name.to_string(),
        description: desc.to_string(),
        imp: ToolImpl::Native { cb, user: SendPtr(user) },
    });
    HOST_OK
}

pub(crate) unsafe extern "C" fn host_register_importer(
    ctx: *mut c_void,
    ext: *const u8,
    ext_len: usize,
    cb: FnImporter,
    user: *mut c_void,
) -> i32 {
    host_fn_prelude!(ctx, c);
    if let Err(e) = c.require(&Capability::AssetsImport) {
        return e;
    }
    let Some(ext) = (unsafe { str_arg(ext, ext_len) }) else {
        return HOST_ERR_INVALID;
    };
    let ext = ext.trim_start_matches('.').to_ascii_lowercase();
    if !valid_name(&ext) {
        return HOST_ERR_INVALID;
    }
    if let Err(e) = c.claim_name(format!("importer:{ext}")) {
        return e;
    }
    c.queue(Registration::Importer {
        plugin: c.plugin_id.clone(),
        extension: ext,
        imp: ImporterImpl::Native { cb, user: SendPtr(user) },
    });
    HOST_OK
}

pub(crate) unsafe extern "C" fn host_world_entity_count(ctx: *mut c_void, out: *mut u64) -> i32 {
    host_fn_prelude!(ctx, c);
    if let Err(e) = c.require(&Capability::WorldRead) {
        return e;
    }
    if out.is_null() {
        return HOST_ERR_INVALID;
    }
    match c.with_world(|w| w.entity_count()) {
        Ok(n) => {
            unsafe { *out = n };
            HOST_OK
        }
        Err(e) => e,
    }
}

pub(crate) unsafe extern "C" fn host_world_find_entity(
    ctx: *mut c_void,
    name: *const u8,
    len: usize,
    out: *mut u64,
) -> i32 {
    host_fn_prelude!(ctx, c);
    if let Err(e) = c.require(&Capability::WorldRead) {
        return e;
    }
    let Some(name) = (unsafe { str_arg(name, len) }) else {
        return HOST_ERR_INVALID;
    };
    if out.is_null() {
        return HOST_ERR_INVALID;
    }
    match c.with_world(|w| w.find_entity(name)) {
        Ok(Some(h)) => {
            unsafe { *out = h };
            HOST_OK
        }
        Ok(None) => HOST_ERR_NOT_FOUND,
        Err(e) => e,
    }
}

pub(crate) unsafe extern "C" fn host_world_get_position(ctx: *mut c_void, handle: u64, out: *mut f32) -> i32 {
    host_fn_prelude!(ctx, c);
    if let Err(e) = c.require(&Capability::WorldRead) {
        return e;
    }
    if out.is_null() {
        return HOST_ERR_INVALID;
    }
    match c.with_world(|w| w.get_position(handle)) {
        Ok(Some(p)) => {
            unsafe { std::ptr::copy_nonoverlapping(p.as_ptr(), out, 3) };
            HOST_OK
        }
        Ok(None) => HOST_ERR_NOT_FOUND,
        Err(e) => e,
    }
}

pub(crate) unsafe extern "C" fn host_world_spawn_entity(
    ctx: *mut c_void,
    name: *const u8,
    len: usize,
    out: *mut u64,
) -> i32 {
    host_fn_prelude!(ctx, c);
    if let Err(e) = c.require(&Capability::WorldWrite) {
        return e;
    }
    let Some(name) = (unsafe { str_arg(name, len) }) else {
        return HOST_ERR_INVALID;
    };
    if out.is_null() {
        return HOST_ERR_INVALID;
    }
    match c.with_world(|w| w.spawn_entity(name)) {
        Ok(h) => {
            unsafe { *out = h };
            HOST_OK
        }
        Err(e) => e,
    }
}

pub(crate) unsafe extern "C" fn host_world_set_position(ctx: *mut c_void, handle: u64, pos: *const f32) -> i32 {
    host_fn_prelude!(ctx, c);
    if let Err(e) = c.require(&Capability::WorldWrite) {
        return e;
    }
    if pos.is_null() {
        return HOST_ERR_INVALID;
    }
    let p = unsafe { [*pos, *pos.add(1), *pos.add(2)] };
    if p.iter().any(|v| !v.is_finite()) {
        return HOST_ERR_INVALID;
    }
    match c.with_world(|w| w.set_position(handle, p)) {
        Ok(true) => HOST_OK,
        Ok(false) => HOST_ERR_NOT_FOUND,
        Err(e) => e,
    }
}

pub(crate) unsafe extern "C" fn host_world_get_scalar(
    ctx: *mut c_void,
    name: *const u8,
    len: usize,
    out: *mut f64,
) -> i32 {
    host_fn_prelude!(ctx, c);
    if let Err(e) = c.require(&Capability::WorldRead) {
        return e;
    }
    let Some(name) = (unsafe { str_arg(name, len) }) else {
        return HOST_ERR_INVALID;
    };
    if out.is_null() {
        return HOST_ERR_INVALID;
    }
    match c.with_world(|w| w.get_scalar(name)) {
        Ok(Some(v)) => {
            unsafe { *out = v };
            HOST_OK
        }
        Ok(None) => HOST_ERR_NOT_FOUND,
        Err(e) => e,
    }
}

pub(crate) unsafe extern "C" fn host_world_set_scalar(ctx: *mut c_void, name: *const u8, len: usize, v: f64) -> i32 {
    host_fn_prelude!(ctx, c);
    if let Err(e) = c.require(&Capability::WorldWrite) {
        return e;
    }
    let Some(name) = (unsafe { str_arg(name, len) }) else {
        return HOST_ERR_INVALID;
    };
    if !v.is_finite() {
        return HOST_ERR_INVALID;
    }
    match c.with_world(|w| w.set_scalar(name, v)) {
        Ok(()) => HOST_OK,
        Err(e) => e,
    }
}

// v1 legacy callbacks: same permission checks, v1 signatures (`host_user_data` is the ctx).
pub(crate) unsafe extern "C" fn v1_query_entity_count(ctx: *mut c_void) -> u64 {
    let mut n = 0u64;
    if unsafe { host_world_entity_count(ctx, &mut n) } == HOST_OK {
        n
    } else {
        0
    }
}

pub(crate) unsafe extern "C" fn v1_spawn_named_entity(ctx: *mut c_void, name: *const u8, len: usize) -> u64 {
    let mut h = 0u64;
    if unsafe { host_world_spawn_entity(ctx, name, len, &mut h) } == HOST_OK {
        h
    } else {
        0
    }
}

/// Build the v2 host table for one plugin.
pub(crate) fn host_table_v2(ctx: &PluginCallCtx) -> AetherHostV2 {
    AetherHostV2 {
        struct_size: std::mem::size_of::<AetherHostV2>() as u32,
        abi_version: AETHER_PLUGIN_ABI_VERSION,
        ctx: ctx.as_ptr(),
        log: Some(host_log),
        output: Some(host_output),
        register_system: Some(host_register_system),
        register_tool: Some(host_register_tool),
        register_importer: Some(host_register_importer),
        world_entity_count: Some(host_world_entity_count),
        world_find_entity: Some(host_world_find_entity),
        world_get_position: Some(host_world_get_position),
        world_spawn_entity: Some(host_world_spawn_entity),
        world_set_position: Some(host_world_set_position),
        world_get_scalar: Some(host_world_get_scalar),
        world_set_scalar: Some(host_world_set_scalar),
    }
}

/// Build the v1 host table for one legacy plugin.
pub(crate) fn host_table_v1(ctx: &PluginCallCtx) -> AetherHostApiV1 {
    AetherHostApiV1 {
        abi_version: 1,
        host_user_data: ctx.as_ptr(),
        log_utf8: Some(host_log),
        query_entity_count: Some(v1_query_entity_count),
        spawn_named_entity: Some(v1_spawn_named_entity),
    }
}

// ---- static (first-party) plugins ------------------------------------------------------------

/// What a static plugin sees while it initialises: the same permission-checked API native
/// plugins get through the C table.
pub struct PluginContext<'a> {
    call: &'a PluginCallCtx,
}

impl<'a> PluginContext<'a> {
    pub(crate) fn new(call: &'a PluginCallCtx) -> Self {
        Self { call }
    }

    pub fn plugin_id(&self) -> &str {
        &self.call.plugin_id
    }

    pub fn log(&self, level: u32, message: &str) {
        self.call.shared.push_log(&self.call.plugin_id, level.min(3), message.to_string());
    }

    /// Register a tick system. Needs `systems.register`.
    pub fn add_system(
        &mut self,
        desc: SystemDesc,
        run: impl FnMut(&mut SystemCtx<'_>) -> Result<(), String> + Send + 'static,
    ) -> Result<(), String> {
        SystemRegistrar::register_system(self, &self.call.plugin_id.clone(), desc, Box::new(run))
    }

    /// Register an agent/MCP tool (`args` is the JSON argument text, the result is JSON text).
    /// Needs `tools.register`.
    pub fn add_tool(
        &mut self,
        name: &str,
        description: &str,
        run: impl FnMut(&str) -> Result<String, String> + Send + 'static,
    ) -> Result<(), String> {
        self.call.require(&Capability::ToolsRegister).map_err(|e| denied_msg(&self.call.plugin_id, "tools.register", e))?;
        if !valid_name(name) {
            return Err(format!("invalid tool name '{name}'"));
        }
        self.call.claim_name(format!("tool:{name}")).map_err(|_| format!("tool '{name}' is already registered"))?;
        self.call.queue(Registration::Tool {
            plugin: self.call.plugin_id.clone(),
            name: name.to_string(),
            description: description.to_string(),
            imp: ToolImpl::Rust(Box::new(run)),
        });
        Ok(())
    }

    /// Register an asset importer for a file extension. Needs `assets.import`.
    pub fn add_importer(
        &mut self,
        extension: &str,
        run: impl FnMut(&str, &[u8]) -> Result<Vec<u8>, String> + Send + 'static,
    ) -> Result<(), String> {
        self.call.require(&Capability::AssetsImport).map_err(|e| denied_msg(&self.call.plugin_id, "assets.import", e))?;
        let ext = extension.trim_start_matches('.').to_ascii_lowercase();
        if !valid_name(&ext) {
            return Err(format!("invalid importer extension '{extension}'"));
        }
        self.call.claim_name(format!("importer:{ext}")).map_err(|_| format!("importer for '.{ext}' is already registered"))?;
        self.call.queue(Registration::Importer {
            plugin: self.call.plugin_id.clone(),
            extension: ext,
            imp: ImporterImpl::Rust(Box::new(run)),
        });
        Ok(())
    }

    /// Store a named engine-owned resource (JSON). Other plugins and tools can read it.
    pub fn set_resource(&self, key: &str, value: serde_json::Value) {
        if let Ok(mut r) = self.call.shared.resources.lock() {
            r.insert(format!("{}/{key}", self.call.plugin_id), value);
        }
    }

    pub fn resource(&self, plugin_id: &str, key: &str) -> Option<serde_json::Value> {
        self.call.shared.resources.lock().ok()?.get(&format!("{plugin_id}/{key}")).cloned()
    }
}

fn denied_msg(plugin: &str, cap: &str, code: i32) -> String {
    if code == HOST_ERR_DENIED {
        format!("plugin '{plugin}' lacks capability '{cap}'")
    } else {
        format!("plugin '{plugin}' call refused (code {code})")
    }
}

impl SystemRegistrar for PluginContext<'_> {
    fn register_system(
        &mut self,
        plugin_id: &str,
        desc: SystemDesc,
        run: RustSystem,
    ) -> Result<(), String> {
        let c = self.call;
        c.require(&Capability::SystemsRegister).map_err(|e| denied_msg(&c.plugin_id, "systems.register", e))?;
        if plugin_id != c.plugin_id {
            return Err(format!("plugin '{}' may not register systems for '{plugin_id}'", c.plugin_id));
        }
        if !valid_name(&desc.name) {
            return Err(format!("invalid system name '{}'", desc.name));
        }
        c.claim_name(format!("system:{}::{}", c.plugin_id, desc.name))
            .map_err(|_| format!("system '{}' is already registered by '{}'", desc.name, c.plugin_id))?;
        c.queue(Registration::System { plugin: c.plugin_id.clone(), desc, imp: SystemImpl::Rust(run) });
        Ok(())
    }
}

/// A first-party plugin compiled into the engine. Implement this, describe the plugin with a
/// manifest (`PluginManifest::new_static`), and register it with `PluginRegistry::add_static`.
pub trait AetherPlugin: Send {
    /// Identity, dependencies, capabilities and target gating (same schema as native plugins).
    fn manifest(&self) -> PluginManifest;

    /// Initialise: register systems, tools, importers and resources through `ctx`.
    fn build(&mut self, ctx: &mut PluginContext<'_>) -> Result<(), String>;

    /// Serialize private state before a reload/disable. `None` means nothing to keep.
    fn save_state(&self) -> Option<Vec<u8>> {
        None
    }

    /// Restore state saved by [`Self::save_state`].
    fn load_state(&mut self, _data: &[u8]) -> Result<(), String> {
        Ok(())
    }

    fn status(&self) -> String {
        String::new()
    }

    /// Called once on shutdown/disable, after the plugin's systems stopped running.
    fn shutdown(&mut self) {}
}

impl SystemCtx<'_> {
    pub(crate) fn new<'a>(dt: f32, plugin_id: &'a str, world: *mut (dyn PluginWorld + 'static)) -> SystemCtx<'a> {
        SystemCtx { dt, plugin_id, world, _marker: std::marker::PhantomData }
    }
}
