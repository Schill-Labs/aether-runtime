//! Cheap process-start timing marks (`--startup-timing` / `AETHER_STARTUP_TIMING=1`).
//!
//! Marks are recorded unconditionally (a handful of `Instant` reads); the single JSON line is
//! only printed when timing is enabled.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
static ENABLED: AtomicBool = AtomicBool::new(false);
static EMITTED: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<Vec<(&'static str, f64)>> = Mutex::new(Vec::new());
static PIPELINES: Mutex<Option<(u32, f64, bool)>> = Mutex::new(None);

/// Call first thing in `main`. `flag` is the parsed CLI flag; the env var also enables timing.
pub fn init(flag: bool) {
    let _ = START.get_or_init(Instant::now);
    if flag || env_enabled() {
        ENABLED.store(true, Ordering::Relaxed);
    }
}

fn env_enabled() -> bool {
    std::env::var("AETHER_STARTUP_TIMING").is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

/// Turn timing output on (used when the flag is parsed after `init`).
pub fn enable() {
    ENABLED.store(true, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Record `name` once, in milliseconds since [`init`]. Later calls with the same name are ignored.
/// Marks `first_frame_presented`, or `first_frame_rendered` when no window exists, print the line.
pub fn mark(name: &'static str) {
    let ms = START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0;
    let windowed = {
        let mut marks = lock(&STATE);
        if marks.iter().any(|(n, _)| *n == name) {
            return;
        }
        marks.push((name, ms));
        marks.iter().any(|(n, _)| *n == "window_created")
    };
    let emit = name == "first_frame_presented" || (name == "first_frame_rendered" && !windowed);
    if emit && enabled() {
        emit_once();
    }
}

/// Pipeline-creation summary for the startup line (set by the renderer at first frame).
pub fn set_pipeline_summary(startup_count: u32, startup_total_ms: f64, cache_active: bool) {
    *lock(&PIPELINES) = Some((startup_count, startup_total_ms, cache_active));
}

/// Milliseconds recorded for `name`, if marked.
pub fn get(name: &str) -> Option<f64> {
    lock(&STATE).iter().find(|(n, _)| *n == name).map(|(_, ms)| *ms)
}

/// Build the one-line JSON report from the marks recorded so far.
pub fn report_json() -> String {
    fn field(v: Option<f64>) -> String {
        v.map_or_else(|| "null".to_string(), |ms| format!("{ms:.1}"))
    }
    let first = get("first_frame_presented").or_else(|| get("first_frame_rendered"));
    let pipelines = match *lock(&PIPELINES) {
        Some((count, ms, cache)) => format!(
            ",\"startup_pipelines\":{count},\"startup_pipeline_ms\":{ms:.1},\"pso_cache\":{cache}"
        ),
        None => String::new(),
    };
    // Finer-grained marks (instance_created, adapter_ready, scene_synced, ...) as extra detail.
    let extra: String = lock(&STATE)
        .iter()
        .filter(|(n, _)| {
            !matches!(
                *n,
                "window_created" | "device_ready" | "pipelines_ready" | "first_frame_presented" | "first_frame_rendered"
            )
        })
        .map(|(n, ms)| format!(",\"{n}\":{ms:.1}"))
        .collect();
    format!(
        "{{\"startup_timing_ms\":{{\"window_created\":{},\"device_ready\":{},\"pipelines_ready\":{},\"first_frame_presented\":{}{}}}{}}}",
        field(get("window_created")),
        field(get("device_ready")),
        field(get("pipelines_ready")),
        field(first),
        extra,
        pipelines
    )
}

fn emit_once() {
    if !EMITTED.swap(true, Ordering::Relaxed) {
        println!("{}", report_json());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_is_one_line_json_with_all_fields() {
        init(false);
        mark("device_ready");
        mark("device_ready");
        let json = report_json();
        assert!(!json.contains('\n'));
        let v: serde_json::Value = serde_json::from_str(&json).expect("valid json");
        let t = &v["startup_timing_ms"];
        assert!(t["device_ready"].is_number());
        assert!(t.get("first_frame_presented").is_some());
        assert!(t.get("window_created").is_some());
        assert!(t.get("pipelines_ready").is_some());
    }
}
