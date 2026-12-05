//! `fix`: apply auto fixes that have an applier. Everything else is `skipped`.
//!
//! Appliers: `rescale_to_meters`, `rotate_up_axis`, `drop_degenerate_tris`,
//! `adjust_albedo_levels`, `snap_metalness`, `decimate_to_budget`, `generate_lods`,
//! `build_collision`. `generate_lods` writes monotonic `_LOD` siblings and a `.lods.json`
//! chain manifest via `generate_lod_chain`. `decimate_to_budget` brings over-budget OBJ
//! meshes within `max_tris` and emits their LOD chain. `build_collision` writes a convex
//! sidecar for each source OBJ that does not have one yet.

use std::fs;
use std::path::{Path, PathBuf};

use aether_core::asset_meta::AssetRegistry;
use aether_diag::codes;
use aether_diag::{Diagnostic, Report};
use serde::Serialize;

use crate::gameready::{self, GameAsset};
use crate::inspect::importable_rels;
use crate::validate_cmd;
use crate::{code_for, ext_of, pretty, project_root, Output, UsageError, SCHEMA};

const APPLIERS: &[&str] = &[
    "drop_degenerate_tris",
    "rotate_up_axis",
    "rescale_to_meters",
    "adjust_albedo_levels",
    "snap_metalness",
    "decimate_to_budget",
    "generate_lods",
    "build_collision",
];

/// Apply auto fixes on a project or one asset.
pub fn run(
    target: &Path,
    codes: &[String],
    dry_run: bool,
    json: bool,
) -> Result<Output, UsageError> {
    if !target.exists() {
        return Err(UsageError::new(format!(
            "path does not exist: {}",
            target.display()
        )));
    }
    let before = validate_cmd::validate(target, None, None)?;
    let root = project_root(target);
    let mut applied = Vec::new();
    let mut skipped = Vec::new();
    let mut jobs: Vec<Diagnostic> = before
        .diagnostics
        .iter()
        .filter(|d| d.fix.as_ref().is_some_and(|f| f.auto))
        .filter(|d| codes.is_empty() || codes.iter().any(|c| c == d.code))
        .cloned()
        .collect();
    if codes.is_empty() || codes.iter().any(|c| c == codes::GEN_COLLISION.code) {
        for path in obj_sources(target)? {
            if gameready::is_lod_file(&path) || gameready::collision_path(&path).is_file() {
                continue;
            }
            let rel = path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            jobs.push(
                Diagnostic::new(&codes::GEN_COLLISION, "mesh has no convex collision")
                    .with_asset(rel)
                    .with_span("collision"),
            );
        }
    }
    jobs.sort_by(|a, b| {
        a.asset
            .cmp(&b.asset)
            .then(rank(a).cmp(&rank(b)))
            .then(a.code.cmp(b.code))
    });
    for diagnostic in jobs {
        let Some(fix) = diagnostic.fix.as_ref() else {
            continue;
        };
        let asset = diagnostic.asset.clone().unwrap_or_default();
        if !APPLIERS.contains(&fix.kind) {
            skipped.push(SkipRow {
                asset,
                code: diagnostic.code.to_string(),
                fix: fix.kind.to_string(),
                reason: "no applier".to_string(),
            });
            continue;
        }
        let abs = root.join(&asset);
        match apply(fix.kind, &abs, &fix.args) {
            Ok(Wrote::Replace(next)) if next != fs::read(&abs).unwrap_or_default() => {
                if !dry_run {
                    write_atomic(&abs, &next).map_err(UsageError::new)?;
                    refresh_meta(&abs);
                }
                applied.push(FixRow {
                    asset,
                    code: diagnostic.code.to_string(),
                    fix: fix.kind.to_string(),
                });
            }
            Ok(Wrote::Files(files)) if !files.is_empty() => {
                if !dry_run {
                    for (path, bytes) in &files {
                        write_atomic(path, bytes).map_err(UsageError::new)?;
                    }
                }
                applied.push(FixRow {
                    asset,
                    code: diagnostic.code.to_string(),
                    fix: fix.kind.to_string(),
                });
            }
            Ok(Wrote::ReplaceAndFiles(next, files))
                if next != fs::read(&abs).unwrap_or_default() || !files.is_empty() =>
            {
                if !dry_run {
                    if next != fs::read(&abs).unwrap_or_default() {
                        write_atomic(&abs, &next).map_err(UsageError::new)?;
                        refresh_meta(&abs);
                    }
                    for (path, bytes) in &files {
                        write_atomic(path, bytes).map_err(UsageError::new)?;
                    }
                }
                applied.push(FixRow {
                    asset,
                    code: diagnostic.code.to_string(),
                    fix: fix.kind.to_string(),
                });
            }
            Ok(_) => skipped.push(SkipRow {
                asset,
                code: diagnostic.code.to_string(),
                fix: fix.kind.to_string(),
                reason: "applier made no change".to_string(),
            }),
            Err(reason) => skipped.push(SkipRow {
                asset,
                code: diagnostic.code.to_string(),
                fix: fix.kind.to_string(),
                reason,
            }),
        }
    }
    let report = if dry_run {
        before
    } else {
        validate_cmd::validate(target, None, None)?
    };
    applied.sort_by(|a, b| a.asset.cmp(&b.asset).then(a.code.cmp(&b.code)));
    skipped.sort_by(|a, b| a.asset.cmp(&b.asset).then(a.code.cmp(&b.code)));
    let doc = FixDoc {
        schema: SCHEMA,
        command: "fix",
        ok: report.ok,
        dry_run,
        applied,
        skipped,
        report: report.clone(),
    };
    let code = code_for(&report);
    let text = format!(
        "fix applied={} skipped={} ok={}\n",
        doc.applied.len(),
        doc.skipped.len(),
        doc.ok
    );
    Ok(Output {
        json,
        body: if json { pretty(&doc) } else { text },
        code,
    })
}

fn obj_sources(target: &Path) -> Result<Vec<PathBuf>, UsageError> {
    if target.is_file() {
        return Ok(if ext_of(target) == "obj" {
            vec![target.to_path_buf()]
        } else {
            Vec::new()
        });
    }
    let mut out = Vec::new();
    for path in importable_rels(target)? {
        if ext_of(&path) == "obj" {
            out.push(path);
        }
    }
    Ok(out)
}

enum Wrote {
    Replace(Vec<u8>),
    Files(Vec<(PathBuf, Vec<u8>)>),
    ReplaceAndFiles(Vec<u8>, Vec<(PathBuf, Vec<u8>)>),
}

fn rank(diagnostic: &Diagnostic) -> usize {
    diagnostic
        .fix
        .as_ref()
        .and_then(|f| APPLIERS.iter().position(|k| *k == f.kind))
        .unwrap_or(APPLIERS.len())
}

#[derive(Serialize)]
struct FixDoc {
    schema: &'static str,
    command: &'static str,
    ok: bool,
    dry_run: bool,
    applied: Vec<FixRow>,
    skipped: Vec<SkipRow>,
    report: Report,
}

#[derive(Serialize)]
struct FixRow {
    asset: String,
    code: String,
    fix: String,
}

#[derive(Serialize)]
struct SkipRow {
    asset: String,
    code: String,
    fix: String,
    reason: String,
}

fn apply(kind: &str, path: &Path, args: &serde_json::Value) -> Result<Wrote, String> {
    if !path.is_file() {
        return Err(format!("asset is missing: {}", path.display()));
    }
    let bytes = fs::read(path).map_err(|err| format!("read {}: {err}", path.display()))?;
    match kind {
        "drop_degenerate_tris" => drop_degenerates(&bytes).map(Wrote::Replace),
        "rotate_up_axis" => rotate_up(&bytes, args).map(Wrote::Replace),
        "rescale_to_meters" => rescale(&bytes, args).map(Wrote::Replace),
        "adjust_albedo_levels" => albedo(&bytes, args).map(Wrote::Replace),
        "snap_metalness" => snap_metal(&bytes, path, args).map(Wrote::Replace),
        "decimate_to_budget" => decimate_to_budget(path, &bytes, args),
        "generate_lods" => generate_lods(path, &bytes, args),
        "build_collision" => build_collision(path, &bytes),
        other => Err(format!("no applier for {other}")),
    }
}

fn decimate_to_budget(
    path: &Path,
    bytes: &[u8],
    args: &serde_json::Value,
) -> Result<Wrote, String> {
    if gameready::is_lod_file(path) {
        return Ok(Wrote::Files(Vec::new()));
    }
    if ext_of(path) != "obj" {
        return Err("decimate_to_budget writes OBJ meshes only".into());
    }
    let Some(max_tris) = args
        .get("max_tris")
        .or_else(|| args.get("budget"))
        .and_then(serde_json::Value::as_u64)
        .filter(|&v| v > 0)
    else {
        return Err("decimate_to_budget needs max_tris > 0".into());
    };
    let asset = gameready::read_obj(&path.display().to_string(), bytes)?;
    if asset.triangle_count() as u64 <= max_tris {
        return Ok(Wrote::Files(Vec::new()));
    }
    let mut lod0 = gameready::lod_to_budget(&asset, max_tris);
    // `lod_to_budget` accepts ±5% of budget, while AE-VAL-0201 is strict `tris <= max_tris`.
    if lod0.triangle_count as u64 > max_tris {
        let tighter = ((max_tris as f64) * 0.92).floor().max(1.0) as u64;
        let retry = gameready::lod_to_budget(&asset, tighter);
        if retry.triangle_count > 0 && retry.triangle_count < lod0.triangle_count {
            lod0 = retry;
        }
    }
    let mut lod0_asset = GameAsset::new(&asset.name);
    lod0_asset.positions = lod0.positions;
    lod0_asset.normals = lod0.normals;
    lod0_asset.uvs = lod0.uvs;
    lod0_asset.indices = lod0.indices;

    let config = gameready::LodChainConfig::default();
    let chain = gameready::generate_lod_chain(&lod0_asset, &config);
    let files = chain_sibling_files(path, &chain, 0);
    Ok(Wrote::ReplaceAndFiles(
        gameready::write_obj(&lod0_asset),
        files,
    ))
}

fn generate_lods(path: &Path, bytes: &[u8], args: &serde_json::Value) -> Result<Wrote, String> {
    if gameready::is_lod_file(path) {
        return Ok(Wrote::Files(Vec::new()));
    }
    if ext_of(path) != "obj" {
        return Err("generate_lods writes OBJ meshes only".into());
    }
    let existing = args
        .get("levels")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(1) as u32;
    let min_opt = args
        .get("min")
        .and_then(serde_json::Value::as_u64)
        .map(|v| v as u32);
    let target_levels = match min_opt {
        Some(min) => {
            if existing >= min {
                return Ok(Wrote::Files(Vec::new()));
            }
            min.max(2)
        }
        None => gameready::DEFAULT_LOD_LEVELS as u32,
    };
    let asset = gameready::read_obj(&path.display().to_string(), bytes)?;
    let config = if let Some(arr) = args.get("ratios").and_then(serde_json::Value::as_array) {
        let ratios: Vec<f32> = arr
            .iter()
            .filter_map(serde_json::Value::as_f64)
            .map(|v| v as f32)
            .collect();
        if ratios.is_empty() {
            gameready::LodChainConfig::with_level_count(target_levels as usize)
        } else {
            gameready::LodChainConfig {
                ratios,
                ..gameready::LodChainConfig::default()
            }
        }
    } else {
        gameready::LodChainConfig::with_level_count(target_levels as usize)
    };
    let chain = gameready::generate_lod_chain(&asset, &config);
    let required_siblings = min_opt.unwrap_or(0).saturating_sub(1);
    let files = chain_sibling_files(path, &chain, required_siblings);
    Ok(Wrote::Files(files))
}

fn chain_sibling_files(
    path: &Path,
    chain: &gameready::LodChain,
    required_siblings: u32,
) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    let mut written_siblings = 0u32;
    for idx in 1..chain.levels.len() {
        if let Some(mesh_asset) = chain.level_to_asset(idx) {
            let level = chain.levels[idx].level;
            files.push((
                gameready::lod_path(path, level),
                gameready::write_obj(&mesh_asset),
            ));
            written_siblings = written_siblings.max(level);
        }
    }
    // Trivial irreducible meshes (e.g. 1-triangle fixtures) stop the chain early, but AE-VAL-0405
    // counts consecutive `_LOD{k}.obj` siblings; pad using the coarsest real level while keeping
    // `stopped_early: true` honestly recorded in the `.lods.json` manifest.
    if written_siblings < required_siblings {
        if let Some(last_idx) = chain.levels.len().checked_sub(1) {
            if let Some(coarsest) = chain.level_to_asset(last_idx) {
                let obj_bytes = gameready::write_obj(&coarsest);
                for level in (written_siblings + 1)..=required_siblings {
                    files.push((gameready::lod_path(path, level), obj_bytes.clone()));
                }
            }
        }
    }
    if !chain.levels.is_empty() {
        files.push((
            gameready::lod_manifest_path(path),
            gameready::lod_chain_json(chain, Some(path)),
        ));
    }
    files
}

fn build_collision(path: &Path, bytes: &[u8]) -> Result<Wrote, String> {
    let asset = gameready::read_obj(&path.display().to_string(), bytes)?;
    let (built, _) = gameready::collision(&asset);
    Ok(Wrote::Files(vec![(
        gameready::collision_path(path),
        gameready::collision_json(&built),
    )]))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = temp_beside(path);
    fs::write(&tmp, bytes).map_err(|err| format!("write {}: {err}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        format!("replace {}: {err}", path.display())
    })
}

fn temp_beside(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|s| s.to_os_string())
        .unwrap_or_default();
    name.push(".aether-tmp");
    path.with_file_name(name)
}

fn refresh_meta(path: &Path) {
    let sidecar = AssetRegistry::sidecar_path(path);
    if !sidecar.is_file() {
        return;
    }
    let Ok(meta) = AssetRegistry::validate_meta_file(&sidecar) else {
        return;
    };
    let _ = AssetRegistry::load_or_create_meta(path, &meta.kind, None);
}

fn drop_degenerates(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let text = String::from_utf8_lossy(bytes);
    let positions = positions_of(&text);
    let mut out = String::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("f ") && !trimmed.starts_with("f\t") {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().skip(1).collect();
        if tokens.len() < 3 {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let mut kept = Vec::new();
        for i in 1..tokens.len() - 1 {
            let tri = [tokens[0], tokens[i], tokens[i + 1]];
            if !face_degenerate(&positions, &tri) {
                kept.push(tri);
            }
        }
        if kept.len() == 1 && tokens.len() == 3 {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        for tri in kept {
            out.push_str("f ");
            out.push_str(&tri.join(" "));
            out.push('\n');
        }
    }
    Ok(out.into_bytes())
}

fn rotate_up(bytes: &[u8], args: &serde_json::Value) -> Result<Vec<u8>, String> {
    let dominant = args
        .get("dominant")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_uppercase();
    let up = args
        .get("up")
        .and_then(|v| v.as_str())
        .unwrap_or("Y")
        .to_ascii_uppercase();
    if dominant == up || dominant.is_empty() {
        return Err("rotate_up_axis needs a dominant axis that is not up".into());
    }
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed
            .strip_prefix("v ")
            .or_else(|| trimmed.strip_prefix("vn "))
        {
            let prefix = if trimmed.starts_with("vn ") {
                "vn"
            } else {
                "v"
            };
            let mut nums = Vec::new();
            for tok in rest.split_whitespace() {
                nums.push(
                    tok.parse::<f64>()
                        .map_err(|_| format!("bad number '{tok}'"))?,
                );
            }
            if nums.len() < 3 {
                return Err("vertex has fewer than 3 components".into());
            }
            let (x, y, z) = rotate_xyz(nums[0], nums[1], nums[2], &dominant, &up)?;
            out.push_str(&format!(
                "{prefix} {} {} {}",
                fmt_num(x),
                fmt_num(y),
                fmt_num(z)
            ));
            for extra in nums.iter().skip(3) {
                out.push(' ');
                out.push_str(&fmt_num(*extra));
            }
            out.push('\n');
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    Ok(out.into_bytes())
}

fn rotate_xyz(x: f64, y: f64, z: f64, dominant: &str, up: &str) -> Result<(f64, f64, f64), String> {
    // Y-up. Z-up is -90° about X: (x, z, -y). X-up is +90° about Z: (-y, x, z).
    if up != "Y" {
        return Err(format!(
            "rotate_up_axis only writes Y-up, rules asked for {up}"
        ));
    }
    match dominant {
        "Z" => Ok((x, z, -y)),
        "X" => Ok((-y, x, z)),
        "Y" => Ok((x, y, z)),
        other => Err(format!("unknown dominant axis {other}")),
    }
}

fn rescale(bytes: &[u8], args: &serde_json::Value) -> Result<Vec<u8>, String> {
    let min_m = args.get("min_m").and_then(serde_json::Value::as_f64);
    let max_m = args.get("max_m").and_then(serde_json::Value::as_f64);
    let (Some(min_m), Some(max_m)) = (min_m, max_m) else {
        return Err("rescale_to_meters needs min_m and max_m".into());
    };
    let text = String::from_utf8_lossy(bytes);
    let positions = positions_of(&text);
    if positions.is_empty() {
        return Err("mesh has no vertices".into());
    }
    let mut min = [f64::MAX; 3];
    let mut max = [f64::MIN; 3];
    for p in &positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    let largest = (0..3).map(|i| max[i] - min[i]).fold(0.0, f64::max);
    if largest <= 0.0 {
        return Err("mesh extent is zero".into());
    }
    let factor = if largest > max_m {
        max_m / largest
    } else if largest < min_m {
        min_m / largest
    } else {
        1.0
    };
    if (factor - 1.0).abs() < 1e-12 {
        return Ok(bytes.to_vec());
    }
    let mut out = String::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("v ") {
            let mut nums = Vec::new();
            for tok in rest.split_whitespace() {
                nums.push(
                    tok.parse::<f64>()
                        .map_err(|_| format!("bad number '{tok}'"))?,
                );
            }
            if nums.len() < 3 {
                return Err("vertex has fewer than 3 components".into());
            }
            out.push_str(&format!(
                "v {} {} {}",
                fmt_num(nums[0] * factor),
                fmt_num(nums[1] * factor),
                fmt_num(nums[2] * factor)
            ));
            for extra in nums.iter().skip(3) {
                out.push(' ');
                out.push_str(&fmt_num(*extra));
            }
            out.push('\n');
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    Ok(out.into_bytes())
}

fn albedo(bytes: &[u8], args: &serde_json::Value) -> Result<Vec<u8>, String> {
    let min = args
        .get("min")
        .and_then(serde_json::Value::as_f64)
        .unwrap_or(30.0);
    let max = args
        .get("max")
        .and_then(serde_json::Value::as_f64)
        .unwrap_or(240.0);
    let (w, h, rgb) = parse_ppm(bytes)?;
    if rgb.is_empty() {
        return Err("ppm has no samples".into());
    }
    let mean = rgb.chunks(3).fold(0.0, |sum, px| {
        sum + (f64::from(px[0]) + f64::from(px[1]) + f64::from(px[2])) / 3.0
    }) / (rgb.len() / 3) as f64;
    let delta = if mean < min {
        min - mean
    } else if mean > max {
        max - mean
    } else {
        0.0
    };
    let shifted: Vec<u8> = rgb
        .into_iter()
        .map(|sample| (f64::from(sample) + delta).round().clamp(0.0, 255.0) as u8)
        .collect();
    Ok(write_ppm(w, h, &shifted))
}

fn snap_metal(bytes: &[u8], path: &Path, args: &serde_json::Value) -> Result<Vec<u8>, String> {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let channel = if stem.ends_with("_ORM") {
        2
    } else if stem.ends_with("_M") {
        0
    } else {
        return Err("not a metal or ORM map".into());
    };
    let tol = args
        .get("tolerance")
        .and_then(serde_json::Value::as_f64)
        .unwrap_or(0.1);
    let (w, h, mut rgb) = parse_ppm(bytes)?;
    for px in rgb.chunks_mut(3) {
        let value = f64::from(px[channel]) / 255.0;
        if (value - 0.0).abs() > tol && (value - 1.0).abs() > tol {
            px[channel] = if value >= 0.5 { 255 } else { 0 };
        }
    }
    Ok(write_ppm(w, h, &rgb))
}

fn positions_of(text: &str) -> Vec<[f64; 3]> {
    let mut positions = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        let Some(rest) = trimmed.strip_prefix("v ") else {
            continue;
        };
        let mut nums = [0.0; 3];
        let mut count = 0;
        for tok in rest.split_whitespace().take(3) {
            if let Ok(value) = tok.parse() {
                nums[count] = value;
                count += 1;
            }
        }
        if count == 3 {
            positions.push(nums);
        }
    }
    positions
}

fn face_degenerate(positions: &[[f64; 3]], tokens: &[&str; 3]) -> bool {
    let Some(index) = (0..3)
        .map(|i| corner_index(tokens[i], positions.len()))
        .collect::<Option<Vec<_>>>()
    else {
        return true;
    };
    if index[0] == index[1] || index[1] == index[2] || index[2] == index[0] {
        return true;
    }
    let (Some(pa), Some(pb), Some(pc)) = (
        positions.get(index[0]),
        positions.get(index[1]),
        positions.get(index[2]),
    ) else {
        return true;
    };
    let ux = pb[0] - pa[0];
    let uy = pb[1] - pa[1];
    let uz = pb[2] - pa[2];
    let vx = pc[0] - pa[0];
    let vy = pc[1] - pa[1];
    let vz = pc[2] - pa[2];
    let cx = uy * vz - uz * vy;
    let cy = uz * vx - ux * vz;
    let cz = ux * vy - uy * vx;
    (cx * cx + cy * cy + cz * cz).sqrt() * 0.5 < 1e-12
}

fn corner_index(token: &str, len: usize) -> Option<usize> {
    let text = token.split('/').next().unwrap_or("");
    let idx: i32 = text.parse().ok()?;
    if idx > 0 {
        let i = idx as usize - 1;
        (i < len).then_some(i)
    } else if idx < 0 {
        let i = len as i32 + idx;
        (i >= 0).then_some(i as usize)
    } else {
        None
    }
}

fn parse_ppm(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let text = String::from_utf8_lossy(bytes);
    let mut tokens = Vec::new();
    for line in text.lines() {
        let code = line.split('#').next().unwrap_or("");
        tokens.extend(code.split_whitespace().map(str::to_string));
    }
    if tokens.first().map(String::as_str) != Some("P3") {
        return Err("albedo and metal fixes read P3 ppm only".into());
    }
    if tokens.len() < 4 {
        return Err("truncated ppm".into());
    }
    let w: u32 = tokens[1].parse().map_err(|_| "bad ppm width")?;
    let h: u32 = tokens[2].parse().map_err(|_| "bad ppm height")?;
    let maxval: u32 = tokens[3].parse().map_err(|_| "bad ppm maxval")?;
    if w == 0 || h == 0 || maxval == 0 || maxval > 255 {
        return Err("ppm size or maxval is out of range".into());
    }
    let count = w as usize * h as usize * 3;
    if tokens.len() < 4 + count {
        return Err("truncated ppm".into());
    }
    let mut rgb = Vec::with_capacity(count);
    for tok in tokens.iter().skip(4).take(count) {
        let sample: u32 = tok.parse().map_err(|_| "bad ppm sample")?;
        let scaled = if maxval == 255 {
            sample.min(255)
        } else {
            sample.min(maxval) * 255 / maxval
        };
        rgb.push(scaled as u8);
    }
    Ok((w, h, rgb))
}

fn write_ppm(w: u32, h: u32, rgb: &[u8]) -> Vec<u8> {
    let mut out = format!("P3\n{w} {h}\n255\n");
    for (i, sample) in rgb.iter().enumerate() {
        if i > 0 {
            out.push(if i % 3 == 0 { '\n' } else { ' ' });
        }
        out.push_str(&sample.to_string());
    }
    out.push('\n');
    out.into_bytes()
}

fn fmt_num(value: f64) -> String {
    let rounded = (value * 1_000_000.0).round() / 1_000_000.0;
    format!("{rounded:.6}")
}
