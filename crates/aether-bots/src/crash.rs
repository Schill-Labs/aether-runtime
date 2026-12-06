//! Crash and panic capture integration with `aether-crash`.
//!
//! Provides two complementary layers:
//! 1. Per-step panic boundary ([`catch_step_panic`]) using `std::panic::catch_unwind` +
//!    `aether_crash::capture_frames` / `aether_crash::build_report` / `aether_crash::write_report_in`,
//!    preserving full bot repro context (`seed`, `tick`, `policy`, `position`, `last_inputs`) in
//!    the crash JSON `extra` payload without mutating process-wide hooks during unit tests.
//! 2. Process-wide hook installation ([`install_process_crash_hook`]) delegating to
//!    `aether_crash::install` for standalone headless soak runners and CI binaries (covering
//!    unhandled Windows SEH exceptions and non-unwinding crashes).

use crate::world::{RecordedInput, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

/// Configuration for `aether-crash` integration inside [`crate::BotRunner`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashCaptureConfig {
    /// Catch unwinding panics during `world.step(...)` and record `AE-BOT-0301` findings.
    pub catch_panics: bool,
    /// Optional directory where `aether-crash` writes `crash_<pid>_<time>.json` and `.txt`.
    /// When `None`, stack frames are still captured and formatted in memory without disk I/O.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_dir: Option<PathBuf>,
    /// Application name copied into `aether-crash` reports.
    pub app_name: String,
    /// Application version copied into `aether-crash` reports.
    pub app_version: String,
    /// Build configuration label (`debug`, `development`, `test`, or `shipping`).
    pub build_config: String,
}

impl Default for CrashCaptureConfig {
    fn default() -> Self {
        Self {
            catch_panics: true,
            report_dir: None,
            app_name: "aether-bots".to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            build_config: if cfg!(debug_assertions) {
                "development".to_string()
            } else {
                "shipping".to_string()
            },
        }
    }
}

/// Summary of one panic/crash captured through `aether-crash`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CrashCaptureRecord {
    /// Schema version of the underlying `aether-crash` document.
    pub crash_schema: u32,
    /// Tick index on which the panic occurred.
    pub tick: u64,
    /// Run RNG seed for reproduction.
    pub seed: u64,
    /// Scene identifier.
    pub scene: String,
    /// Bot policy name.
    pub policy: String,
    /// Bot position immediately before the panicking step.
    pub position: Vec3,
    /// Extracted panic message payload.
    pub message: String,
    /// Number of stack frames captured by `aether_crash::capture_frames`.
    pub frames_total: usize,
    /// Number of captured frames resolved to a symbol.
    pub frames_symbolicated: usize,
    /// Path to the JSON crash file written by `aether_crash::write_report_in`, if disk output was enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_path: Option<String>,
    /// Human-readable rendered stack summary from `aether_crash::render_text`.
    pub text_summary: String,
}

/// Context attached to a captured crash report for deterministic reproduction.
#[derive(Clone, Debug)]
pub struct CrashBotContext<'a> {
    /// Scene identifier.
    pub scene: &'a str,
    /// Policy name.
    pub policy: &'a str,
    /// Run seed.
    pub seed: u64,
    /// Tick index where the step executed.
    pub tick: u64,
    /// Bot world position prior to the step.
    pub position: Vec3,
    /// Trailing window of inputs immediately preceding the crash.
    pub last_inputs: &'a [RecordedInput],
}

/// Install the process-wide `aether-crash` panic hook (and Windows SEH exception filter).
///
/// Idempotent (first call wins inside `aether-crash`). Intended for headless soak binaries
/// and CI harnesses rather than parallel unit tests.
pub fn install_process_crash_hook(cfg: &CrashCaptureConfig) {
    let dir = cfg
        .report_dir
        .clone()
        .unwrap_or_else(aether_crash::default_report_dir);
    aether_crash::install(aether_crash::CrashConfig {
        app_name: cfg.app_name.clone(),
        app_version: cfg.app_version.clone(),
        build_config: cfg.build_config.clone(),
        report_dir: dir,
    });
}

fn extract_panic_payload(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic payload".to_string()
    }
}

/// Execute `f` inside a panic boundary. On panic, captures stack frames via `aether-crash`,
/// attaches bot repro metadata, optionally writes the `.json` + `.txt` crash files to
/// `cfg.report_dir`, and returns `Err(Box<CrashCaptureRecord>)`.
pub fn catch_step_panic<T, F>(
    cfg: &CrashCaptureConfig,
    ctx: &CrashBotContext<'_>,
    f: F,
) -> Result<T, Box<CrashCaptureRecord>>
where
    F: FnOnce() -> T,
{
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(val) => Ok(val),
        Err(payload) => {
            let message = extract_panic_payload(payload.as_ref());
            let extra = json!({
                "source": "aether-bots",
                "scene": ctx.scene,
                "policy": ctx.policy,
                "seed": ctx.seed,
                "tick": ctx.tick,
                "position": ctx.position,
                "last_inputs": ctx.last_inputs,
            });

            let frames = aether_crash::capture_frames();
            let report =
                aether_crash::build_report("bot_panic", &message, Some(extra.clone()), &frames);
            let text_summary = aether_crash::render_text(&report);
            let frames_total = report["frames_total"]
                .as_u64()
                .unwrap_or(frames.len() as u64) as usize;
            let frames_symbolicated = report["frames_symbolicated"].as_u64().unwrap_or(0) as usize;

            let report_path = cfg.report_dir.as_deref().and_then(|dir| {
                aether_crash::write_report_in(dir, "bot_panic", &message, Some(extra))
                    .map(|p| p.display().to_string())
            });

            Err(Box::new(CrashCaptureRecord {
                crash_schema: 1,
                tick: ctx.tick,
                seed: ctx.seed,
                scene: ctx.scene.to_string(),
                policy: ctx.policy.to_string(),
                position: ctx.position,
                message,
                frames_total,
                frames_symbolicated,
                report_path,
                text_summary,
            }))
        }
    }
}
