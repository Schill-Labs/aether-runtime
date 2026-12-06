//! Local crash reporter. No upload service, no daemon.
//!
//! [`install`] hooks panics (every platform) and, on Windows, unhandled structured exceptions
//! such as access violations. When one fires, a JSON report and a readable text copy are written
//! to the crash directory. Every stack frame is stored as a module-relative address (`rva`) so a
//! stripped shipping binary can still be symbolicated later, and is resolved to a function name,
//! file and line immediately whenever symbols are reachable at crash time (debug info inside the
//! binary, or the `.pdb` beside the executable on Windows).
//!
//! Offline symbolication of a report written by a stripped binary: [`symbolicate_report`] with
//! the matching symbol file (a `.pdb`, Windows only). ELF/Mach-O split-debuginfo lookup is not
//! implemented; on those platforms symbols resolve only when they are inside the binary.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Settings for [`install`].
#[derive(Clone, Debug)]
pub struct CrashConfig {
    pub app_name: String,
    pub app_version: String,
    /// `debug`, `development`, `test` or `shipping`, copied into every report.
    pub build_config: String,
    pub report_dir: PathBuf,
}

static CONFIG: OnceLock<CrashConfig> = OnceLock::new();
static WRITING: Mutex<()> = Mutex::new(());

/// Default crash directory: `AETHER_CRASH_DIR` or `<temp>/aether_crashes`.
pub fn default_report_dir() -> PathBuf {
    std::env::var_os("AETHER_CRASH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("aether_crashes"))
}

/// Install the panic hook (and the Windows exception filter). Idempotent: the first call wins.
pub fn install(cfg: CrashConfig) {
    if CONFIG.set(cfg).is_err() {
        return;
    }
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = panic_message(info);
        let _ = capture_and_write("panic", &message, None);
        prev(info);
    }));
    #[cfg(windows)]
    windows_seh::install();
}

fn panic_message(info: &std::panic::PanicHookInfo<'_>) -> String {
    let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = info.payload().downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic payload".to_string()
    };
    match info.location() {
        Some(l) => format!("{payload} at {}:{}:{}", l.file(), l.line(), l.column()),
        None => payload,
    }
}

/// One captured stack frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub ip: u64,
    pub module_base: u64,
    /// `ip - module_base` when the module is known.
    pub rva: Option<u64>,
    pub symbol: Option<String>,
    pub file: Option<String>,
    pub line: Option<u32>,
}

impl Frame {
    fn to_json(&self) -> Value {
        json!({
            "ip": format!("{:#x}", self.ip),
            "module_base": format!("{:#x}", self.module_base),
            "rva": self.rva.map(|r| format!("{r:#x}")),
            "symbol": self.symbol,
            "file": self.file,
            "line": self.line,
        })
    }
}

/// Walk the current stack, resolving symbols where possible.
pub fn capture_frames() -> Vec<Frame> {
    let mut frames = Vec::new();
    backtrace::trace(|f| {
        let ip = f.ip() as usize as u64;
        let base = f.module_base_address().map(|p| p as usize as u64).unwrap_or(0);
        let mut fr = Frame {
            ip,
            module_base: base,
            rva: (base != 0 && ip >= base).then(|| ip - base),
            symbol: None,
            file: None,
            line: None,
        };
        backtrace::resolve_frame(f, |s| {
            if fr.symbol.is_none() {
                fr.symbol = s.name().map(|n| n.to_string());
                fr.file = s.filename().map(|p| p.display().to_string());
                fr.line = s.lineno();
            }
        });
        frames.push(fr);
        frames.len() < 128
    });
    frames
}

/// Build the report document (no I/O).
pub fn build_report(kind: &str, message: &str, extra: Option<Value>, frames: &[Frame]) -> Value {
    let cfg = CONFIG.get();
    let symbolicated = frames.iter().filter(|f| f.symbol.is_some()).count();
    json!({
        "schema": 1,
        "kind": kind,
        "message": message,
        "app": cfg.map(|c| c.app_name.as_str()),
        "version": cfg.map(|c| c.app_version.as_str()),
        "build_config": cfg.map(|c| c.build_config.as_str()),
        "unix_time": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        "pid": std::process::id(),
        "thread": std::thread::current().name().unwrap_or("<unnamed>"),
        "exe": std::env::current_exe().ok().map(|p| p.display().to_string()),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "extra": extra,
        "frames_total": frames.len(),
        "frames_symbolicated": symbolicated,
        "frames": frames.iter().map(Frame::to_json).collect::<Vec<_>>(),
    })
}

/// Render a report as readable text.
pub fn render_text(report: &Value) -> String {
    let s = |k: &str| report[k].as_str().unwrap_or("?").to_string();
    let mut out = format!(
        "{} {} ({}) crashed: {}\nmessage: {}\nframes symbolicated: {}/{}\n\n",
        s("app"),
        s("version"),
        s("build_config"),
        s("kind"),
        s("message"),
        report["frames_symbolicated"],
        report["frames_total"]
    );
    for (i, f) in report["frames"].as_array().into_iter().flatten().enumerate() {
        let sym = f["symbol"].as_str().unwrap_or("<no symbol>");
        let loc = match (f["file"].as_str(), f["line"].as_u64()) {
            (Some(file), Some(line)) => format!("  {file}:{line}"),
            _ => String::new(),
        };
        out.push_str(&format!(
            "{i:>3}  {}  rva={}  {sym}{loc}\n",
            f["ip"].as_str().unwrap_or("?"),
            f["rva"].as_str().unwrap_or("?")
        ));
    }
    out
}

/// Capture the current stack and write `crash_<pid>_<time>.json` and `.txt`. Returns the JSON path.
pub fn capture_and_write(kind: &str, message: &str, extra: Option<Value>) -> Option<PathBuf> {
    let dir = CONFIG.get().map(|c| c.report_dir.clone()).unwrap_or_else(default_report_dir);
    write_report_in(&dir, kind, message, extra)
}

/// Capture the current stack and write the report into `dir` (independent of [`install`]).
pub fn write_report_in(
    dir: &Path,
    kind: &str,
    message: &str,
    extra: Option<Value>,
) -> Option<PathBuf> {
    // One report at a time; a crash while writing a crash report must not recurse forever.
    let _guard = WRITING.try_lock().ok()?;
    let frames = capture_frames();
    let report = build_report(kind, message, extra, &frames);
    if dir.is_file() || std::fs::create_dir_all(dir).is_err() {
        return None;
    }
    let stem = format!(
        "crash_{}_{}",
        std::process::id(),
        report["unix_time"].as_u64().unwrap_or(0)
    );
    let json_path = dir.join(format!("{stem}.json"));
    std::fs::write(&json_path, serde_json::to_vec_pretty(&report).ok()?).ok()?;
    let _ = std::fs::write(dir.join(format!("{stem}.txt")), render_text(&report));
    Some(json_path)
}

/// Resolve the frames of a stored report against a symbol file. Returns the updated report and
/// how many frames gained a symbol. Windows only (`.pdb` via dbghelp); elsewhere returns an error.
pub fn symbolicate_report(report: &Value, symbol_file: &Path) -> Result<(Value, usize), String> {
    #[cfg(windows)]
    {
        windows_pdb::symbolicate(report, symbol_file)
    }
    #[cfg(not(windows))]
    {
        let _ = (report, symbol_file);
        Err("offline symbolication from a symbol file is only implemented for Windows .pdb files"
            .to_string())
    }
}

#[cfg(windows)]
mod windows_seh {
    use super::{capture_and_write, json};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SetUnhandledExceptionFilter, EXCEPTION_POINTERS,
    };

    const EXCEPTION_EXECUTE_HANDLER: i32 = 1;

    unsafe extern "system" fn filter(info: *const EXCEPTION_POINTERS) -> i32 {
        let mut extra = json!({});
        if !info.is_null() {
            // SAFETY: the OS passes a valid EXCEPTION_POINTERS for the duration of the call.
            let rec = unsafe { (*info).ExceptionRecord };
            if !rec.is_null() {
                let (code, addr) = unsafe { ((*rec).ExceptionCode, (*rec).ExceptionAddress) };
                extra = json!({
                    "exception_code": format!("{:#010x}", code as u32),
                    "exception_address": format!("{:#x}", addr as usize),
                });
            }
        }
        let _ = capture_and_write("exception", "unhandled structured exception", Some(extra));
        EXCEPTION_EXECUTE_HANDLER
    }

    pub fn install() {
        // SAFETY: registering a process-wide filter; `filter` has the required signature.
        unsafe {
            SetUnhandledExceptionFilter(Some(filter));
        }
    }
}

#[cfg(windows)]
mod windows_pdb {
    use serde_json::Value;
    use std::path::Path;
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SymCleanup, SymFromAddrW, SymInitializeW, SymLoadModuleExW, SymSetOptions,
        SYMBOL_INFOW,
    };

    const SYMOPT_UNDNAME: u32 = 0x2;
    const FAKE_BASE: u64 = 0x1_0000_0000;
    const FAKE_SIZE: u32 = 0x4000_0000;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn symbolicate(report: &Value, pdb: &Path) -> Result<(Value, usize), String> {
        if !pdb.is_file() {
            return Err(format!("symbol file '{}' not found", pdb.display()));
        }
        let mut out = report.clone();
        let mut resolved = 0usize;
        // A private pseudo-handle keeps this away from the process's own symbol state.
        let process = 0x5359_4d42usize as *mut core::ffi::c_void;
        let pdb_w = wide(&pdb.display().to_string());
        let mod_w = wide("aether");
        // SAFETY: standard dbghelp initialisation with a virtual module backed by the PDB.
        unsafe {
            SymSetOptions(SYMOPT_UNDNAME);
            if SymInitializeW(process, std::ptr::null(), 0) == 0 {
                return Err("SymInitializeW failed".to_string());
            }
            let base = SymLoadModuleExW(
                process,
                std::ptr::null_mut(),
                pdb_w.as_ptr(),
                mod_w.as_ptr(),
                FAKE_BASE,
                FAKE_SIZE,
                std::ptr::null(),
                0,
            );
            if base == 0 {
                SymCleanup(process);
                return Err(format!("could not load '{}' as a symbol module", pdb.display()));
            }
            if let Some(frames) = out["frames"].as_array_mut() {
                for f in frames.iter_mut() {
                    let Some(rva) = f["rva"]
                        .as_str()
                        .and_then(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok())
                    else {
                        continue;
                    };
                    // 4 KiB of name space after the fixed header.
                    let mut buf = vec![0u64; (std::mem::size_of::<SYMBOL_INFOW>() + 4096) / 8 + 1];
                    let sym = buf.as_mut_ptr() as *mut SYMBOL_INFOW;
                    (*sym).SizeOfStruct = std::mem::size_of::<SYMBOL_INFOW>() as u32;
                    (*sym).MaxNameLen = 2048;
                    let mut disp = 0u64;
                    if SymFromAddrW(process, FAKE_BASE + rva, &mut disp, sym) != 0 {
                        let n = (*sym).NameLen as usize;
                        let name_ptr = (*sym).Name.as_ptr();
                        let name = String::from_utf16_lossy(std::slice::from_raw_parts(name_ptr, n));
                        f["symbol"] = Value::String(name);
                        resolved += 1;
                    } else if std::env::var_os("AETHER_SYM_DEBUG").is_some() {
                        eprintln!("SymFromAddrW failed rva={rva:#x} err={}", windows_sys::Win32::Foundation::GetLastError());
                    }
                }
            }
            SymCleanup(process);
        }
        let total_sym = out["frames"]
            .as_array()
            .map(|a| a.iter().filter(|f| f["symbol"].is_string()).count())
            .unwrap_or(0);
        out["frames_symbolicated"] = Value::from(total_sym);
        Ok((out, resolved))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captured_frames_have_addresses_and_modules() {
        let frames = capture_frames();
        assert!(frames.len() >= 3, "a test thread has several frames, got {}", frames.len());
        assert!(frames.iter().all(|f| f.ip != 0));
        #[cfg(windows)]
        assert!(
            frames.iter().any(|f| f.rva.is_some()),
            "on Windows frames carry module-relative addresses"
        );
    }

    #[test]
    fn report_text_and_json_agree() {
        let frames = vec![
            Frame { ip: 0x1010, module_base: 0x1000, rva: Some(0x10), symbol: Some("game::tick".into()), file: Some("tick.rs".into()), line: Some(7) },
            Frame { ip: 0x2020, module_base: 0x2000, rva: Some(0x20), symbol: None, file: None, line: None },
        ];
        let r = build_report("panic", "boom", None, &frames);
        assert_eq!(r["frames_total"], 2);
        assert_eq!(r["frames_symbolicated"], 1);
        assert_eq!(r["frames"][0]["rva"], "0x10");
        let t = render_text(&r);
        assert!(t.contains("game::tick") && t.contains("tick.rs:7") && t.contains("<no symbol>"), "{t}");
    }

    #[test]
    fn write_report_in_creates_json_and_text_and_refuses_a_file_as_dir() {
        let dir = std::env::temp_dir().join(format!("aether_crash_unit_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = write_report_in(&dir, "panic", "unit", None).expect("report written");
        let v: Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
        assert_eq!(v["message"], "unit");
        assert!(v["frames_total"].as_u64().unwrap() > 0);
        assert!(p.with_extension("txt").is_file());
        let blocker = dir.join("blocker");
        std::fs::write(&blocker, b"x").unwrap();
        assert!(write_report_in(&blocker, "panic", "x", None).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
