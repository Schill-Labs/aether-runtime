//! Cross-platform dynamic library loading and the native plugin wrapper (shadow-copy loading,
//! v2 entry-table handling, v1 legacy fallback, state save/restore).
//!
//! * Windows: `LoadLibraryExW` (kernel32).
//! * Linux / macOS / other unix: `dlopen` / `dlsym` / `dlclose` declared directly. `libc` is
//!   linked by the Rust standard library on every unix target and `dlopen` lives in it (in
//!   `libdl` on older glibc, which std also links), so no extra crate is needed. These unix
//!   paths are compiled only on unix targets and have not been run in this repository's Windows
//!   CI; the `cfg(unix)` code is straightforward FFI but unverified on Linux/macOS here.
//! * Other targets (wasm, consoles): loading returns a clear error; those platforms use the
//!   static tier only.

use super::abi::*;
use super::host::{host_table_v1, host_table_v2, PluginCallCtx};
use std::ffi::{c_char, c_void, CStr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

#[cfg(windows)]
mod sys {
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
    // SAFETY: a module handle is a process-wide token usable from any thread.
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
                Err(format!("LoadLibraryExW('{}') failed (win32={err})", path.display()))
            } else {
                Ok(Self(handle))
            }
        }

        /// # Safety
        /// `T` must be the exact function-pointer type of the exported symbol.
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
                unsafe { FreeLibrary(self.0) };
                self.0 = ptr::null_mut();
            }
        }
    }
}

#[cfg(unix)]
mod sys {
    use std::ffi::{c_char, c_int, c_void, CStr, CString};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    const RTLD_NOW: c_int = 2;
    #[cfg(target_os = "macos")]
    const RTLD_LOCAL: c_int = 4;
    #[cfg(not(target_os = "macos"))]
    const RTLD_LOCAL: c_int = 0;

    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
        fn dlerror() -> *mut c_char;
    }

    pub struct NativeLibrary(*mut c_void);
    // SAFETY: dlopen handles are process-wide tokens usable from any thread.
    unsafe impl Send for NativeLibrary {}

    fn last_error() -> String {
        let p = unsafe { dlerror() };
        if p.is_null() {
            "unknown dlerror".to_string()
        } else {
            unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
        }
    }

    impl NativeLibrary {
        pub fn load(path: &Path) -> Result<Self, String> {
            let c = CString::new(path.as_os_str().as_bytes())
                .map_err(|_| format!("plugin path '{}' contains a NUL byte", path.display()))?;
            let handle = unsafe { dlopen(c.as_ptr(), RTLD_NOW | RTLD_LOCAL) };
            if handle.is_null() {
                Err(format!("dlopen('{}') failed: {}", path.display(), last_error()))
            } else {
                Ok(Self(handle))
            }
        }

        /// # Safety
        /// `T` must be the exact function-pointer type of the exported symbol.
        pub unsafe fn symbol<T: Copy>(&self, name: &CStr) -> Result<T, String> {
            let addr = unsafe { dlsym(self.0, name.as_ptr()) };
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
                unsafe { dlclose(self.0) };
                self.0 = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(not(any(windows, unix)))]
mod sys {
    use std::ffi::CStr;
    use std::path::Path;

    pub struct NativeLibrary;
    impl NativeLibrary {
        pub fn load(_path: &Path) -> Result<Self, String> {
            Err("native plugin loading is not available on this target; use static plugins".to_string())
        }

        /// # Safety
        /// Never succeeds on this target.
        pub unsafe fn symbol<T: Copy>(&self, name: &CStr) -> Result<T, String> {
            Err(format!("missing plugin symbol '{}'", name.to_string_lossy()))
        }
    }
}

pub use sys::NativeLibrary;

static SHADOW_GEN: AtomicU64 = AtomicU64::new(1);

/// `(modified, length)` fingerprint used to notice a rebuilt library.
pub fn file_stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Static facts read from a loaded library's table.
#[derive(Clone, Debug, Default)]
pub struct NativeMeta {
    pub id: String,
    pub version: String,
    pub author: String,
    pub abi_version: u32,
    pub capabilities_mask: u64,
}

enum Table {
    V2(AetherPluginV2),
    V1 {
        create: FnV1Create,
        tick: FnV1Tick,
        destroy: FnV1Destroy,
        status: Option<FnV1Status>,
    },
}

fn read_cstr(p: *const c_char, fallback: &str) -> String {
    if p.is_null() {
        fallback.to_string()
    } else {
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

/// A shadow-copied, loaded library whose entry table has been read but whose plugin has not
/// been created yet. Lets the registry learn the plugin id before it builds the call context.
pub struct OpenedLibrary {
    table: Table,
    library: Option<NativeLibrary>,
    shadow_path: PathBuf,
    pub meta: NativeMeta,
    pub stamp: Option<(SystemTime, u64)>,
    // The entry point receives this table; it must not retain it (create gets the real one).
    _probe_host: Box<AetherHostV2>,
}

impl OpenedLibrary {
    /// Shadow-copy `source`, load it and read its table. When `expected_sha256` is given the
    /// shadow copy is hashed first and must match (closes the verify-then-load gap).
    pub fn open(source: &Path, expected_sha256: Option<&str>) -> Result<Self, String> {
        let canonical = source
            .canonicalize()
            .map_err(|e| format!("plugin path '{}' error: {e}", source.display()))?;
        let stamp = file_stamp(&canonical);
        let shadow_dir = std::env::temp_dir().join("aether_plugins_shadow");
        std::fs::create_dir_all(&shadow_dir).map_err(|e| format!("failed to create plugin shadow dir: {e}"))?;
        let stem = canonical.file_stem().and_then(|s| s.to_str()).unwrap_or("plugin");
        let ext = canonical.extension().and_then(|s| s.to_str()).unwrap_or("dll");
        let generation = SHADOW_GEN.fetch_add(1, Ordering::Relaxed);
        let shadow_path = shadow_dir.join(format!("{stem}_p{}_g{generation}.{ext}", std::process::id()));
        std::fs::copy(&canonical, &shadow_path)
            .map_err(|e| format!("failed to shadow-copy plugin '{}': {e}", canonical.display()))?;
        let cleanup = |p: &Path| {
            let _ = std::fs::remove_file(p);
        };
        if let Some(expected) = expected_sha256 {
            let actual = super::package::sha256_file_hex(&shadow_path)?;
            if !actual.eq_ignore_ascii_case(expected) {
                cleanup(&shadow_path);
                return Err(format!("plugin library '{}' does not match its signed digest", canonical.display()));
            }
        }
        let library = match NativeLibrary::load(&shadow_path) {
            Ok(l) => l,
            Err(e) => {
                cleanup(&shadow_path);
                return Err(e);
            }
        };
        let probe_host = Box::new(AetherHostV2 {
            struct_size: std::mem::size_of::<AetherHostV2>() as u32,
            abi_version: AETHER_PLUGIN_ABI_VERSION,
            ctx: std::ptr::null_mut(),
            log: None,
            output: None,
            register_system: None,
            register_tool: None,
            register_importer: None,
            world_entity_count: None,
            world_find_entity: None,
            world_get_position: None,
            world_spawn_entity: None,
            world_set_position: None,
            world_get_scalar: None,
            world_set_scalar: None,
        });
        let fail = |library: NativeLibrary, e: String| -> String {
            drop(library);
            cleanup(&shadow_path);
            e
        };

        let entry = unsafe { library.symbol::<FnPluginEntry>(PLUGIN_ENTRY_SYMBOL) };
        let (table, meta) = match entry {
            Ok(entry_fn) => {
                let table_ptr = unsafe { entry_fn(&*probe_host) };
                if table_ptr.is_null() {
                    return Err(fail(library, "plugin entry returned no table (plugin refused this host)".into()));
                }
                let t = unsafe { *table_ptr };
                if t.abi_version < 2 || t.abi_version > AETHER_PLUGIN_ABI_VERSION {
                    return Err(fail(
                        library,
                        format!(
                            "plugin ABI mismatch: plugin reports v{}, host supports v{ABI_MIN_SUPPORTED}-v{AETHER_PLUGIN_ABI_VERSION}",
                            t.abi_version
                        ),
                    ));
                }
                if (t.struct_size as usize) < std::mem::size_of::<AetherPluginV2>() {
                    return Err(fail(
                        library,
                        format!("plugin table is {} bytes, expected at least {}", t.struct_size, std::mem::size_of::<AetherPluginV2>()),
                    ));
                }
                if t.create.is_none() || t.destroy.is_none() {
                    return Err(fail(library, "plugin table is missing create/destroy".into()));
                }
                let meta = NativeMeta {
                    id: read_cstr(t.id, stem),
                    version: read_cstr(t.version, "0.0.0"),
                    author: read_cstr(t.author, ""),
                    abi_version: t.abi_version,
                    capabilities_mask: t.capabilities_mask,
                };
                (Table::V2(t), meta)
            }
            Err(_) => {
                let syms = unsafe {
                    (
                        library.symbol::<FnV1Descriptor>(PLUGIN_SYMBOL_DESCRIPTOR),
                        library.symbol::<FnV1Create>(PLUGIN_SYMBOL_CREATE),
                        library.symbol::<FnV1Tick>(PLUGIN_SYMBOL_TICK),
                        library.symbol::<FnV1Destroy>(PLUGIN_SYMBOL_DESTROY),
                        library.symbol::<FnV1Status>(PLUGIN_SYMBOL_STATUS).ok(),
                    )
                };
                let (Ok(desc_fn), Ok(create), Ok(tick), Ok(destroy), status) = syms else {
                    return Err(fail(
                        library,
                        "library exports neither aether_plugin_entry (v2) nor the v1 plugin symbols".into(),
                    ));
                };
                let desc_ptr = unsafe { desc_fn() };
                if desc_ptr.is_null() {
                    return Err(fail(library, "plugin descriptor pointer was null".into()));
                }
                let desc = unsafe { *desc_ptr };
                if desc.abi_version != 1 {
                    return Err(fail(
                        library,
                        format!("dynamic plugin ABI mismatch: got v{}, expected v1 or a v2 entry point", desc.abi_version),
                    ));
                }
                let meta = NativeMeta {
                    id: read_cstr(desc.name, stem),
                    version: read_cstr(desc.version, "0.1.0"),
                    author: read_cstr(desc.author, "Unknown"),
                    abi_version: 1,
                    capabilities_mask: desc.capabilities_mask,
                };
                (Table::V1 { create, tick, destroy, status }, meta)
            }
        };
        Ok(Self { table, library: Some(library), shadow_path, meta, stamp, _probe_host: probe_host })
    }

    /// Run the plugin's `create` with a real host table bound to `call`.
    pub(crate) fn instantiate(self, call: Box<PluginCallCtx>) -> NativePlugin {
        let host_v2 = Box::new(host_table_v2(&call));
        let host_v1 = Box::new(host_table_v1(&call));
        let state = match &self.table {
            Table::V2(t) => match t.create {
                Some(create) => unsafe { create(&*host_v2) },
                None => std::ptr::null_mut(),
            },
            Table::V1 { create, .. } => unsafe { create(&*host_v1) },
        };
        NativePlugin {
            table: self.table,
            state,
            host_v2,
            host_v1,
            call,
            library: self.library,
            shadow_path: self.shadow_path,
            meta: self.meta,
            destroyed: false,
        }
    }
}

/// A loaded, created native plugin instance.
pub struct NativePlugin {
    table: Table,
    state: *mut c_void,
    host_v2: Box<AetherHostV2>,
    host_v1: Box<AetherHostApiV1>,
    pub(crate) call: Box<PluginCallCtx>,
    library: Option<NativeLibrary>,
    shadow_path: PathBuf,
    pub meta: NativeMeta,
    destroyed: bool,
}

// SAFETY: the plugin is only driven from the thread that owns the registry; the raw state
// pointer is plugin-private.
unsafe impl Send for NativePlugin {}

impl NativePlugin {
    /// Copy the loaded binary aside so a failed hot reload can roll back to it.
    pub fn backup_copy(&self) -> Option<PathBuf> {
        let ext = self.shadow_path.extension()?.to_string_lossy().into_owned();
        let backup = self.shadow_path.with_extension(format!("rollback.{ext}"));
        std::fs::copy(&self.shadow_path, &backup).ok()?;
        Some(backup)
    }

    /// Run the plugin's own per-frame hook. `Err` means the plugin faulted.
    pub fn tick(&mut self, dt: f32) -> Result<(), String> {
        if self.destroyed {
            return Ok(());
        }
        match &self.table {
            Table::V2(t) => {
                if let Some(tick) = t.tick {
                    let rc = unsafe { tick(self.state, dt) };
                    if rc != 0 {
                        return Err(format!("plugin tick returned fault code {rc}"));
                    }
                }
            }
            Table::V1 { tick, .. } => unsafe { tick(self.state, dt) },
        }
        Ok(())
    }

    pub fn status(&self) -> String {
        if self.destroyed {
            return String::new();
        }
        let f = match &self.table {
            Table::V2(t) => t.status,
            Table::V1 { status, .. } => *status,
        };
        let Some(f) = f else { return String::new() };
        let mut buf = [0u8; 256];
        let n = unsafe { f(self.state, buf.as_mut_ptr(), buf.len()) }.min(buf.len());
        String::from_utf8_lossy(&buf[..n]).into_owned()
    }

    pub fn has_state_hooks(&self) -> bool {
        matches!(&self.table, Table::V2(t) if t.save_state.is_some() && t.load_state.is_some())
    }

    /// Ask the plugin to serialize its private state (`None` when it has no save hook).
    pub fn save_state(&self) -> Option<Vec<u8>> {
        if self.destroyed {
            return None;
        }
        let Table::V2(t) = &self.table else { return None };
        let save = t.save_state?;
        let needed = unsafe { save(self.state, std::ptr::null_mut(), 0) };
        if needed == 0 || needed > (64 << 20) {
            return if needed == 0 { Some(Vec::new()) } else { None };
        }
        let mut buf = vec![0u8; needed];
        let written = unsafe { save(self.state, buf.as_mut_ptr(), buf.len()) };
        buf.truncate(written.min(needed));
        Some(buf)
    }

    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let Table::V2(t) = &self.table else { return Ok(()) };
        let Some(load) = t.load_state else { return Ok(()) };
        let rc = unsafe { load(self.state, data.as_ptr(), data.len()) };
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("plugin load_state returned {rc}"))
        }
    }

    /// Destroy plugin state, release the library and remove the shadow copy. Idempotent.
    pub fn shutdown(&mut self) {
        if self.destroyed {
            return;
        }
        self.destroyed = true;
        self.call.faulted.store(true, Ordering::Relaxed);
        let destroy: Option<unsafe extern "C" fn(*mut c_void)> = match &self.table {
            Table::V2(t) => t.destroy,
            Table::V1 { destroy, .. } => Some(*destroy),
        };
        if let Some(d) = destroy {
            unsafe { d(self.state) };
        }
        self.state = std::ptr::null_mut();
        // Keep the host tables alive until after the library is released.
        let _ = (&self.host_v2, &self.host_v1);
        self.library.take();
        let _ = std::fs::remove_file(&self.shadow_path);
    }
}

impl Drop for NativePlugin {
    fn drop(&mut self) {
        self.shutdown();
    }
}
