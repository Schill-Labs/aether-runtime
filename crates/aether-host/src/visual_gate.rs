//! Golden-image gate. Capture stays with the caller (`capture_frame` on a GPU, or any PNG
//! the caller already wrote). Diffs go through `compare_image`, which also writes the heatmap.
//!
//! shortcut: the `software` profile only loosens thresholds for a CPU/WARP adapter, it does not
//! rasterize; point the same capture closure at a software frame if CI grows one.

use crate::agent_eyes::{self, compare_image_cmd};
use crate::app::hex_sha256_pub;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SCHEMA: &str = "aether.visual.v1";
pub const CASES_REL: &str = "tests/visual/cases.json";
pub const GOLDEN_REL: &str = "tests/visual/goldens";
/// Heatmaps must stay under the `compare_image` write sandbox.
pub const EVIDENCE_REL: &str = "evidence/agent/eyes/visual";
pub const ENV_GPU: &str = "AETHER_GPU";
pub const ENV_BLESS: &str = "AETHER_VISUAL_BLESS";
pub const ENV_PROFILE: &str = "AETHER_VISUAL_PROFILE";
pub const ENV_BACKEND: &str = "AETHER_GPU_BACKEND";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Thresholds {
    pub mean_delta_e_max: f64,
    pub p99_abs_diff_max: f64,
    pub mae_max: f64,
    pub ssim_min: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Perturb {
    pub roughness_delta: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisualCase {
    pub id: String,
    pub scene: String,
    pub camera: Value,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub perturb: Option<Perturb>,
    #[serde(default = "expect_pass")]
    pub expect: String,
    #[serde(default)]
    pub compares_to: Option<String>,
    #[serde(default)]
    pub note: String,
    /// The golden for this case has not been blessed yet. A missing golden is then reported as
    /// `pending_golden` and does not fail the gate. Remove the flag when the golden is committed;
    /// a pending case that already has a golden is a failure (`pending_but_golden_exists`), so
    /// the flag cannot silently outlive the bless.
    #[serde(default)]
    pub pending: bool,
}

fn expect_pass() -> String {
    "pass".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CasesFile {
    pub schema: String,
    pub profiles: BTreeMap<String, Thresholds>,
    pub cases: Vec<VisualCase>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DiffMetrics {
    pub mean_delta_e: f64,
    pub p99_abs_diff: f64,
    pub mae: f64,
    pub ssim: f64,
    pub psnr_db: f64,
    pub changed_pixel_pct: f64,
    pub width: u32,
    pub height: u32,
    pub heatmap_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShotReport {
    pub id: String,
    pub passed: bool,
    pub expect: String,
    pub reason: Option<String>,
    pub failed_metrics: Vec<String>,
    pub golden: String,
    pub captured: Option<String>,
    pub heatmap_path: Option<String>,
    pub metrics: Option<DiffMetrics>,
    pub blessed: bool,
    /// What to do about the failure, in words an agent can act on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateReport {
    pub schema: String,
    pub ok: bool,
    pub profile: String,
    pub blessed: bool,
    pub shots: Vec<ShotReport>,
}

pub struct RunOptions<'a> {
    pub profile: &'a str,
    pub golden_dir: &'a Path,
    /// Project-relative directory. Heatmaps are `{evidence_rel}/{id}/heatmap.png`.
    pub evidence_rel: &'a str,
    pub bless: bool,
}

pub fn gpu_enabled() -> bool {
    std::env::var(ENV_GPU).ok().as_deref() == Some("1")
}

pub fn bless_enabled() -> bool {
    std::env::var(ENV_BLESS).ok().as_deref() == Some("1")
}

pub fn profile_from_env() -> String {
    std::env::var(ENV_PROFILE).unwrap_or_else(|_| "gpu".into())
}

pub fn gpu_backend_from_env() -> Result<wgpu::Backends, String> {
    let raw = std::env::var(ENV_BACKEND).unwrap_or_else(|_| "primary".into());
    match raw.to_ascii_lowercase().as_str() {
        "primary" | "" => Ok(wgpu::Backends::PRIMARY),
        "dx12" | "d3d12" => Ok(wgpu::Backends::DX12),
        "vulkan" | "vk" => Ok(wgpu::Backends::VULKAN),
        "metal" => Ok(wgpu::Backends::METAL),
        other => Err(format!(
            "{ENV_BACKEND} must be primary, dx12, vulkan, or metal (got {other})"
        )),
    }
}

pub fn load_cases(path: &Path) -> Result<CasesFile, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let cases: CasesFile =
        serde_json::from_str(&text).map_err(|e| format!("parse {}: {e}", path.display()))?;
    validate_cases(&cases)?;
    Ok(cases)
}

pub fn validate_cases(cases: &CasesFile) -> Result<(), String> {
    if cases.schema != SCHEMA {
        return Err(format!("schema must be {SCHEMA}, got {}", cases.schema));
    }
    let gpu = cases
        .profiles
        .get("gpu")
        .ok_or("profiles.gpu is required")?;
    let software = cases
        .profiles
        .get("software")
        .ok_or("profiles.software is required")?;
    check_thresholds("gpu", gpu)?;
    check_thresholds("software", software)?;
    if !(software.mean_delta_e_max > gpu.mean_delta_e_max
        && software.p99_abs_diff_max > gpu.p99_abs_diff_max
        && software.mae_max > gpu.mae_max
        && software.ssim_min < gpu.ssim_min)
    {
        return Err("profiles.software must be strictly looser than profiles.gpu".into());
    }
    if cases.cases.is_empty() {
        return Err("cases is empty".into());
    }
    let mut seen = BTreeMap::<&str, &VisualCase>::new();
    for case in &cases.cases {
        if !valid_id(&case.id) {
            return Err(format!(
                "case id '{}' must match [a-z0-9_]{{1,64}}",
                case.id
            ));
        }
        if seen.insert(case.id.as_str(), case).is_some() {
            return Err(format!("duplicate case id '{}'", case.id));
        }
        if case.scene.trim().is_empty() {
            return Err(format!("{}: scene is empty", case.id));
        }
        if !(case.camera.is_string() || case.camera.is_object()) {
            return Err(format!("{}: camera must be a name or an object", case.id));
        }
        let pixels = u64::from(case.width) * u64::from(case.height);
        if case.width == 0
            || case.height == 0
            || case.width > 4096
            || case.height > 4096
            || pixels > 16_777_216
        {
            return Err(format!(
                "{}: resolution {}x{} is outside capture_frame limits",
                case.id, case.width, case.height
            ));
        }
        match case.expect.as_str() {
            "pass" => {
                if case.perturb.is_some() {
                    return Err(format!("{}: a passing shot cannot set perturb", case.id));
                }
            }
            "fail" => {
                let delta = case
                    .perturb
                    .as_ref()
                    .ok_or_else(|| format!("{}: expect fail requires perturb", case.id))?
                    .roughness_delta;
                if !delta.is_finite() || delta == 0.0 || !(-1.0..=1.0).contains(&delta) {
                    return Err(format!(
                        "{}: roughness_delta must be finite, non-zero, and in [-1, 1]",
                        case.id
                    ));
                }
                if case.compares_to.is_none() {
                    return Err(format!(
                        "{}: expect fail requires compares_to (the golden it must break)",
                        case.id
                    ));
                }
            }
            other => {
                return Err(format!(
                    "{}: expect must be pass or fail, got {other}",
                    case.id
                ))
            }
        }
    }
    for case in &cases.cases {
        if let Some(other) = case.compares_to.as_deref() {
            let target = seen
                .get(other)
                .ok_or_else(|| format!("{}: compares_to '{other}' is not a case", case.id))?;
            if target.expect != "pass" {
                return Err(format!(
                    "{}: compares_to '{other}' must be an expect-pass shot",
                    case.id
                ));
            }
        }
    }
    Ok(())
}

fn check_thresholds(name: &str, t: &Thresholds) -> Result<(), String> {
    let finite = t.mean_delta_e_max.is_finite()
        && t.p99_abs_diff_max.is_finite()
        && t.mae_max.is_finite()
        && t.ssim_min.is_finite();
    if !finite
        || t.mean_delta_e_max < 0.0
        || t.mae_max < 0.0
        || !(0.0..=255.0).contains(&t.p99_abs_diff_max)
        || !(0.0..=1.0).contains(&t.ssim_min)
    {
        return Err(format!("profiles.{name} has a threshold out of range"));
    }
    Ok(())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// A metric over its max fails. `ssim` fails when it is under `ssim_min`. The bound itself passes.
pub fn over_threshold(m: &DiffMetrics, t: &Thresholds) -> Vec<&'static str> {
    let mut failed = Vec::new();
    if m.mean_delta_e > t.mean_delta_e_max {
        failed.push("mean_delta_e");
    }
    if m.p99_abs_diff > t.p99_abs_diff_max {
        failed.push("p99_abs_diff");
    }
    if m.mae > t.mae_max {
        failed.push("mae");
    }
    if m.ssim < t.ssim_min {
        failed.push("ssim");
    }
    failed
}

pub fn run_gate(
    root: &Path,
    cases: &CasesFile,
    opt: &RunOptions,
    mut capture: impl FnMut(&VisualCase) -> Result<String, String>,
) -> Result<GateReport, String> {
    validate_cases(cases)?;
    let thresholds = cases
        .profiles
        .get(opt.profile)
        .ok_or_else(|| format!("unknown profile '{}'", opt.profile))?
        .clone();
    let evidence_rel = opt.evidence_rel.trim_matches('/');
    let evidence_abs = project_rel(root, evidence_rel)?;
    if !evidence_rel.starts_with("evidence/agent/eyes/") && evidence_rel != "evidence/agent/eyes" {
        return Err(format!(
            "evidence_rel must stay under evidence/agent/eyes/ (compare_image write sandbox), got '{evidence_rel}'"
        ));
    }
    fs::create_dir_all(&evidence_abs).map_err(|e| format!("create evidence dir: {e}"))?;
    fs::create_dir_all(opt.golden_dir).map_err(|e| format!("create golden dir: {e}"))?;

    let mut shots = Vec::with_capacity(cases.cases.len());
    for case in &cases.cases {
        shots.push(run_shot(
            root,
            case,
            &thresholds,
            opt,
            &evidence_abs,
            &mut capture,
        ));
    }
    let report = GateReport {
        schema: SCHEMA.into(),
        ok: shots.iter().all(|s| s.passed),
        profile: opt.profile.into(),
        blessed: opt.bless,
        shots,
    };
    let report_path = evidence_abs.join("report.json");
    let body = serde_json::to_string_pretty(&report).map_err(|e| format!("report json: {e}"))?;
    fs::write(&report_path, body).map_err(|e| format!("write {}: {e}", report_path.display()))?;
    Ok(report)
}

fn run_shot(
    root: &Path,
    case: &VisualCase,
    thresholds: &Thresholds,
    opt: &RunOptions,
    evidence_abs: &Path,
    capture: &mut impl FnMut(&VisualCase) -> Result<String, String>,
) -> ShotReport {
    let reference_id = case.compares_to.as_deref().unwrap_or(case.id.as_str());
    let golden_abs = opt.golden_dir.join(format!("{reference_id}.png"));
    let golden_display = display_path(root, &golden_abs);
    let base = ShotReport {
        id: case.id.clone(),
        passed: false,
        expect: case.expect.clone(),
        reason: None,
        failed_metrics: Vec::new(),
        golden: golden_display,
        captured: None,
        heatmap_path: None,
        metrics: None,
        blessed: false,
        hint: None,
    };
    if opt.bless && case.expect == "fail" {
        return ShotReport {
            passed: true,
            reason: Some("skipped_negative_control".into()),
            ..base
        };
    }

    let captured_rel = match capture(case) {
        Ok(rel) => rel,
        Err(e) => {
            return ShotReport {
                reason: Some(format!("capture: {e}")),
                ..base
            };
        }
    };
    let captured_abs = match project_rel(root, &captured_rel) {
        Ok(p) => p,
        Err(e) => {
            return ShotReport {
                reason: Some(e),
                ..base
            };
        }
    };
    let mut shot = ShotReport {
        captured: Some(captured_rel.clone()),
        ..base
    };

    if opt.bless && case.expect == "pass" {
        let bytes = match fs::read(&captured_abs) {
            Ok(b) => b,
            Err(e) => {
                shot.reason = Some(format!("read capture: {e}"));
                return shot;
            }
        };
        let own_golden = opt.golden_dir.join(format!("{}.png", case.id));
        if let Err(e) = fs::write(&own_golden, &bytes) {
            shot.reason = Some(format!("write golden: {e}"));
            return shot;
        }
        let sha = hex_sha256_pub(&bytes);
        let shown = display_path(root, &own_golden);
        if let Err(e) = append_bless_log(evidence_abs, &case.id, &sha, &shown) {
            shot.reason = Some(e);
            return shot;
        }
        shot.golden = shown;
        shot.blessed = true;
        shot.passed = true;
        return shot;
    }

    if case.pending && golden_abs.is_file() {
        shot.reason = Some("pending_but_golden_exists".into());
        shot.hint = Some(format!(
            "case '{}' is marked pending in {CASES_REL} but {} exists; remove \"pending\" from the case",
            case.id, shot.golden
        ));
        return shot;
    }
    if !golden_abs.is_file() {
        if case.pending {
            shot.passed = true;
            shot.reason = Some("pending_golden".into());
            return shot;
        }
        shot.reason = Some("missing_golden".into());
        shot.hint = Some(format!(
            "no golden at {}. Bless it on the real GPU (see docs/pipeline/VISUAL_GATE.md: set {ENV_GPU}=1, {ENV_BACKEND}=<backend>, {ENV_BLESS}=1 and run `cargo test -p aether-host --test visual_regression -- --ignored visual_gate_gpu --test-threads=1`), review the PNG, commit it; or mark case '{}' \"pending\": true in {CASES_REL} until then",
            shot.golden, case.id
        ));
        return shot;
    }
    let heatmap_rel = format!(
        "{}/{}/heatmap.png",
        opt.evidence_rel.trim_matches('/'),
        case.id
    );
    let compared = compare_image_cmd(&json!({
        "captured_path": captured_rel,
        "reference_path": display_path(root, &golden_abs),
        "heatmap_path": heatmap_rel,
        "grid_cols": 8,
        "grid_rows": 8,
        "top_k": 5
    }));
    let compared = match compared {
        Ok(v) => v,
        Err(e) => {
            shot.reason = Some(format!("compare: {e}"));
            return shot;
        }
    };
    let metrics = match metrics_from_compare(&compared) {
        Ok(m) => m,
        Err(e) => {
            shot.reason = Some(e);
            return shot;
        }
    };
    shot.heatmap_path = compared
        .get("heatmap_path")
        .and_then(Value::as_str)
        .map(str::to_string);
    let mut failed = over_threshold(&metrics, thresholds);
    if metrics.width != case.width || metrics.height != case.height {
        failed.push("resolution");
    }
    shot.failed_metrics = failed.into_iter().map(str::to_string).collect();
    shot.metrics = Some(metrics);
    if case.expect == "fail" {
        shot.passed = !shot.failed_metrics.is_empty();
        if !shot.passed {
            shot.reason = Some("expected_fail_but_matched".into());
        }
    } else {
        shot.passed = shot.failed_metrics.is_empty();
        if !shot.passed {
            shot.reason = shot.failed_metrics.first().cloned();
        }
    }
    shot
}

fn metrics_from_compare(v: &Value) -> Result<DiffMetrics, String> {
    let num = |key: &str| -> Result<f64, String> {
        v.get(key)
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("compare_image missing numeric '{key}'"))
    };
    Ok(DiffMetrics {
        mean_delta_e: num("mean_delta_e")?,
        p99_abs_diff: num("p99_abs_diff")?,
        mae: num("mae")?,
        ssim: num("ssim")?,
        psnr_db: num("psnr_db")?,
        changed_pixel_pct: num("changed_pixel_pct")?,
        width: num("width")? as u32,
        height: num("height")? as u32,
        heatmap_sha256: v
            .get("heatmap_sha256")
            .and_then(Value::as_str)
            .ok_or("compare_image missing heatmap_sha256")?
            .to_string(),
    })
}

fn append_bless_log(evidence_abs: &Path, id: &str, sha: &str, golden: &str) -> Result<(), String> {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let line = format!("{ms}\tbless\t{id}\tsha256={sha}\t{golden}\n");
    eprintln!("visual_gate bless {id} sha256={sha} -> {golden}");
    let path = evidence_abs.join("bless.log");
    let mut prev = fs::read_to_string(&path).unwrap_or_default();
    prev.push_str(&line);
    fs::write(&path, prev).map_err(|e| format!("write bless log: {e}"))
}

fn project_rel(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel = rel.trim();
    if rel.is_empty() || rel.contains('\0') || Path::new(rel).is_absolute() {
        return Err(format!("path must be project-relative: '{rel}'"));
    }
    if rel.split(['/', '\\']).any(|p| p == "..") {
        return Err(format!("path must not contain '..': '{rel}'"));
    }
    Ok(root.join(rel))
}

fn display_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

pub fn project_root() -> Result<PathBuf, String> {
    let env = std::env::var("AETHER_PROJECT_ROOT").ok();
    let cwd = std::env::current_dir().map_err(|e| format!("cwd: {e}"))?;
    agent_eyes::find_project_root(env.as_deref(), &cwd)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thresholds() -> Thresholds {
        Thresholds {
            mean_delta_e_max: 2.0,
            p99_abs_diff_max: 3.0,
            mae_max: 1.0,
            ssim_min: 0.99,
        }
    }

    fn metrics() -> DiffMetrics {
        DiffMetrics {
            mean_delta_e: 2.0,
            p99_abs_diff: 3.0,
            mae: 1.0,
            ssim: 0.99,
            psnr_db: 40.0,
            changed_pixel_pct: 0.0,
            width: 8,
            height: 8,
            heatmap_sha256: String::new(),
        }
    }

    #[test]
    fn threshold_boundary_is_inclusive_pass() {
        let t = thresholds();
        assert!(over_threshold(&metrics(), &t).is_empty());
        let mut over = metrics();
        over.mean_delta_e = 2.001;
        assert_eq!(over_threshold(&over, &t), ["mean_delta_e"]);
        over.mean_delta_e = 2.0;
        over.ssim = 0.989;
        assert_eq!(over_threshold(&over, &t), ["ssim"]);
    }
}
