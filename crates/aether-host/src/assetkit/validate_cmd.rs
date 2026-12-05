//! `validate`: [`aether_validate::validate_project`], plus host triangle counts for glTF.
//!
//! `load_assets` does not measure glTF. This command fills [`ProjectAsset::triangles`]
//! and evaluates those assets, then merges the findings into the library report.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use aether_diag::Report;
use aether_validate::{
    evaluate, load_rules, validate_project, AssetKind, ProjectAsset, ValidateOptions,
};
use serde::Serialize;

use crate::assetkit::inspect::{fill_gltf_triangles, gltf_rels};
use crate::assetkit::{rel_json, code_for, pretty, project_root, Output, UsageError, SCHEMA};

/// Validate a project directory or one asset.
pub fn run(
    project: &Path,
    rules: Option<&Path>,
    changed_since: Option<&str>,
    json: bool,
) -> Result<Output, UsageError> {
    let report = validate(project, rules, changed_since)?;
    let doc = ValidateDoc {
        schema: SCHEMA,
        command: "validate",
        ok: report.ok,
        project: rel_json(&project),
        report: report.clone(),
    };
    let code = code_for(&report);
    let text = format!("{report}");
    Ok(Output {
        json,
        body: if json { pretty(&doc) } else { text },
        code,
    })
}

#[derive(Serialize)]
struct ValidateDoc {
    schema: &'static str,
    command: &'static str,
    ok: bool,
    project: String,
    report: Report,
}

pub(crate) fn validate(
    project: &Path,
    rules: Option<&Path>,
    changed_since: Option<&str>,
) -> Result<Report, UsageError> {
    if !project.exists() {
        return Err(UsageError::new(format!(
            "path does not exist: {}",
            rel_json(&project)
        )));
    }
    let opts = ValidateOptions {
        project: project.to_path_buf(),
        rules: rules.map(Path::to_path_buf),
        changed_since: changed_since.map(str::to_string),
    };
    if project.is_file() && is_gltf(project) {
        return validate_one_gltf(project, rules, changed_since);
    }
    let base = validate_project(&opts).map_err(|err| UsageError::new(err.message))?;
    if project.is_file() {
        return Ok(base);
    }
    let mut rels = gltf_rels(project)?;
    if let Some(rev) = changed_since {
        let changed = changed_paths(project, rev)?;
        rels.retain(|rel| changed.contains(rel));
    }
    if rels.is_empty() {
        return Ok(base);
    }
    let ruleset = load_rules(project, rules).map_err(|err| UsageError::new(err.message))?;
    let mut assets = Vec::new();
    for rel in &rels {
        let abs = project.join(rel);
        let mut asset = ProjectAsset::new(rel, AssetKind::Mesh);
        fill_gltf_triangles(&mut asset, &abs);
        assets.push(asset);
    }
    let extra = evaluate(&ruleset, &assets);
    Ok(merge(base, extra))
}

fn validate_one_gltf(
    path: &Path,
    rules: Option<&Path>,
    changed_since: Option<&str>,
) -> Result<Report, UsageError> {
    let root = project_root(path);
    let rel = path
        .strip_prefix(&root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
    if let Some(rev) = changed_since {
        let changed = changed_paths(&root, rev)?;
        if !changed.contains(&rel) {
            return Ok(Report::empty());
        }
    }
    let ruleset = load_rules(&root, rules).map_err(|err| UsageError::new(err.message))?;
    let mut asset = ProjectAsset::new(&rel, AssetKind::Mesh);
    fill_gltf_triangles(&mut asset, path);
    Ok(evaluate(&ruleset, &[asset]))
}

fn merge(base: Report, extra: Report) -> Report {
    let mut diagnostics = base.diagnostics;
    diagnostics.extend(extra.diagnostics);
    diagnostics.sort_by(|a, b| {
        a.asset
            .cmp(&b.asset)
            .then(a.code.cmp(b.code))
            .then(a.span.cmp(&b.span))
            .then(a.message.cmp(&b.message))
    });
    Report::from_diagnostics(diagnostics)
}

fn is_gltf(path: &Path) -> bool {
    matches!(crate::assetkit::ext_of(path).as_str(), "gltf" | "glb")
}

/// shortcut: same git set as `aether_validate`, which keeps the helper private.
fn changed_paths(root: &Path, rev: &str) -> Result<BTreeSet<String>, UsageError> {
    if rev.is_empty() || rev.starts_with('-') || rev.chars().any(|c| c.is_whitespace() || c == '\0')
    {
        return Err(UsageError::new(format!("bad git rev {rev}")));
    }
    let mut paths = git_names(root, &["diff", "--name-only", "--relative", rev])?;
    paths.extend(git_names(
        root,
        &["ls-files", "--others", "--exclude-standard"],
    )?);
    Ok(paths)
}

fn git_names(root: &Path, args: &[&str]) -> Result<BTreeSet<String>, UsageError> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|err| UsageError::new(format!("git failed: {err}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let line = stderr.lines().next().unwrap_or("git failed");
        return Err(UsageError::new(format!("changed-since: {line}")));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut set = BTreeSet::new();
    for line in text.lines() {
        let path = line.trim().replace('\\', "/");
        if !path.is_empty() {
            set.insert(path);
        }
    }
    Ok(set)
}
