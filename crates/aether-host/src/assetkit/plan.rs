//! `plan`: imports, auto fixes, and LOD generation. No writes.

use std::path::Path;

use aether_core::asset_meta::AssetRegistry;
use aether_diag::Report;
use serde::Serialize;

use crate::assetkit::gameready::{collision_path, is_lod_file};
use crate::assetkit::inspect::importable_rels;
use crate::assetkit::settings::kind_for_path;
use crate::assetkit::validate_cmd;
use crate::assetkit::{rel_json, code_for, ext_of, pretty, Output, UsageError, SCHEMA};

/// List the actions a game-ready project still needs.
pub fn run(project: &Path, rules: Option<&Path>, json: bool) -> Result<Output, UsageError> {
    if !project.is_dir() {
        return Err(UsageError::new(format!(
            "project is not a directory: {}",
            rel_json(&project)
        )));
    }
    let report = validate_cmd::validate(project, rules, None)?;
    let mut actions = Vec::new();
    for path in importable_rels(project)? {
        let sidecar = AssetRegistry::sidecar_path(&path);
        if sidecar.is_file() {
            continue;
        }
        let rel = path
            .strip_prefix(project)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let preset = match kind_for_path(&path).as_str() {
            "texture" => "texture",
            "audio" => "audio",
            "level" => "level",
            "material" => "material",
            _ => "mesh",
        };
        actions.push(Action {
            kind: "import",
            asset: rel,
            preset: Some(preset.to_string()),
            code: None,
            fix: None,
        });
    }
    for diagnostic in &report.diagnostics {
        let Some(fix) = diagnostic.fix.as_ref() else {
            continue;
        };
        if !fix.auto {
            continue;
        }
        let asset = diagnostic.asset.clone().unwrap_or_default();
        if fix.kind == "generate_lods" {
            actions.push(Action {
                kind: "lod",
                asset,
                preset: None,
                code: Some(diagnostic.code.to_string()),
                fix: Some(fix.kind.to_string()),
            });
        } else {
            actions.push(Action {
                kind: "fix",
                asset,
                preset: None,
                code: Some(diagnostic.code.to_string()),
                fix: Some(fix.kind.to_string()),
            });
        }
    }
    for path in importable_rels(project)? {
        if ext_of(&path) != "obj" || is_lod_file(&path) || collision_path(&path).is_file() {
            continue;
        }
        let rel = path
            .strip_prefix(project)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        actions.push(Action {
            kind: "collision",
            asset: rel,
            preset: None,
            code: Some("AE-GEN-0301".to_string()),
            fix: Some("build_collision".to_string()),
        });
    }
    actions.sort_by(|a, b| {
        kind_rank(a.kind)
            .cmp(&kind_rank(b.kind))
            .then(a.asset.cmp(&b.asset))
            .then(a.code.cmp(&b.code))
            .then(a.fix.cmp(&b.fix))
    });
    let doc = PlanDoc {
        schema: SCHEMA,
        command: "plan",
        ok: report.ok,
        project: rel_json(&project),
        actions,
        report: report.clone(),
    };
    let code = code_for(&report);
    let text = format!("plan {} actions ok={}\n", doc.actions.len(), doc.ok);
    Ok(Output {
        json,
        body: if json { pretty(&doc) } else { text },
        code,
    })
}

fn kind_rank(kind: &str) -> u8 {
    match kind {
        "import" => 0,
        "fix" => 1,
        "lod" => 2,
        "collision" => 3,
        _ => 4,
    }
}

#[derive(Serialize)]
struct PlanDoc {
    schema: &'static str,
    command: &'static str,
    ok: bool,
    project: String,
    actions: Vec<Action>,
    report: Report,
}

#[derive(Serialize)]
struct Action {
    kind: &'static str,
    asset: String,
    preset: Option<String>,
    code: Option<String>,
    fix: Option<String>,
}
