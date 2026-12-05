//! Crash capture (`std::panic::set_hook` + offline `.json`/`.dmp` writer, local-first; the optional
//! `vendor-sentry` feature adds a `sentry` uploader behind the [`CrashUploader`] trait) and spatial JSONL telemetry logger for `aether-host`.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
#[cfg(feature = "vendor-sentry")]
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, Once, OnceLock, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub const ENV_CRASH_DIR: &str = "AETHER_CRASH_DIR";
pub const ENV_TELEMETRY_JSONL: &str = "AETHER_TELEMETRY_JSONL";
pub const ENV_SENTRY_DSN: &str = "SENTRY_DSN";
pub const DEFAULT_SEED: u64 = 0x00AE_74E4;

/// Optional off-machine crash upload. Nothing is registered by default, so nothing leaves the
/// machine; reports are always written to disk first. A vendor implementation (see the
/// `vendor-sentry` feature) or the owner's own service can register one with [`set_uploader`].
pub trait CrashUploader: Send + Sync {
    fn name(&self) -> &str;
    /// Called after the local report is written. `fatal` is false for informational events.
    fn upload(&self, message: &str, fatal: bool);
    /// Called when the shared crash context changes.
    fn context_changed(&self, _snapshot: &CrashContextSnapshot) {}
}

static UPLOADER: OnceLock<Box<dyn CrashUploader>> = OnceLock::new();

/// Register the process-wide uploader. Returns false if one is already registered.
pub fn set_uploader(u: Box<dyn CrashUploader>) -> bool {
    UPLOADER.set(u).is_ok()
}

/// Name of the registered uploader, if any (None means nothing is ever sent).
pub fn uploader_name() -> Option<String> {
    UPLOADER.get().map(|u| u.name().to_string())
}

fn notify_uploader(message: &str, fatal: bool) {
    if let Some(u) = UPLOADER.get() {
        u.upload(message, fatal);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitOutcome {
    AppProcess,
    CrashReporterChildExit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashContextSnapshot {
    pub world_hash: String,
    pub tx_id: u64,
    pub seed: u64,
    pub build_sha: String,
}

impl Default for CrashContextSnapshot {
    fn default() -> Self {
        Self {
            world_hash: "0".to_string(),
            tx_id: 0,
            seed: DEFAULT_SEED,
            build_sha: build_sha().to_string(),
        }
    }
}

static CRASH_CONTEXT: OnceLock<RwLock<CrashContextSnapshot>> = OnceLock::new();
#[cfg(feature = "vendor-sentry")]
static SENTRY_GUARD: OnceLock<Mutex<Option<sentry::ClientInitGuard>>> = OnceLock::new();
static INIT_OUTCOME: OnceLock<InitOutcome> = OnceLock::new();
static PANIC_HOOK_ONCE: Once = Once::new();
static PANIC_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);
static MINIDUMP_ACTIVE: AtomicBool = AtomicBool::new(false);
static CRASH_DIR_VALID: AtomicBool = AtomicBool::new(false);
static GLOBAL_TELEMETRY: OnceLock<TelemetryLogger> = OnceLock::new();

pub fn build_sha() -> &'static str {
    option_env!("AETHER_BUILD_SHA")
        .or(option_env!("VERGEN_GIT_SHA"))
        .or(option_env!("GIT_SHA"))
        .unwrap_or(concat!("aether-host-", env!("CARGO_PKG_VERSION")))
}

fn context_lock() -> &'static RwLock<CrashContextSnapshot> {
    CRASH_CONTEXT.get_or_init(|| RwLock::new(CrashContextSnapshot::default()))
}

fn unix_timestamp_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn format_utc_iso8601(ts_ms: u128) -> String {
    let total_secs = (ts_ms / 1000) as i64;
    let millis = (ts_ms % 1000) as u32;
    // Howard Hinnant civil-from-days algorithm (UTC)
    let days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);

    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// Returns true when `path` already exists on disk as a regular file (sentinel protection).
pub fn is_existing_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.is_file())
        .unwrap_or(false)
}

fn configured_crash_dir() -> Option<PathBuf> {
    std::env::var_os(ENV_CRASH_DIR)
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
}

fn sanitize_coord(v: f32) -> f64 {
    if v.is_finite() {
        f64::from(v)
    } else {
        0.0
    }
}

#[cfg(feature = "vendor-sentry")]
/// Parse an optional raw `SENTRY_DSN` value without panicking on malformed syntax.
pub fn parse_sentry_dsn(raw: Option<&str>) -> Result<Option<sentry::types::Dsn>, String> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    sentry::types::Dsn::from_str(trimmed)
        .map(Some)
        .map_err(|err| format!("{err}"))
}

/// Initialize crash capture (local `std::panic::set_hook` report; optional vendor uploader).
///
/// Must be called near the start of `main()` before `maybe_run_agent_mode()`.
/// If `MinidumpIntegration::is_crash_reporter_process()` returns `true`, returns
/// `InitOutcome::CrashReporterChildExit` so the caller can exit cleanly with code 0.
pub fn init() -> InitOutcome {
    *INIT_OUTCOME.get_or_init(|| {
        let env_dir = configured_crash_dir();
        let mut dir_is_file = false;
        let mut valid_crash_dir: Option<PathBuf> = None;

        if let Some(ref dir) = env_dir {
            if is_existing_regular_file(dir) {
                dir_is_file = true;
                CRASH_DIR_VALID.store(false, Ordering::SeqCst);
            } else if fs::create_dir_all(dir).is_ok() && dir.is_dir() {
                CRASH_DIR_VALID.store(true, Ordering::SeqCst);
                valid_crash_dir = Some(dir.clone());
            } else {
                CRASH_DIR_VALID.store(false, Ordering::SeqCst);
            }
        }

        #[cfg(feature = "vendor-sentry")]
        let is_reporter = vendor_sentry::init(dir_is_file, valid_crash_dir.as_deref());
        #[cfg(not(feature = "vendor-sentry"))]
        let is_reporter = {
            let _ = (dir_is_file, &valid_crash_dir);
            false
        };

        if is_reporter {
            return InitOutcome::CrashReporterChildExit;
        }

        install_panic_hook_once();
        // Touch global telemetry logger once so env configuration is latched early.
        let _ = global_telemetry();
        InitOutcome::AppProcess
    })
}

fn install_panic_hook_once() {
    PANIC_HOOK_ONCE.call_once(|| {
        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let reason = format_panic_info(info);
            if let Some(dir) = configured_crash_dir() {
                if !is_existing_regular_file(&dir) {
                    let _ = write_crash_artifacts(&dir, &reason);
                }
            }
            notify_uploader(&reason, true);
            prev_hook(info);
        }));
        PANIC_HOOK_INSTALLED.store(true, Ordering::SeqCst);
    });
}

fn format_panic_info(info: &std::panic::PanicHookInfo<'_>) -> String {
    let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = info.payload().downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic payload".to_string()
    };
    if let Some(loc) = info.location() {
        format!("panic at {}:{}:{}: {payload}", loc.file(), loc.line(), loc.column())
    } else {
        format!("panic: {payload}")
    }
}

/// Update shared crash context (`world_hash`, `tx_id`, `seed`) and sync Sentry scope.
pub fn update_crash_context(world_hash: impl Into<String>, tx_id: u64, seed: u64) {
    let wh = world_hash.into();
    let bsha = build_sha().to_string();
    {
        let mut guard = context_lock().write().unwrap_or_else(|e| e.into_inner());
        guard.world_hash = wh.clone();
        guard.tx_id = tx_id;
        guard.seed = seed;
        guard.build_sha = bsha.clone();
    }

    #[cfg(feature = "vendor-sentry")]
    vendor_sentry::sync_context(&wh, tx_id, seed, &bsha);
    if let Some(u) = UPLOADER.get() {
        u.context_changed(&current_crash_context());
    }
}

#[cfg(feature = "vendor-sentry")]
mod vendor_sentry {
    use super::*;

    struct SentryUploader;
    impl CrashUploader for SentryUploader {
        fn name(&self) -> &str {
            "sentry"
        }
        fn upload(&self, message: &str, fatal: bool) {
            let level = if fatal { sentry::Level::Fatal } else { sentry::Level::Info };
            sentry::capture_message(message, level);
        }
    }

    /// Returns true when this process is the minidump crash-reporter child.
    pub fn init(dir_is_file: bool, valid_crash_dir: Option<&Path>) -> bool {
        let mut minidump = sentry_minidump::MinidumpIntegration::new()
            .inherit_args(false)
            .on_process(|cmd| {
                cmd.stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());
            });
        let is_reporter = minidump.is_crash_reporter_process();
        if let Some(dir) = valid_crash_dir {
            minidump = minidump.crashes_dir(dir);
        }
        // Upload only happens when the owner explicitly sets SENTRY_DSN.
        let raw_dsn = std::env::var(ENV_SENTRY_DSN).ok();
        let parsed_dsn = match parse_sentry_dsn(raw_dsn.as_deref()) {
            Ok(dsn) => dsn,
            Err(err) => {
                eprintln!("[aether-host] invalid {ENV_SENTRY_DSN} ignored: {err}");
                None
            }
        };
        let mut opts = sentry::ClientOptions::new();
        opts.release = Some(std::borrow::Cow::Borrowed(build_sha()));
        let has_dsn = parsed_dsn.is_some();
        opts.dsn = parsed_dsn;
        if !dir_is_file {
            opts = opts.add_integration(minidump);
            MINIDUMP_ACTIVE.store(true, Ordering::SeqCst);
        }
        let guard = sentry::init(opts);
        let guard_slot = SENTRY_GUARD.get_or_init(|| Mutex::new(None));
        if let Ok(mut slot) = guard_slot.lock() {
            *slot = Some(guard);
        }
        if has_dsn {
            let _ = set_uploader(Box::new(SentryUploader));
        }
        is_reporter
    }

    pub fn sync_context(wh: &str, tx_id: u64, seed: u64, bsha: &str) {
        let (wh, bsha) = (wh.to_string(), bsha.to_string());
        let wh_tag = wh.clone();
    let tx_str = tx_id.to_string();
    let seed_str = format!("{seed:#018x}");
    let bsha_tag = bsha.clone();

    sentry::configure_scope(|scope| {
        scope.set_tag("world_hash", &wh_tag);
        scope.set_tag("tx_id", &tx_str);
        scope.set_tag("seed", &seed_str);
        scope.set_tag("build_sha", &bsha_tag);
        scope.set_extra("world_hash", Value::String(wh.clone()));
        scope.set_extra("tx_id", json!(tx_id));
        scope.set_extra("seed", json!(seed));
        scope.set_extra("build_sha", Value::String(bsha.clone()));
    });

    sentry::with_integration(|minidump: &sentry_minidump::MinidumpIntegration, _| {
        minidump.set_tag("world_hash".to_string(), Some(wh.clone()));
        minidump.set_tag("tx_id".to_string(), Some(tx_id.to_string()));
        minidump.set_tag("seed".to_string(), Some(format!("{seed:#018x}")));
        minidump.set_extra("world_hash".to_string(), Some(Value::String(wh.clone())));
        minidump.set_extra("tx_id".to_string(), Some(json!(tx_id)));
        minidump.set_extra("seed".to_string(), Some(json!(seed)));
        minidump.set_extra("build_sha".to_string(), Some(Value::String(bsha.clone())));
    });
    }
}

/// Return a snapshot of the current crash context.
pub fn current_crash_context() -> CrashContextSnapshot {
    context_lock()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[derive(Debug, Clone)]
pub struct CrashArtifactPaths {
    pub json_path: PathBuf,
    pub dmp_path: PathBuf,
    pub dmp_bytes: u64,
    pub snapshot: CrashContextSnapshot,
}

#[cfg(windows)]
mod win_minidump {
    use std::ffi::c_void;
    use std::fs::File;
    use std::os::windows::io::AsRawHandle;

    type Hmodule = *mut c_void;
    type Handle = *mut c_void;
    type Farproc = *const c_void;
    type MiniDumpWriteDumpFn = unsafe extern "system" fn(
        h_process: Handle,
        process_id: u32,
        h_file: Handle,
        dump_type: u32,
        exception_param: *const c_void,
        user_stream_param: *const c_void,
        callback_param: *const c_void,
    ) -> i32;

    extern "system" {
        fn LoadLibraryA(lp_lib_file_name: *const std::ffi::c_char) -> Hmodule;
        fn GetProcAddress(
            h_module: Hmodule,
            lp_proc_name: *const std::ffi::c_char,
        ) -> Farproc;
        fn FreeLibrary(h_lib_module: Hmodule) -> i32;
        fn GetCurrentProcess() -> Handle;
    }

    pub fn try_write_minidump(file: &File) -> bool {
        // SAFETY: Standard Win32 dynamic lookup of dbghelp!MiniDumpWriteDump with valid C string literals.
        unsafe {
            let module = LoadLibraryA(c"dbghelp.dll".as_ptr());
            if module.is_null() {
                return false;
            }
            let proc_addr = GetProcAddress(module, c"MiniDumpWriteDump".as_ptr());
            if proc_addr.is_null() {
                let _ = FreeLibrary(module);
                return false;
            }
            let func: MiniDumpWriteDumpFn =
                std::mem::transmute::<Farproc, MiniDumpWriteDumpFn>(proc_addr);
            let h_process = GetCurrentProcess();
            let pid = std::process::id();
            let h_file = file.as_raw_handle() as Handle;
            let ok = func(
                h_process,
                pid,
                h_file,
                0, // MiniDumpNormal
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
            );
            let _ = FreeLibrary(module);
            ok != 0
        }
    }
}

/// Write a minimal structured MDMP header + single CommentStreamA containing the crash JSON.
fn write_structured_mdmp_fallback(file: &mut File, metadata_json: &[u8]) -> std::io::Result<u64> {
    file.set_len(0)?;
    file.seek(SeekFrom::Start(0))?;

    // Standard MINIDUMP_HEADER is 32 bytes:
    // Signature ('MDMP'), Version (0x0000A793), NumberOfStreams (1),
    // StreamDirectoryRva (32), CheckSum (0), TimeDateStamp (u32), Flags (0u64).
    // Followed by 1 MINIDUMP_DIRECTORY (12 bytes):
    // StreamType (CommentStreamA = 10), DataSize, Rva (44).
    let header_size: u32 = 32;
    let dir_size: u32 = 12;
    let data_rva: u32 = header_size + dir_size;
    let data_len: u32 = metadata_json.len().min(u32::MAX as usize) as u32;
    let timestamp_secs = (unix_timestamp_ms() / 1000) as u32;

    let mut buf = Vec::with_capacity((data_rva as usize) + (data_len as usize));
    // MINIDUMP_HEADER
    buf.extend_from_slice(b"MDMP");
    buf.extend_from_slice(&0x0000_A793u32.to_le_bytes());
    buf.extend_from_slice(&1u32.to_le_bytes());
    buf.extend_from_slice(&header_size.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&timestamp_secs.to_le_bytes());
    buf.extend_from_slice(&0u64.to_le_bytes());
    // MINIDUMP_DIRECTORY (CommentStreamA = 10)
    buf.extend_from_slice(&10u32.to_le_bytes());
    buf.extend_from_slice(&data_len.to_le_bytes());
    buf.extend_from_slice(&data_rva.to_le_bytes());
    // Stream payload
    buf.extend_from_slice(&metadata_json[..(data_len as usize)]);

    file.write_all(&buf)?;
    file.flush()?;
    Ok(buf.len() as u64)
}

/// Write `crash_<pid>_<ts>.json` and `crash_<pid>_<ts>.dmp` into `dir`.
///
/// Refuses to overwrite or delete an existing regular file at `dir`.
pub fn write_crash_artifacts(dir: &Path, reason: &str) -> Result<CrashArtifactPaths, String> {
    if is_existing_regular_file(dir) {
        return Err(format!(
            "crash_dir '{}' is an existing regular file",
            dir.display()
        ));
    }
    fs::create_dir_all(dir)
        .map_err(|e| format!("failed to create crash_dir '{}': {e}", dir.display()))?;

    let snapshot = current_crash_context();
    let ts_ms = unix_timestamp_ms();
    let pid = std::process::id();
    let stem = format!("crash_{pid}_{ts_ms}");
    let json_path = dir.join(format!("{stem}.json"));
    let dmp_path = dir.join(format!("{stem}.dmp"));

    // Local stack report with module-relative frames, symbolicated when symbols are reachable
    // (see the `aether-crash` crate; `aether-cook symbolicate` resolves it later from a .pdb).
    let native_report = aether_crash::write_report_in(dir, "host", reason, None)
        .map(|p| p.display().to_string());
    let payload = json!({
        "native_report": native_report,
        "world_hash": snapshot.world_hash,
        "tx_id": snapshot.tx_id,
        "seed": snapshot.seed,
        "build_sha": snapshot.build_sha,
        "reason": reason,
        "timestamp_utc": format_utc_iso8601(ts_ms),
        "ts_ms": ts_ms as u64,
        "pid": pid,
    });
    let json_bytes = serde_json::to_vec_pretty(&payload)
        .map_err(|e| format!("serialize crash json: {e}"))?;
    fs::write(&json_path, &json_bytes)
        .map_err(|e| format!("write crash json '{}': {e}", json_path.display()))?;

    let mut dmp_file = OpenOptions::new()
        .create(true)
        .write(true)
        .read(true)
        .truncate(true)
        .open(&dmp_path)
        .map_err(|e| format!("create minidump '{}': {e}", dmp_path.display()))?;

    #[cfg(windows)]
    let native_ok = win_minidump::try_write_minidump(&dmp_file);
    #[cfg(not(windows))]
    let native_ok = false;

    let dmp_bytes = if native_ok {
        let len = dmp_file.metadata().map(|m| m.len()).unwrap_or(0);
        if len > 0 {
            len
        } else {
            write_structured_mdmp_fallback(&mut dmp_file, &json_bytes)
                .map_err(|e| format!("write fallback minidump '{}': {e}", dmp_path.display()))?
        }
    } else {
        write_structured_mdmp_fallback(&mut dmp_file, &json_bytes)
            .map_err(|e| format!("write structured minidump '{}': {e}", dmp_path.display()))?
    };

    Ok(CrashArtifactPaths {
        json_path,
        dmp_path,
        dmp_bytes,
        snapshot,
    })
}

/// Trigger a controlled crash-capture artifact write (without terminating `--mcp`/`--agent-http`).
///
/// Resolves directory from `dump_dir`, then `AETHER_CRASH_DIR`, then `std::env::temp_dir().join("aether_crashes")`.
/// If the resolved path is an existing regular file (`T2_P16_05`), returns `Ok(json!({ "ok": false, ... }))`
/// WITHOUT touching or deleting that file.
pub fn trigger_crash_test(dump_dir: Option<&Path>, dry_run: bool) -> Result<Value, String> {
    let target_dir = dump_dir
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or_else(configured_crash_dir)
        .unwrap_or_else(|| std::env::temp_dir().join("aether_crashes"));

    let snap = current_crash_context();

    if is_existing_regular_file(&target_dir) {
        return Ok(json!({
            "ok": false,
            "error": format!("crash_dir '{}' is an existing file", target_dir.display()),
            "preserved_existing_file": true,
            "path": target_dir.display().to_string(),
            "world_hash": snap.world_hash,
            "tx_id": snap.tx_id,
            "seed": snap.seed,
            "build_sha": snap.build_sha,
        }));
    }

    if dry_run {
        return Ok(json!({
            "ok": true,
            "dry_run": true,
            "dump_dir": target_dir.display().to_string(),
            "world_hash": snap.world_hash,
            "tx_id": snap.tx_id,
            "seed": snap.seed,
            "build_sha": snap.build_sha,
        }));
    }

    let artifacts = match write_crash_artifacts(&target_dir, "native_crash_test") {
        Ok(a) => a,
        Err(err) => {
            return Ok(json!({
                "ok": false,
                "error": err,
                "dump_dir": target_dir.display().to_string(),
                "world_hash": snap.world_hash,
                "tx_id": snap.tx_id,
                "seed": snap.seed,
                "build_sha": snap.build_sha,
            }));
        }
    };

    notify_uploader(
        &format!(
            "native_crash_test world_hash={} tx_id={} seed={}",
            artifacts.snapshot.world_hash, artifacts.snapshot.tx_id, artifacts.snapshot.seed
        ),
        false,
    );

    Ok(json!({
        "ok": true,
        "dry_run": false,
        "dump_dir": target_dir.display().to_string(),
        "json_path": artifacts.json_path.display().to_string(),
        "dmp_path": artifacts.dmp_path.display().to_string(),
        "dmp_bytes": artifacts.dmp_bytes,
        "world_hash": artifacts.snapshot.world_hash,
        "tx_id": artifacts.snapshot.tx_id,
        "seed": artifacts.snapshot.seed,
        "build_sha": artifacts.snapshot.build_sha,
    }))
}

/// Spatial JSONL telemetry writer controlled by `AETHER_TELEMETRY_JSONL`.
#[derive(Debug)]
pub struct TelemetryLogger {
    path: Option<PathBuf>,
    write_lock: Mutex<()>,
}

impl TelemetryLogger {
    pub fn from_env() -> Self {
        let path = std::env::var_os(ENV_TELEMETRY_JSONL)
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty());
        Self::with_path(path)
    }

    pub fn with_path(path: Option<PathBuf>) -> Self {
        Self {
            path,
            write_lock: Mutex::new(()),
        }
    }

    pub fn is_configured(&self) -> bool {
        self.path.is_some()
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn record(
        &self,
        event: &str,
        x: f32,
        y: f32,
        z: f32,
        extra: Option<Value>,
    ) -> Result<(), String> {
        let Some(ref path) = self.path else {
            return Ok(());
        };
        if path.is_dir() {
            return Err(format!(
                "telemetry path '{}' is an existing directory",
                path.display()
            ));
        }

        let clean_event = if event.trim().is_empty() {
            "event"
        } else {
            event.trim()
        };
        let snap = current_crash_context();
        let ts_ms = unix_timestamp_ms() as u64;

        let mut obj = serde_json::Map::new();
        obj.insert("ts_ms".to_string(), json!(ts_ms));
        obj.insert("event".to_string(), json!(clean_event));
        obj.insert("x".to_string(), json!(sanitize_coord(x)));
        obj.insert("y".to_string(), json!(sanitize_coord(y)));
        obj.insert("z".to_string(), json!(sanitize_coord(z)));
        obj.insert("world_hash".to_string(), json!(snap.world_hash));
        obj.insert("tx_id".to_string(), json!(snap.tx_id));
        obj.insert("seed".to_string(), json!(snap.seed));
        if let Some(ex) = extra {
            obj.insert("extra".to_string(), ex);
        }
        let line = serde_json::to_string(&Value::Object(obj))
            .map_err(|e| format!("serialize telemetry jsonl: {e}"))?;

        let _guard = self.write_lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "create telemetry parent dir '{}': {e}",
                    parent.display()
                )
            })?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| format!("open telemetry jsonl '{}': {e}", path.display()))?;
        writeln!(file, "{line}")
            .map_err(|e| format!("write telemetry jsonl '{}': {e}", path.display()))?;
        file.flush()
            .map_err(|e| format!("flush telemetry jsonl '{}': {e}", path.display()))?;
        Ok(())
    }
}

pub fn global_telemetry() -> &'static TelemetryLogger {
    GLOBAL_TELEMETRY.get_or_init(TelemetryLogger::from_env)
}

pub fn is_telemetry_configured() -> bool {
    global_telemetry().is_configured()
}

/// Append a spatial JSONL event to the global `AETHER_TELEMETRY_JSONL` stream if configured.
pub fn record_telemetry_event(event: &str, x: f32, y: f32, z: f32, extra: Option<Value>) {
    let _ = global_telemetry().record(event, x, y, z, extra);
}

/// Introspection JSON block exposed by `/api/introspect`.
pub fn introspect_json() -> Value {
    let snap = current_crash_context();
    let crash_dir = configured_crash_dir();
    let crash_dir_is_file = crash_dir
        .as_deref()
        .is_some_and(is_existing_regular_file);
    let telem = global_telemetry();

    json!({
        "sentry": cfg!(feature = "vendor-sentry"),
        "sentry_minidump": cfg!(feature = "vendor-sentry"),
        "uploader": uploader_name(),
        "off_machine_upload": UPLOADER.get().is_some(),
        "minidump": true,
        "minidump_active": MINIDUMP_ACTIVE.load(Ordering::SeqCst),
        "panic_hook": PANIC_HOOK_INSTALLED.load(Ordering::SeqCst) && INIT_OUTCOME.get().is_some(),
        "crash_dir": crash_dir.as_ref().map(|p| p.display().to_string()),
        "crash_dir_valid": CRASH_DIR_VALID.load(Ordering::SeqCst),
        "crash_dir_is_file": crash_dir_is_file,
        "telemetry_jsonl_configured": telem.is_configured(),
        "telemetry_jsonl_path": telem.path().map(|p| p.display().to_string()),
        "build_sha": snap.build_sha,
        "context": {
            "world_hash": snap.world_hash,
            "tx_id": snap.tx_id,
            "seed": snap.seed,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_CTX_LOCK: Mutex<()> = Mutex::new(());

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "aether_crash_capture_{tag}_{}_{}",
                std::process::id(),
                unix_timestamp_ms()
            ));
            let _ = fs::create_dir_all(&dir);
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn crash_context_update_and_snapshot_roundtrip() {
        let _guard = TEST_CTX_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        update_crash_context("wh_test_1234", 42, 0xDEAD_BEEF);
        let snap = current_crash_context();
        assert_eq!(snap.world_hash, "wh_test_1234");
        assert_eq!(snap.tx_id, 42);
        assert_eq!(snap.seed, 0xDEAD_BEEF);
        assert!(!snap.build_sha.is_empty());
    }

    #[test]
    fn trigger_crash_test_writes_json_and_nonempty_minidump() {
        let _guard = TEST_CTX_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        update_crash_context("wh_crash_artifact", 99, 777);
        let dir = TempDirGuard::new("artifact");

        let res = trigger_crash_test(Some(dir.path()), false).expect("trigger_crash_test");
        assert_eq!(res["ok"], true);
        assert_eq!(res["dry_run"], false);
        assert_eq!(res["world_hash"], "wh_crash_artifact");
        assert_eq!(res["tx_id"], 99);
        assert_eq!(res["seed"], 777);

        let json_path = PathBuf::from(res["json_path"].as_str().unwrap());
        let dmp_path = PathBuf::from(res["dmp_path"].as_str().unwrap());
        assert!(json_path.is_file());
        assert!(dmp_path.is_file());

        let meta_text = fs::read_to_string(&json_path).unwrap();
        let meta: Value = serde_json::from_str(&meta_text).unwrap();
        assert_eq!(meta["world_hash"], "wh_crash_artifact");
        assert_eq!(meta["tx_id"], 99);
        assert_eq!(meta["seed"], 777);
        assert_eq!(meta["reason"], "native_crash_test");
        assert!(!meta["build_sha"].as_str().unwrap().is_empty());

        let dmp_bytes = fs::read(&dmp_path).unwrap();
        assert!(dmp_bytes.len() >= 4);
        assert_eq!(&dmp_bytes[..4], b"MDMP");
    }

    #[test]
    fn trigger_crash_test_preserves_existing_sentinel_file() {
        let _guard = TEST_CTX_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = TempDirGuard::new("sentinel");
        let sentinel = dir.path().join("blocked_crash_dir");
        let sentinel_text = "cannot create directory here";
        fs::write(&sentinel, sentinel_text).unwrap();

        let res = trigger_crash_test(Some(&sentinel), false).expect("returns structured error");
        assert_eq!(res["ok"], false);
        assert_eq!(res["preserved_existing_file"], true);
        assert!(sentinel.is_file());
        assert_eq!(fs::read_to_string(&sentinel).unwrap(), sentinel_text);
        assert!(write_crash_artifacts(&sentinel, "panic").is_err());
        assert_eq!(fs::read_to_string(&sentinel).unwrap(), sentinel_text);
    }

    #[test]
    fn trigger_crash_test_dry_run_creates_no_files() {
        let _guard = TEST_CTX_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = TempDirGuard::new("dry_run");
        let res = trigger_crash_test(Some(dir.path()), true).expect("dry run");
        assert_eq!(res["ok"], true);
        assert_eq!(res["dry_run"], true);
        let entries: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
        assert!(entries.is_empty(), "dry_run must not write files");
    }

    #[test]
    fn telemetry_logger_writes_valid_jsonl_and_sanitizes_nonfinite_coords() {
        let _guard = TEST_CTX_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        update_crash_context("wh_telem", 7, 1337);
        let dir = TempDirGuard::new("telemetry");
        let jsonl = dir.path().join("nested").join("telemetry.jsonl");
        let logger = TelemetryLogger::with_path(Some(jsonl.clone()));
        assert!(logger.is_configured());

        logger
            .record("sim_step", 1.25, 2.5, -3.75, Some(json!({ "dt": 0.25 })))
            .unwrap();
        logger
            .record("   ", f32::NAN, f32::INFINITY, f32::NEG_INFINITY, None)
            .unwrap();

        let text = fs::read_to_string(&jsonl).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);

        let v0: Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(v0["event"], "sim_step");
        assert_eq!(v0["x"], 1.25);
        assert_eq!(v0["y"], 2.5);
        assert_eq!(v0["z"], -3.75);
        assert_eq!(v0["world_hash"], "wh_telem");
        assert_eq!(v0["tx_id"], 7);
        assert_eq!(v0["seed"], 1337);
        assert_eq!(v0["extra"]["dt"], 0.25);

        let v1: Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(v1["event"], "event");
        assert_eq!(v1["x"], 0.0);
        assert_eq!(v1["y"], 0.0);
        assert_eq!(v1["z"], 0.0);
    }

    #[test]
    fn telemetry_logger_rejects_directory_target_safely() {
        let dir = TempDirGuard::new("telem_dir");
        let logger = TelemetryLogger::with_path(Some(dir.path().to_path_buf()));
        let err = logger.record("boot_playable", 0.0, 0.0, 0.0, None).unwrap_err();
        assert!(err.contains("existing directory"));
        assert!(dir.path().is_dir());
    }

    #[test]
    fn introspect_json_reports_minidump_and_sentry_capabilities() {
        let info = introspect_json();
        assert_eq!(info["sentry"], cfg!(feature = "vendor-sentry"));
        assert_eq!(info["minidump"], true);
        assert_eq!(info["off_machine_upload"], cfg!(feature = "vendor-sentry") && std::env::var_os(ENV_SENTRY_DSN).is_some());
        assert_eq!(info["panic_hook"], INIT_OUTCOME.get().is_some());
        assert!(!info["build_sha"].as_str().unwrap().is_empty());
    }

    #[cfg(feature = "vendor-sentry")]
    #[test]
    fn parse_sentry_dsn_handles_none_empty_invalid_and_valid() {
        assert_eq!(parse_sentry_dsn(None), Ok(None));
        assert_eq!(parse_sentry_dsn(Some("")), Ok(None));
        assert_eq!(parse_sentry_dsn(Some("   \t\n ")), Ok(None));

        let invalid = parse_sentry_dsn(Some("not-a-valid-dsn"));
        assert!(invalid.is_err(), "invalid DSN must return Err without panicking");

        let valid = parse_sentry_dsn(Some("  https://public@example.com/1  "))
            .expect("valid DSN should parse")
            .expect("non-empty DSN should yield Some");
        assert_eq!(valid.public_key(), "public");
        assert_eq!(valid.host(), "example.com");
        assert_eq!(valid.project_id().to_string(), "1");
    }
}
