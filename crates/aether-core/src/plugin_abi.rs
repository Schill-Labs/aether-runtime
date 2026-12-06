//! Stable C / Rust / WASM Plugin ABI v1 and Hot-Reloadable Native Dynamic Library Loader.
//!
//! Provides a versioned `#[repr(C)]` host function table ([`AetherHostApiV1`]),
//! plugin descriptor ([`AetherPluginDescriptor`]), safe Rust trait ([`AetherPlugin`]),
//! shadow-copy hot-reloading native `.dll` loader, and lifecycle-managed [`PluginRegistry`].

use std::ffi::{c_char, c_void, CStr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

/// Current binary-compatible plugin ABI version.
pub const AETHER_PLUGIN_ABI_VERSION: u32 = 1;

pub const PLUGIN_SYMBOL_DESCRIPTOR: &CStr = c"aether_plugin_descriptor";
pub const PLUGIN_SYMBOL_CREATE: &CStr = c"aether_plugin_create";
pub const PLUGIN_SYMBOL_TICK: &CStr = c"aether_plugin_tick";
pub const PLUGIN_SYMBOL_DESTROY: &CStr = c"aether_plugin_destroy";
pub const PLUGIN_SYMBOL_STATUS: &CStr = c"aether_plugin_status";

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

/// C-ABI host callback table passed into plugins during `aether_plugin_create`.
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
            abi_version: AETHER_PLUGIN_ABI_VERSION,
            host_user_data: std::ptr::null_mut(),
            log_utf8: None,
            query_entity_count: None,
            spawn_named_entity: None,
        }
    }
}

/// Safe metadata snapshot for registered plugins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginInfo {
    pub id: String,
    pub version: String,
    pub author: String,
    pub abi_version: u32,
    pub capabilities_mask: u64,
    pub enabled: bool,
    pub ticks_executed: u64,
    pub source_path: Option<String>,
    pub reload_count: u32,
    pub status_text: String,
}

/// Safe Rust trait for in-process or bridged native/WASM AetherEngine plugins.
pub trait AetherPlugin: Send {
    fn info(&self) -> PluginInfo;
    fn on_load(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn on_tick(&mut self, _dt_sec: f32) {}
    fn on_unload(&mut self) {}
    fn status_text(&self) -> String {
        String::new()
    }
}

type FnPluginDescriptor = unsafe extern "C" fn() -> *const AetherPluginDescriptor;
type FnPluginCreate = unsafe extern "C" fn(*const AetherHostApiV1) -> *mut c_void;
type FnPluginTick = unsafe extern "C" fn(*mut c_void, f32);
type FnPluginDestroy = unsafe extern "C" fn(*mut c_void);
type FnPluginStatus = unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> usize;

#[cfg(windows)]
mod native_loader {
    use std::ffi::{c_char, c_void, CStr};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr;

    const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x0000_0100;
    const LOAD_LIBRARY_SEARCH_DEFAULT_DIRS: u32 = 0x0000_1000;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
        fn FreeLibrary(module: *mut c_void) -> i32;
        fn GetLastError() -> u32;
    }

    pub struct NativeLibrary(*mut c_void);
    unsafe impl Send for NativeLibrary {}

    impl NativeLibrary {
        pub fn load(path: &Path) -> Result<Self, String> {
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            let handle = unsafe {
                LoadLibraryExW(
                    wide.as_ptr(),
                    ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
                )
            };
            if handle.is_null() {
                let err = unsafe { GetLastError() };
                Err(format!(
                    "LoadLibraryExW('{}') failed (win32={err})",
                    path.display()
                ))
            } else {
                Ok(Self(handle))
            }
        }

        pub unsafe fn symbol<T: Copy>(&self, name: &CStr) -> Result<T, String> {
            let addr = unsafe { GetProcAddress(self.0, name.as_ptr()) };
            if addr.is_null() {
                Err(format!("missing plugin symbol '{}'", name.to_string_lossy()))
            } else {
                Ok(unsafe { std::mem::transmute_copy(&addr) })
            }
        }
    }

    impl Drop for NativeLibrary {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    FreeLibrary(self.0);
                }
                self.0 = ptr::null_mut();
            }
        }
    }
}

#[cfg(not(windows))]
mod native_loader {
    use std::ffi::CStr;
    use std::path::Path;

    pub struct NativeLibrary;
    impl NativeLibrary {
        pub fn load(_path: &Path) -> Result<Self, String> {
            Err("dynamic plugin loading requires Windows in this build".to_string())
        }

        pub unsafe fn symbol<T: Copy>(&self, name: &CStr) -> Result<T, String> {
            Err(format!("missing plugin symbol '{}'", name.to_string_lossy()))
        }
    }

    // Error paths `drop` the library before deleting the shadow file; match the Windows loader.
    impl Drop for NativeLibrary {
        fn drop(&mut self) {}
    }
}

static SHADOW_GEN: AtomicU64 = AtomicU64::new(1);

fn file_stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

struct DynamicLibraryPlugin {
    info: PluginInfo,
    state: *mut c_void,
    tick_fn: FnPluginTick,
    destroy_fn: FnPluginDestroy,
    status_fn: Option<FnPluginStatus>,
    _library: Option<native_loader::NativeLibrary>,
    shadow_path: PathBuf,
    unloaded: bool,
}

unsafe impl Send for DynamicLibraryPlugin {}

impl DynamicLibraryPlugin {
    fn load(
        source_path: &Path,
        host_api: AetherHostApiV1,
        reload_count: u32,
    ) -> Result<(Self, Option<(SystemTime, u64)>), String> {
        let canonical = source_path
            .canonicalize()
            .map_err(|e| format!("plugin path '{}' error: {e}", source_path.display()))?;
        let stamp = file_stamp(&canonical);
        let shadow_dir = std::env::temp_dir().join("aether_plugins_shadow");
        std::fs::create_dir_all(&shadow_dir)
            .map_err(|e| format!("failed to create plugin shadow dir: {e}"))?;
        let stem = canonical
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("plugin");
        let ext = canonical
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("dll");
        let gen = SHADOW_GEN.fetch_add(1, Ordering::Relaxed);
        let shadow_path = shadow_dir.join(format!("{stem}_p{}_g{gen}.{ext}", std::process::id()));
        std::fs::copy(&canonical, &shadow_path)
            .map_err(|e| format!("failed to shadow-copy plugin '{}': {e}", canonical.display()))?;

        let library = match native_loader::NativeLibrary::load(&shadow_path) {
            Ok(lib) => lib,
            Err(e) => {
                let _ = std::fs::remove_file(&shadow_path);
                return Err(e);
            }
        };

        let (desc_fn, create_fn, tick_fn, destroy_fn, status_fn) = unsafe {
            (
                library.symbol::<FnPluginDescriptor>(PLUGIN_SYMBOL_DESCRIPTOR)?,
                library.symbol::<FnPluginCreate>(PLUGIN_SYMBOL_CREATE)?,
                library.symbol::<FnPluginTick>(PLUGIN_SYMBOL_TICK)?,
                library.symbol::<FnPluginDestroy>(PLUGIN_SYMBOL_DESTROY)?,
                library.symbol::<FnPluginStatus>(PLUGIN_SYMBOL_STATUS).ok(),
            )
        };

        let desc_ptr = unsafe { desc_fn() };
        if desc_ptr.is_null() {
            drop(library);
            let _ = std::fs::remove_file(&shadow_path);
            return Err("plugin descriptor pointer was null".to_string());
        }
        let desc = unsafe { *desc_ptr };
        if desc.abi_version != AETHER_PLUGIN_ABI_VERSION {
            drop(library);
            let _ = std::fs::remove_file(&shadow_path);
            return Err(format!(
                "dynamic plugin ABI mismatch: got v{}, expected v{}",
                desc.abi_version, AETHER_PLUGIN_ABI_VERSION
            ));
        }

        let read_cstr = |p: *const c_char, fallback: &str| -> String {
            if p.is_null() {
                fallback.to_string()
            } else {
                unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
            }
        };
        let id = read_cstr(desc.name, stem);
        let version = read_cstr(desc.version, "0.1.0");
        let author = read_cstr(desc.author, "Unknown");

        let state = unsafe { create_fn(&host_api) };
        let status_text = query_dynamic_status(status_fn, state);

        let info = PluginInfo {
            id,
            version,
            author,
            abi_version: desc.abi_version,
            capabilities_mask: desc.capabilities_mask,
            enabled: true,
            ticks_executed: 0,
            source_path: Some(canonical.display().to_string()),
            reload_count,
            status_text,
        };

        Ok((
            Self {
                info,
                state,
                tick_fn,
                destroy_fn,
                status_fn,
                _library: Some(library),
                shadow_path,
                unloaded: false,
            },
            stamp,
        ))
    }

    fn shutdown_native(&mut self) {
        if self.unloaded {
            return;
        }
        self.unloaded = true;
        if !self.state.is_null() {
            unsafe {
                (self.destroy_fn)(self.state);
            }
            self.state = std::ptr::null_mut();
        }
        // Release HMODULE before deleting the shadow DLL on Windows.
        self._library.take();
        let _ = std::fs::remove_file(&self.shadow_path);
    }
}

fn query_dynamic_status(status_fn: Option<FnPluginStatus>, state: *mut c_void) -> String {
    let Some(f) = status_fn else {
        return String::new();
    };
    let mut buf = [0u8; 256];
    let n = unsafe { f(state, buf.as_mut_ptr(), buf.len()) }.min(buf.len());
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

impl AetherPlugin for DynamicLibraryPlugin {
    fn info(&self) -> PluginInfo {
        self.info.clone()
    }

    fn on_tick(&mut self, dt_sec: f32) {
        if !self.unloaded {
            unsafe {
                (self.tick_fn)(self.state, dt_sec);
            }
        }
    }

    fn on_unload(&mut self) {
        self.shutdown_native();
    }

    fn status_text(&self) -> String {
        if self.unloaded {
            String::new()
        } else {
            query_dynamic_status(self.status_fn, self.state)
        }
    }
}

impl Drop for DynamicLibraryPlugin {
    fn drop(&mut self) {
        self.shutdown_native();
    }
}

struct RegisteredPlugin {
    info: PluginInfo,
    plugin: Box<dyn AetherPlugin>,
    source_file: Option<PathBuf>,
    last_stamp: Option<(SystemTime, u64)>,
}

/// Registry enforcing ABI version checks, deterministic load order, shadow-copy hot reload, and clean unload.
#[derive(Default)]
pub struct PluginRegistry {
    plugins: Vec<RegisteredPlugin>,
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
        if self.plugins.iter().any(|p| p.info.id == info.id) {
            return Err(format!("plugin '{}' is already registered", info.id));
        }
        plugin.on_load()?;
        self.plugins.push(RegisteredPlugin {
            info: info.clone(),
            plugin,
            source_file: None,
            last_stamp: None,
        });
        Ok(info)
    }

    /// Load a native dynamic library (`.dll` / `.so`) via shadow-copy so the source binary
    /// can be overwritten and hot-reloaded while running.
    pub fn load_dynamic_library(
        &mut self,
        path: impl AsRef<Path>,
        host_api: AetherHostApiV1,
    ) -> Result<PluginInfo, String> {
        let path_ref = path.as_ref();
        let (dyn_plugin, stamp) = DynamicLibraryPlugin::load(path_ref, host_api, 0)?;
        let info = dyn_plugin.info();
        if self.plugins.iter().any(|p| p.info.id == info.id) {
            return Err(format!("plugin '{}' is already registered", info.id));
        }
        let canonical = path_ref.canonicalize().unwrap_or_else(|_| path_ref.to_path_buf());
        self.plugins.push(RegisteredPlugin {
            info: info.clone(),
            plugin: Box::new(dyn_plugin),
            source_file: Some(canonical),
            last_stamp: stamp,
        });
        Ok(info)
    }

    /// Check all loaded dynamic plugins for modified source binaries on disk and hot-reload them.
    pub fn poll_hot_reloads(&mut self, host_api: AetherHostApiV1) -> Vec<Result<PluginInfo, String>> {
        let mut results = Vec::new();
        for entry in &mut self.plugins {
            let Some(src_path) = entry.source_file.clone() else {
                continue;
            };
            let current_stamp = file_stamp(&src_path);
            if current_stamp.is_none() || current_stamp == entry.last_stamp {
                continue;
            }
            let next_reload = entry.info.reload_count.saturating_add(1);
            let prev_ticks = entry.info.ticks_executed;
            let was_enabled = entry.info.enabled;
            entry.plugin.on_unload();
            match DynamicLibraryPlugin::load(&src_path, host_api, next_reload) {
                Ok((new_plugin, new_stamp)) => {
                    let mut new_info = new_plugin.info();
                    new_info.ticks_executed = prev_ticks;
                    new_info.enabled = was_enabled;
                    entry.info = new_info.clone();
                    entry.plugin = Box::new(new_plugin);
                    entry.last_stamp = new_stamp;
                    results.push(Ok(new_info));
                }
                Err(e) => results.push(Err(e)),
            }
        }
        results
    }

    /// Scan `dir` for `.dll`/`.so` files and load any not already registered.
    pub fn scan_directory(
        &mut self,
        dir: impl AsRef<Path>,
        host_api: AetherHostApiV1,
    ) -> Vec<Result<PluginInfo, String>> {
        let mut results = Vec::new();
        let Ok(entries) = std::fs::read_dir(dir) else {
            return results;
        };
        for item in entries.flatten() {
            let path = item.path();
            let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
            if !ext.eq_ignore_ascii_case("dll") && !ext.eq_ignore_ascii_case("so") {
                continue;
            }
            let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
            if self
                .plugins
                .iter()
                .any(|p| p.source_file.as_ref() == Some(&canonical))
            {
                continue;
            }
            results.push(self.load_dynamic_library(&canonical, host_api));
        }
        results
    }

    pub fn tick_all(&mut self, dt_sec: f32) {
        for entry in &mut self.plugins {
            if entry.info.enabled {
                entry.plugin.on_tick(dt_sec);
                entry.info.ticks_executed = entry.info.ticks_executed.saturating_add(1);
                let st = entry.plugin.status_text();
                if !st.is_empty() {
                    entry.info.status_text = st;
                }
            }
        }
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        if let Some(entry) = self.plugins.iter_mut().find(|p| p.info.id == id) {
            entry.info.enabled = enabled;
            return true;
        }
        false
    }

    pub fn unload(&mut self, id: &str) -> bool {
        if let Some(pos) = self.plugins.iter().position(|p| p.info.id == id) {
            let mut entry = self.plugins.remove(pos);
            entry.plugin.on_unload();
            return true;
        }
        false
    }

    pub fn unload_all(&mut self) {
        let drained = std::mem::take(&mut self.plugins);
        for mut entry in drained.into_iter().rev() {
            entry.plugin.on_unload();
        }
    }

    pub fn list(&self) -> Vec<PluginInfo> {
        self.plugins.iter().map(|p| p.info.clone()).collect()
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
                source_path: None,
                reload_count: 0,
                status_text: "ok".to_string(),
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

        let bad = DemoPlugin {
            id: "bad.plugin".to_string(),
            abi: 99,
            ticks: ticks.clone(),
            unloaded: unloaded.clone(),
        };
        assert!(reg.register(Box::new(bad)).is_err());
        assert!(reg.is_empty());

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

    #[cfg(windows)]
    #[test]
    fn dynamic_dll_plugin_load_tick_hot_reload_and_unload() {
        unsafe extern "C" fn test_log_cb(
            user_data: *mut c_void,
            _level: u32,
            _ptr: *const u8,
            _len: usize,
        ) {
            if !user_data.is_null() {
                let counter = &*(user_data as *const AtomicU32);
                counter.fetch_add(1, Ordering::Relaxed);
            }
        }

        let work_dir = std::env::temp_dir().join(format!("aether_dll_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work_dir);
        std::fs::create_dir_all(&work_dir).expect("create test dir");
        let rs_path = work_dir.join("test_plugin.rs");
        let dll_path = work_dir.join("test_plugin.dll");

        let make_src = |tag: &str| {
            format!(
                r#"
use std::ffi::{{c_char, c_void}};
#[repr(C)]
pub struct Desc {{ pub abi: u32, pub name: *const c_char, pub ver: *const c_char, pub author: *const c_char, pub caps: u64 }}
unsafe impl Sync for Desc {{}}
#[repr(C)]
pub struct HostApi {{
    pub abi: u32,
    pub user: *mut c_void,
    pub log: Option<unsafe extern "C" fn(*mut c_void, u32, *const u8, usize)>,
    pub q: Option<unsafe extern "C" fn(*mut c_void) -> u64>,
    pub s: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize) -> u64>,
}}
static NAME: &[u8] = b"aether.hotreload_test\0";
static VER: &[u8] = b"{tag}\0";
static AUTH: &[u8] = b"Test\0";
static DESC: Desc = Desc {{ abi: 1, name: NAME.as_ptr().cast(), ver: VER.as_ptr().cast(), author: AUTH.as_ptr().cast(), caps: 1 }};
#[no_mangle] pub extern "C" fn aether_plugin_descriptor() -> *const Desc {{ &DESC }}
#[no_mangle] pub unsafe extern "C" fn aether_plugin_create(h: *const HostApi) -> *mut c_void {{
    if let Some(api) = h.as_ref() {{
        if let Some(log) = api.log {{
            let m = b"{tag}";
            log(api.user, 0, m.as_ptr(), m.len());
        }}
    }}
    Box::into_raw(Box::new(0u64)).cast()
}}
#[no_mangle] pub unsafe extern "C" fn aether_plugin_tick(st: *mut c_void, _dt: f32) {{
    if let Some(c) = st.cast::<u64>().as_mut() {{ *c += 1; }}
}}
#[no_mangle] pub unsafe extern "C" fn aether_plugin_status(st: *mut c_void, out: *mut u8, cap: usize) -> usize {{
    let ticks = st.cast::<u64>().as_ref().copied().unwrap_or(0);
    let txt = format!("{tag}:ticks={{ticks}}");
    let b = txt.as_bytes();
    let n = b.len().min(cap);
    if !out.is_null() && n > 0 {{ std::ptr::copy_nonoverlapping(b.as_ptr(), out, n); }}
    n
}}
#[no_mangle] pub unsafe extern "C" fn aether_plugin_destroy(st: *mut c_void) {{
    if !st.is_null() {{ drop(Box::from_raw(st.cast::<u64>())); }}
}}
"#
            )
        };

        let compile_dll = |src: &str| {
            std::fs::write(&rs_path, src).expect("write plugin src");
            let out = std::process::Command::new("rustc")
                .args(["--crate-type", "cdylib", "--edition", "2021"])
                .arg(&rs_path)
                .arg("-o")
                .arg(&dll_path)
                .output()
                .expect("run rustc");
            assert!(
                out.status.success(),
                "rustc failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        };

        compile_dll(&make_src("v1.0.0"));

        let log_calls = AtomicU32::new(0);
        let host_api = AetherHostApiV1 {
            abi_version: AETHER_PLUGIN_ABI_VERSION,
            host_user_data: (&log_calls as *const AtomicU32) as *mut c_void,
            log_utf8: Some(test_log_cb),
            query_entity_count: None,
            spawn_named_entity: None,
        };

        let mut reg = PluginRegistry::new();
        let info = reg
            .load_dynamic_library(&dll_path, host_api)
            .expect("load dynamic v1 dll");
        assert_eq!(info.id, "aether.hotreload_test");
        assert_eq!(info.version, "v1.0.0");
        assert_eq!(log_calls.load(Ordering::Relaxed), 1);

        for _ in 0..3 {
            reg.tick_all(1.0 / 60.0);
        }
        assert!(reg.list()[0].status_text.contains("v1.0.0:ticks=3"));

        // Overwrite the EXACT SAME .dll path while v1 is still loaded (proves shadow copy!)
        std::thread::sleep(std::time::Duration::from_millis(50));
        compile_dll(&make_src("v2.0.0_hotreloaded"));

        let reloads = reg.poll_hot_reloads(host_api);
        assert_eq!(reloads.len(), 1, "expected 1 hot reload event");
        let reloaded = reloads[0].as_ref().expect("hot reload succeeded");
        assert_eq!(reloaded.version, "v2.0.0_hotreloaded");
        assert_eq!(reloaded.reload_count, 1);
        assert_eq!(log_calls.load(Ordering::Relaxed), 2);

        reg.tick_all(1.0 / 60.0);
        assert!(reg.list()[0].status_text.contains("v2.0.0_hotreloaded:ticks=1"));

        assert!(reg.unload("aether.hotreload_test"));
        assert!(reg.is_empty());
        let _ = std::fs::remove_dir_all(&work_dir);
    }
}
