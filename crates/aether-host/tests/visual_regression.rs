//! Golden-image gate.
//!
//! CPU tests exercise `compare_image` through `visual_gate` with synthetic frames.
//! `visual_gate_gpu` is compiled and ignored unless `AETHER_GPU=1` and `--ignored`.

use aether_host::visual_gate::{
    self, bless_enabled, gpu_backend_from_env, gpu_enabled, load_cases, profile_from_env, run_gate,
    CasesFile, GateReport, RunOptions, VisualCase, CASES_REL, EVIDENCE_REL, GOLDEN_REL,
};
use aether_host::{AppConfig, EntityId, NativeAgentSession};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch {
    root: PathBuf,
    abs: PathBuf,
    rel: String,
}

impl Scratch {
    fn new() -> Self {
        let root = visual_gate::project_root().expect("project root");
        let rel = format!(
            "evidence/agent/eyes/_test_tmp/visual_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let abs = root.join(&rel);
        fs::create_dir_all(abs.join("goldens")).unwrap();
        Self { root, abs, rel }
    }

    fn goldens(&self) -> PathBuf {
        self.abs.join("goldens")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.abs);
    }
}

fn cases_file() -> CasesFile {
    let root = visual_gate::project_root().unwrap();
    load_cases(&root.join(CASES_REL)).unwrap()
}

fn small(mut cases: CasesFile) -> CasesFile {
    for case in &mut cases.cases {
        case.width = 64;
        case.height = 36;
        // These tests stand in for a blessed repo: a missing golden must fail unless a test says otherwise.
        case.pending = false;
    }
    cases
}

fn paint(w: u32, h: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
    for y in 0..h {
        for x in 0..w {
            let px = pixel(x, y);
            let i = ((y * w + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&px);
        }
    }
    rgba
}

fn write_frame(path: &Path, w: u32, h: u32, rgba: &[u8]) {
    aether_host::app::write_rgba8_png(path, w, h, rgba).unwrap();
}

fn shot<'a>(report: &'a GateReport, id: &str) -> &'a visual_gate::ShotReport {
    report
        .shots
        .iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("missing shot {id}"))
}

fn run(
    scratch: &Scratch,
    cases: &CasesFile,
    profile: &str,
    bless: bool,
    frames: &dyn Fn(&VisualCase) -> Vec<u8>,
) -> GateReport {
    run_gate(
        &scratch.root,
        cases,
        &RunOptions {
            profile,
            golden_dir: &scratch.goldens(),
            evidence_rel: &scratch.rel,
            bless,
        },
        |case| {
            let rel = format!("{}/{}.png", scratch.rel, case.id);
            write_frame(
                &scratch.root.join(&rel),
                case.width,
                case.height,
                &frames(case),
            );
            Ok(rel)
        },
    )
    .unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn cases_file_matches_gate_contract() {
    let cases = cases_file();
    assert_eq!(cases.schema, visual_gate::SCHEMA);
    let gpu = &cases.profiles["gpu"];
    let software = &cases.profiles["software"];
    assert!(software.mean_delta_e_max > gpu.mean_delta_e_max);
    assert!(software.p99_abs_diff_max > gpu.p99_abs_diff_max);
    assert!(software.mae_max > gpu.mae_max);
    assert!(software.ssim_min < gpu.ssim_min);
    let hero = shot_case(&cases, "greybox_hero");
    assert_eq!(hero.width, 512);
    assert_eq!(hero.height, 288);
    assert_eq!(hero.expect, "pass");
    assert!(hero.perturb.is_none());
    let rough = shot_case(&cases, "greybox_hero_roughness");
    assert_eq!(rough.expect, "fail");
    assert_eq!(rough.compares_to.as_deref(), Some("greybox_hero"));
    assert_eq!(rough.perturb.as_ref().unwrap().roughness_delta, 0.3);
}

fn shot_case<'a>(cases: &'a CasesFile, id: &str) -> &'a VisualCase {
    cases.cases.iter().find(|c| c.id == id).unwrap()
}

#[test]
fn missing_golden_is_a_failure() {
    let scratch = Scratch::new();
    let mut cases = small(cases_file());
    cases.cases.retain(|c| c.expect == "pass");
    let report = run(&scratch, &cases, "gpu", false, &|case| {
        paint(case.width, case.height, |_, _| [128, 128, 128, 255])
    });
    assert!(!report.ok);
    let hero = shot(&report, "greybox_hero");
    assert!(!hero.passed);
    assert_eq!(hero.reason.as_deref(), Some("missing_golden"));
}

#[test]
fn missing_golden_failure_carries_bless_instructions() {
    let scratch = Scratch::new();
    let mut cases = small(cases_file());
    cases.cases.retain(|c| c.expect == "pass");
    let report = run(&scratch, &cases, "gpu", false, &|case| {
        paint(case.width, case.height, |_, _| [128, 128, 128, 255])
    });
    let hint = shot(&report, "greybox_hero").hint.clone().unwrap_or_default();
    assert!(hint.contains("AETHER_VISUAL_BLESS"), "{hint}");
    assert!(hint.contains("visual_gate_gpu"), "{hint}");
    assert!(hint.contains("pending"), "{hint}");
}

#[test]
fn pending_case_without_golden_is_reported_but_does_not_fail() {
    let scratch = Scratch::new();
    let mut cases = small(cases_file());
    for case in &mut cases.cases {
        case.pending = true;
    }
    let report = run(&scratch, &cases, "gpu", false, &|case| {
        paint(case.width, case.height, |_, _| [128, 128, 128, 255])
    });
    assert!(report.ok, "{report:?}");
    for id in ["greybox_hero", "greybox_hero_roughness"] {
        assert_eq!(shot(&report, id).reason.as_deref(), Some("pending_golden"));
    }
}

#[test]
fn pending_flag_cannot_outlive_the_golden() {
    let scratch = Scratch::new();
    let mut cases = small(cases_file());
    let flat = |case: &VisualCase| paint(case.width, case.height, |_, _| [128, 128, 128, 255]);
    assert!(run(&scratch, &cases, "gpu", true, &flat).ok);
    for case in &mut cases.cases {
        case.pending = true;
    }
    let report = run(&scratch, &cases, "gpu", false, &flat);
    assert!(!report.ok);
    assert_eq!(
        shot(&report, "greybox_hero").reason.as_deref(),
        Some("pending_but_golden_exists")
    );
}

/// Keeps cases.json honest: a case is pending exactly while its golden is not committed.
#[test]
fn committed_pending_flags_match_committed_goldens() {
    let root = visual_gate::project_root().unwrap();
    for case in cases_file().cases {
        let reference = case.compares_to.as_deref().unwrap_or(case.id.as_str());
        let golden = root.join(GOLDEN_REL).join(format!("{reference}.png"));
        assert_eq!(
            case.pending,
            !golden.is_file(),
            "case '{}': pending={} but golden {} {}",
            case.id,
            case.pending,
            golden.display(),
            if golden.is_file() { "exists" } else { "is missing" }
        );
    }
}

#[test]
fn bless_unchanged_three_times_and_roughness_perturbation_fails() {
    let scratch = Scratch::new();
    let cases = small(cases_file());
    let base = |case: &VisualCase| paint(case.width, case.height, |_, _| [128, 128, 128, 255]);
    let varied = |case: &VisualCase| {
        paint(case.width, case.height, |x, _| {
            if case.perturb.is_some() && x >= case.width / 2 {
                [16, 16, 16, 255]
            } else {
                [128, 128, 128, 255]
            }
        })
    };

    let blessed = run(&scratch, &cases, "gpu", true, &base);
    assert!(blessed.ok, "{blessed:?}");
    assert!(shot(&blessed, "greybox_hero").blessed);
    assert_eq!(
        shot(&blessed, "greybox_hero_roughness").reason.as_deref(),
        Some("skipped_negative_control")
    );
    let golden = scratch.goldens().join("greybox_hero.png");
    assert!(golden.is_file());
    assert!(!scratch
        .goldens()
        .join("greybox_hero_roughness.png")
        .exists());
    let log = fs::read_to_string(scratch.abs.join("bless.log")).unwrap();
    assert!(log
        .lines()
        .any(|line| line.split('\t').nth(2) == Some("greybox_hero")));
    assert!(!log
        .lines()
        .any(|line| line.split('\t').nth(2) == Some("greybox_hero_roughness")));

    let mut previous = None;
    for _ in 0..3 {
        let report = run(&scratch, &cases, "gpu", false, &varied);
        assert!(report.ok, "{report:?}");
        let hero = shot(&report, "greybox_hero");
        let metrics = hero.metrics.clone().unwrap();
        assert_eq!(metrics.mean_delta_e, 0.0);
        assert_eq!(metrics.mae, 0.0);
        assert_eq!(metrics.p99_abs_diff, 0.0);
        assert!(metrics.ssim >= 0.999);
        let rough = shot(&report, "greybox_hero_roughness");
        assert!(rough.passed, "roughness stand-in must fail the gpu profile");
        assert!(!rough.failed_metrics.is_empty());
        assert!(rough.metrics.as_ref().unwrap().mean_delta_e > 10.0);
        let heatmap = scratch.root.join(rough.heatmap_path.as_deref().unwrap());
        assert!(heatmap.is_file(), "{}", heatmap.display());
        if let Some(prev) = &previous {
            assert_eq!(shot(prev, "greybox_hero").metrics, hero.metrics);
            assert_eq!(shot(prev, "greybox_hero_roughness").metrics, rough.metrics);
        }
        let saved: GateReport =
            serde_json::from_str(&fs::read_to_string(scratch.abs.join("report.json")).unwrap())
                .unwrap();
        assert_eq!(saved.schema, visual_gate::SCHEMA);
        assert!(saved.ok);
        previous = Some(report);
    }
}

#[test]
fn software_profile_tolerates_drift_that_fails_gpu() {
    let scratch = Scratch::new();
    let mut cases = small(cases_file());
    cases.cases.retain(|c| c.id == "greybox_hero");
    let flat = |case: &VisualCase| paint(case.width, case.height, |_, _| [128, 128, 128, 255]);
    let drift = |case: &VisualCase| paint(case.width, case.height, |_, _| [136, 136, 136, 255]);
    assert!(run(&scratch, &cases, "gpu", true, &flat).ok);
    let gpu = run(&scratch, &cases, "gpu", false, &drift);
    assert!(!gpu.ok, "8-level drift must fail the gpu profile: {gpu:?}");
    assert!(!shot(&gpu, "greybox_hero").failed_metrics.is_empty());
    let software = run(&scratch, &cases, "software", false, &drift);
    assert!(
        software.ok,
        "same drift must pass the software profile: {software:?}"
    );
}

#[test]
#[ignore = "GPU golden gate; set AETHER_GPU=1 and pass --ignored"]
fn visual_gate_gpu() {
    if !gpu_enabled() {
        eprintln!(
            "visual_gate_gpu: {0} is not 1; not opening a device",
            visual_gate::ENV_GPU
        );
        return;
    }
    let backend = gpu_backend_from_env().unwrap_or_else(|e| panic!("{e}"));
    let root = visual_gate::project_root().unwrap();
    let cases = cases_file();
    let (width, height) = (cases.cases[0].width, cases.cases[0].height);
    let mut session = NativeAgentSession::open_boxed(AppConfig {
        width,
        height,
        backend,
        ray_traced_shadows: false,
        taa: false,
    })
    .unwrap_or_else(|e| panic!("open GPU session: {e}"));
    let status = session.call("native_render_status", json!({})).unwrap();
    assert_eq!(status["gpu"], json!(true), "GPU path did not run: {status}");

    let evidence = EVIDENCE_REL;
    let golden_dir = root.join(GOLDEN_REL);
    fs::create_dir_all(&golden_dir).unwrap();
    let mut ready = false;
    let mut hero_id = 0u64;
    let mut base_roughness = 0.42f32;

    let mut capture = |case: &VisualCase| -> Result<String, String> {
        if !ready {
            session.call("clear", json!({}))?;
            session.call(
                "native_scene_graph",
                json!({
                    "action": "spawn",
                    "name": "hero",
                    "pos": [0.0, 0.8, 0.0],
                    "scale": [1.2, 1.2, 1.2],
                    "preset": "iron_forged"
                }),
            )?;
            hero_id = session
                .unified_bridge()
                .scene
                .entities
                .values()
                .find(|e| e.name.eq_ignore_ascii_case("hero"))
                .map(|e| e.id.0)
                .ok_or("spawned hero is missing")?;
            base_roughness = material_roughness(&session, hero_id)?;
            ready = true;
            // Drop the init frame so the measured shots are not the device's first present.
            set_roughness(&mut session, hero_id, base_roughness)?;
            session.call(
                "capture_frame",
                json!({
                    "camera": case.camera,
                    "width": case.width,
                    "height": case.height,
                    "frames": 1,
                    "path": format!("{evidence}/_warmup.png")
                }),
            )?;
        }
        let delta = case
            .perturb
            .as_ref()
            .map(|p| p.roughness_delta)
            .unwrap_or(0.0);
        set_roughness(&mut session, hero_id, base_roughness + delta)?;
        let rel = format!("{evidence}/{}.png", case.id);
        session.call(
            "capture_frame",
            json!({
                "camera": case.camera,
                "width": case.width,
                "height": case.height,
                "frames": 1,
                "path": rel
            }),
        )?;
        Ok(rel)
    };

    let bless = bless_enabled();
    let profile = profile_from_env();
    if bless {
        let report = run_gate(
            &root,
            &cases,
            &gate_opts(&profile, true, &golden_dir, evidence),
            &mut capture,
        )
        .unwrap();
        assert!(report.ok, "{report:?}");
        assert!(golden_dir.join("greybox_hero.png").is_file());
        return;
    }

    // The software profile is for a CPU/WARP/lavapipe adapter that cannot hit the tight band. Its
    // roughness negative control is not asserted (the loose band may legitimately absorb it); the
    // hero frame must still be stable across passes and inside the software band.
    let strict = profile == "gpu";
    let mut checked = cases.clone();
    if !strict {
        checked.cases.retain(|c| c.expect == "pass");
    }
    let mut previous = None;
    for _ in 0..3 {
        let report = run_gate(
            &root,
            &checked,
            &gate_opts(&profile, false, &golden_dir, evidence),
            &mut capture,
        )
        .unwrap();
        assert!(report.ok, "{report:?}");
        let hero = shot(&report, "greybox_hero");
        if hero.reason.as_deref() == Some("pending_golden") {
            // Not blessed yet: the frame rendered and was captured, there is nothing to diff.
            eprintln!("visual_gate_gpu: golden pending; render path ran, no diff made");
            previous = Some(report);
            continue;
        }
        if strict {
            let rough = shot(&report, "greybox_hero_roughness");
            assert!(
                rough.passed,
                "roughness +0.3 must fail the gpu profile: {rough:?}"
            );
            assert!(!rough.failed_metrics.is_empty());
        }
        if let Some(prev) = &previous {
            assert_eq!(shot(prev, "greybox_hero").metrics, hero.metrics);
            if strict {
                let rough = shot(&report, "greybox_hero_roughness");
                assert_eq!(shot(prev, "greybox_hero_roughness").metrics, rough.metrics);
            }
        }
        previous = Some(report);
    }
}

fn gate_opts<'a>(
    profile: &'a str,
    bless: bool,
    golden_dir: &'a Path,
    evidence_rel: &'a str,
) -> RunOptions<'a> {
    RunOptions {
        profile,
        golden_dir,
        evidence_rel,
        bless,
    }
}

fn material_roughness(session: &NativeAgentSession, id: u64) -> Result<f32, String> {
    let scene = &session.unified_bridge().scene;
    let mid = scene
        .entities
        .get(&EntityId(id))
        .and_then(|e| e.material)
        .ok_or("hero has no material")?;
    scene
        .materials
        .get(&mid)
        .map(|m| m.roughness)
        .ok_or_else(|| format!("material {mid:?} missing"))
}

fn set_roughness(session: &mut NativeAgentSession, id: u64, roughness: f32) -> Result<(), String> {
    let mid = session
        .unified_bridge()
        .scene
        .entities
        .get(&EntityId(id))
        .and_then(|e| e.material)
        .ok_or("hero has no material")?;
    session
        .unified_bridge_mut()
        .scene
        .materials
        .get_mut(&mid)
        .ok_or("material missing")?
        .roughness = roughness.clamp(0.04, 1.0);
    session.sync_scene_to_gpu()
}
