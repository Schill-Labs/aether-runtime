use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(label: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("aether_crash_probe_{label}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn only_report(dir: &Path) -> Value {
    let mut jsons: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("crash dir exists")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    assert_eq!(jsons.len(), 1, "exactly one report expected in {}", dir.display());
    serde_json::from_slice(&std::fs::read(jsons.pop().unwrap()).unwrap()).unwrap()
}

#[test]
fn panic_writes_a_report_with_frames_and_build_config() {
    let dir = scratch("panic");
    let st = Command::new(env!("CARGO_BIN_EXE_aether-crash-probe"))
        .args(["panic", &dir.to_string_lossy()])
        .output()
        .expect("run probe");
    assert!(!st.status.success(), "the probe crashes on purpose");
    let r = only_report(&dir);
    assert_eq!(r["kind"], "panic");
    assert!(r["message"].as_str().unwrap().contains("probe panic"), "{r}");
    assert_eq!(r["build_config"], "test");
    assert!(r["frames_total"].as_u64().unwrap() >= 3);
    let txt = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .find(|e| e.path().extension().is_some_and(|x| x == "txt"))
        .expect("text copy");
    assert!(std::fs::read_to_string(txt.path()).unwrap().contains("probe panic"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn access_violation_is_caught_by_the_exception_filter() {
    let dir = scratch("segv");
    let st = Command::new(env!("CARGO_BIN_EXE_aether-crash-probe"))
        .args(["segv", &dir.to_string_lossy()])
        .output()
        .expect("run probe");
    assert!(!st.status.success());
    let r = only_report(&dir);
    assert_eq!(r["kind"], "exception");
    assert_eq!(r["extra"]["exception_code"], "0xc0000005", "access violation code: {r}");
    assert!(r["frames_total"].as_u64().unwrap() >= 3);
    let _ = std::fs::remove_dir_all(&dir);
}

/// End to end offline symbolication: the probe is built with line tables and a separate PDB;
/// a report from the (symbol-less at runtime) run is resolved from the PDB afterwards.
#[cfg(windows)]
#[test]
fn offline_symbolication_resolves_frames_from_the_pdb() {
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_aether-crash-probe"));
    let pdb = exe.with_file_name("aether_crash_probe.pdb");
    if !pdb.is_file() {
        eprintln!("skipped: {} not produced by this profile", pdb.display());
        return;
    }
    // Run from a copy of the exe without the PDB beside it, as a shipped build would be.
    let dir = scratch("sym");
    std::fs::create_dir_all(&dir).unwrap();
    let lone = dir.join("probe.exe");
    std::fs::copy(&exe, &lone).unwrap();
    let st = Command::new(&lone).args(["panic", &dir.join("reports").to_string_lossy()]).output().unwrap();
    assert!(!st.status.success());
    let report = only_report(&dir.join("reports"));
    let (sym, n) = aether_crash::symbolicate_report(&report, &pdb).expect("symbolicate");
    assert!(n > 0, "at least one frame resolves from the pdb");
    let names: Vec<&str> = sym["frames"].as_array().unwrap().iter().filter_map(|f| f["symbol"].as_str()).collect();
    assert!(names.iter().any(|n| n.contains("probe") || n.contains("main")), "{names:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
