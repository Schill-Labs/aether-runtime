//! Reference external native C-ABI v1 (legacy) plugin for AetherEngine.
//!
//! Compile standalone to a Windows DLL (zero workspace Cargo.lock impact):
//!   rustc --crate-type cdylib -O examples/plugins/hello_aether_plugin.rs -o plugins/hello_aether_plugin.dll
//!
//! Drop the resulting `.dll` into `./plugins/` and click "Reload Plugins" in Aether Studio
//! (or call `native_plugins_reload` via MCP). Recompiling over the same `.dll` while Aether
//! is running triggers live shadow-copy hot reload with zero restart.

use std::ffi::{c_char, c_void};

pub const AETHER_PLUGIN_ABI_VERSION: u32 = 1;

#[repr(C)]
pub struct AetherPluginDescriptor {
    pub abi_version: u32,
    pub name: *const c_char,
    pub version: *const c_char,
    pub author: *const c_char,
    pub capabilities_mask: u64,
}
unsafe impl Sync for AetherPluginDescriptor {}

#[repr(C)]
pub struct AetherHostApiV1 {
    pub abi_version: u32,
    pub host_user_data: *mut c_void,
    pub log_utf8: Option<unsafe extern "C" fn(*mut c_void, u32, *const u8, usize)>,
    pub query_entity_count: Option<unsafe extern "C" fn(*mut c_void) -> u64>,
    pub spawn_named_entity: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize) -> u64>,
}

struct HelloPluginState {
    host_user_data: *mut c_void,
    log_utf8: Option<unsafe extern "C" fn(*mut c_void, u32, *const u8, usize)>,
    ticks: u64,
}

static NAME: &[u8] = b"aether.hello_plugin\0";
static VERSION: &[u8] = b"1.0.0\0";
static AUTHOR: &[u8] = b"AetherEngine SDK\0";

static DESCRIPTOR: AetherPluginDescriptor = AetherPluginDescriptor {
    abi_version: AETHER_PLUGIN_ABI_VERSION,
    name: NAME.as_ptr().cast(),
    version: VERSION.as_ptr().cast(),
    author: AUTHOR.as_ptr().cast(),
    capabilities_mask: (1 << 0) | (1 << 3) | (1 << 4),
};

#[no_mangle]
pub extern "C" fn aether_plugin_descriptor() -> *const AetherPluginDescriptor {
    &DESCRIPTOR
}

#[no_mangle]
pub unsafe extern "C" fn aether_plugin_create(host: *const AetherHostApiV1) -> *mut c_void {
    let (user_data, log_fn) = if let Some(h) = host.as_ref() {
        if let Some(log) = h.log_utf8 {
            let msg = b"hello_aether_plugin v1.0.0 loaded";
            log(h.host_user_data, 0, msg.as_ptr(), msg.len());
        }
        (h.host_user_data, h.log_utf8)
    } else {
        (std::ptr::null_mut(), None)
    };
    Box::into_raw(Box::new(HelloPluginState {
        host_user_data: user_data,
        log_utf8: log_fn,
        ticks: 0,
    }))
    .cast()
}

#[no_mangle]
pub unsafe extern "C" fn aether_plugin_tick(state: *mut c_void, _dt_sec: f32) {
    if let Some(s) = state.cast::<HelloPluginState>().as_mut() {
        s.ticks = s.ticks.saturating_add(1);
        if s.ticks == 1 {
            if let Some(log) = s.log_utf8 {
                let msg = b"hello_aether_plugin first tick";
                log(s.host_user_data, 0, msg.as_ptr(), msg.len());
            }
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn aether_plugin_status(
    state: *mut c_void,
    out_buf: *mut u8,
    capacity: usize,
) -> usize {
    let Some(s) = state.cast::<HelloPluginState>().as_ref() else {
        return 0;
    };
    let text = format!("hello_aether_plugin v1.0.0 (ticks={})", s.ticks);
    let bytes = text.as_bytes();
    let n = bytes.len().min(capacity);
    if !out_buf.is_null() && n > 0 {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf, n);
    }
    n
}

#[no_mangle]
pub unsafe extern "C" fn aether_plugin_destroy(state: *mut c_void) {
    if !state.is_null() {
        drop(Box::from_raw(state.cast::<HelloPluginState>()));
    }
}
