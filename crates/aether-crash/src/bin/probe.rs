//! Crash probe used by the crash-reporter tests and the shipping smoke check.
//!
//! `aether-crash-probe <panic|segv> <report_dir>` installs the reporter and then crashes on
//! purpose. It exits non-zero by design.

use aether_crash::{install, CrashConfig};
use std::path::PathBuf;

#[inline(never)]
fn crash_in_probe_leaf(mode: &str) {
    match mode {
        "panic" => panic!("probe panic"),
        "segv" => {
            // SAFETY: deliberately invalid write to provoke an access violation.
            unsafe { std::ptr::write_volatile(std::ptr::null_mut::<u32>().wrapping_add(16), 1) };
        }
        other => eprintln!("unknown mode '{other}'"),
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_else(|| "panic".to_string());
    let dir = args.next().map(PathBuf::from).unwrap_or_else(aether_crash::default_report_dir);
    install(CrashConfig {
        app_name: "aether-crash-probe".to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        build_config: "test".to_string(),
        report_dir: dir,
    });
    crash_in_probe_leaf(&mode);
}
