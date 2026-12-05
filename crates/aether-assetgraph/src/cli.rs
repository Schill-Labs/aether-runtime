use std::path::PathBuf;

use aether_core::asset_meta::AssetId;
use aether_diag::codes;
use aether_diag::{Diagnostic, Report};
use serde::Serialize;

use crate::graph::{self, Graph};
use crate::migrate::{self, MigrateReport};
use crate::relocate::{self, ApplyOptions, MovePlan};

/// Same codes as `aether-asset`: 0 ok, 1 error diagnostics, 2 usage or IO.
pub const EXIT_OK: i32 = 0;
pub const EXIT_ERRORS: i32 = 1;
pub const EXIT_USAGE: i32 = 2;

pub const SCHEMA: &str = "aether.assetgraph.v1";

pub struct RunOutput {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

pub fn cli() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let output = run(&args);
    if !output.stdout.is_empty() {
        print!("{}", output.stdout);
    }
    if !output.stderr.is_empty() {
        eprint!("{}", output.stderr);
    }
    output.code
}

pub fn run(args: &[String]) -> RunOutput {
    match dispatch(args) {
        Ok(output) => output,
        Err(message) => usage(args, message),
    }
}

fn dispatch(args: &[String]) -> Result<RunOutput, String> {
    if args.is_empty() || args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Ok(text(HELP, EXIT_OK));
    }
    let mut json = false;
    let mut dry_run = false;
    let mut positionals = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--json" => json = true,
            "--dry-run" => dry_run = true,
            other if other.starts_with('-') => {
                return Err(format!("unknown flag {other}"));
            }
            other => positionals.push(other.to_string()),
        }
    }
    let Some((command, rest)) = positionals.split_first() else {
        return Err("missing command".to_string());
    };
    match command.as_str() {
        "graph" | "missing" | "orphans" | "migrate-guids" => {
            let project = one_path(command, rest)?;
            let graph = graph::load(&project)?;
            Ok(match command.as_str() {
                "graph" => emit(json, "graph", &graph_doc(&graph), graph.report()),
                "missing" => {
                    let report = report_with(&graph, codes::REF_MISSING.code);
                    emit(
                        json,
                        "missing",
                        &list_doc("missing", &missing_rows(&graph), &report),
                        &report,
                    )
                }
                "orphans" => {
                    let report = report_with(&graph, codes::REF_ORPHAN.code);
                    emit(
                        json,
                        "orphans",
                        &list_doc("orphans", &orphan_rows(&graph), &report),
                        &report,
                    )
                }
                _ => {
                    let migrated = migrate::migrate_guids(&project)?;
                    emit(
                        json,
                        "migrate-guids",
                        &migrate_doc(&migrated),
                        &migrated.report,
                    )
                }
            })
        }
        "who-uses" => {
            if rest.len() != 2 {
                return Err("usage: aether-assetgraph who-uses <project> <id-or-path>".to_string());
            }
            let graph = graph::load(PathBuf::from(&rest[0]).as_path())?;
            who_uses(&graph, &rest[1], json)
        }
        "move" => {
            if rest.len() != 3 {
                return Err(
                    "usage: aether-assetgraph move <project> <src> <dst> [--dry-run]".to_string(),
                );
            }
            let plan = relocate::apply_move(
                PathBuf::from(&rest[0]).as_path(),
                PathBuf::from(&rest[1]).as_path(),
                PathBuf::from(&rest[2]).as_path(),
                &ApplyOptions {
                    dry_run,
                    fail_before_step: None,
                },
            )?;
            let report = Report::empty();
            Ok(emit(json, "move", &move_doc(&plan, &report), &report))
        }
        other => Err(format!("unknown command {other}")),
    }
}

fn who_uses(graph: &Graph, token: &str, json: bool) -> Result<RunOutput, String> {
    let Some(id) = graph.lookup(token) else {
        let diagnostic = Diagnostic::new(
            &codes::REF_UNKNOWN,
            format!("asset '{token}' is not in the graph"),
        )
        .with_asset(token);
        let report = crate::graph::report::finish(vec![diagnostic]);
        let doc = WhoDoc {
            schema: SCHEMA,
            command: "who-uses",
            ok: report.ok,
            query: token.to_string(),
            asset_id: None,
            path: None,
            dependents: Vec::new(),
            report: report.clone(),
        };
        return Ok(emit(json, "who-uses", &doc, &report));
    };
    let record = graph.get(&id);
    let dependents = graph
        .dependents(&id)
        .into_iter()
        .filter_map(|dep| {
            let asset = graph.get(&dep)?;
            Some(IdPath {
                id: dep.to_string(),
                path: asset.path.clone(),
            })
        })
        .collect();
    let report = Report::empty();
    let doc = WhoDoc {
        schema: SCHEMA,
        command: "who-uses",
        ok: true,
        query: token.to_string(),
        asset_id: Some(id.to_string()),
        path: record.map(|asset| asset.path.clone()),
        dependents,
        report: report.clone(),
    };
    Ok(emit(json, "who-uses", &doc, &report))
}

fn one_path(command: &str, rest: &[String]) -> Result<PathBuf, String> {
    if rest.len() != 1 {
        return Err(format!("usage: aether-assetgraph {command} <project>"));
    }
    Ok(PathBuf::from(&rest[0]))
}

fn report_with(graph: &Graph, code: &str) -> Report {
    crate::graph::report::finish(
        graph
            .report()
            .diagnostics
            .iter()
            .filter(|diag| diag.code == code)
            .cloned()
            .collect(),
    )
}

fn emit(json: bool, _command: &str, doc: &impl Serialize, report: &Report) -> RunOutput {
    let code = if report.ok { EXIT_OK } else { EXIT_ERRORS };
    if json {
        RunOutput {
            code,
            stdout: pretty(doc),
            stderr: String::new(),
        }
    } else {
        RunOutput {
            code,
            stdout: human(doc),
            stderr: report
                .diagnostics
                .iter()
                .map(|diag| format!("{diag}\n"))
                .collect(),
        }
    }
}

fn usage(args: &[String], message: String) -> RunOutput {
    let json = args.iter().any(|arg| arg == "--json");
    let command = args
        .iter()
        .find(|arg| !arg.starts_with('-'))
        .map(|s| s.as_str())
        .unwrap_or("usage");
    if json {
        let doc = ErrorDoc {
            schema: SCHEMA,
            command,
            ok: false,
            error: message,
            report: Report::empty(),
        };
        RunOutput {
            code: EXIT_USAGE,
            stdout: pretty(&doc),
            stderr: String::new(),
        }
    } else {
        RunOutput {
            code: EXIT_USAGE,
            stdout: String::new(),
            stderr: format!("{message}\n{HELP}"),
        }
    }
}

fn text(body: &str, code: i32) -> RunOutput {
    RunOutput {
        code,
        stdout: body.to_string(),
        stderr: String::new(),
    }
}

fn pretty(value: &impl Serialize) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_string());
    text.push('\n');
    text
}

fn human(doc: &impl Serialize) -> String {
    serde_json::to_string(doc)
        .map(|text| format!("{text}\n"))
        .unwrap_or_else(|_| "{}\n".to_string())
}

fn graph_doc(graph: &Graph) -> GraphDoc {
    GraphDoc {
        schema: SCHEMA,
        command: "graph",
        ok: graph.report().ok,
        assets: graph
            .assets()
            .iter()
            .map(|asset| AssetOut {
                id: asset.id.to_string(),
                path: asset.path.clone(),
                kind: asset.kind.clone(),
                sources: asset.sources.clone(),
                content_id: asset.content_id.clone(),
            })
            .collect(),
        edges: graph
            .edges()
            .iter()
            .map(|edge| EdgeOut {
                from: edge.from.to_string(),
                to: edge.to.to_string(),
                kind: edge.kind.clone(),
                via: edge.via.clone(),
            })
            .collect(),
        cycles: graph
            .cycles()
            .iter()
            .map(|cycle| cycle.iter().map(AssetId::to_string).collect())
            .collect(),
        missing: missing_rows(graph),
        orphans: orphan_rows(graph),
        report: graph.report().clone(),
    }
}

fn missing_rows(graph: &Graph) -> Vec<MissingOut> {
    graph
        .missing()
        .iter()
        .map(|item| MissingOut {
            from: item.from_path.clone(),
            path: item.ref_path.clone(),
            kind: item.kind.clone(),
        })
        .collect()
}

fn orphan_rows(graph: &Graph) -> Vec<IdPath> {
    graph
        .orphans()
        .iter()
        .filter_map(|id| {
            let asset = graph.get(id)?;
            Some(IdPath {
                id: id.to_string(),
                path: asset.path.clone(),
            })
        })
        .collect()
}

fn list_doc(command: &'static str, rows: &[impl Serialize], report: &Report) -> ListDoc {
    ListDoc {
        schema: SCHEMA,
        command,
        ok: report.ok,
        rows: serde_json::to_value(rows).unwrap_or(serde_json::Value::Null),
        report: report.clone(),
    }
}

fn migrate_doc(report: &MigrateReport) -> MigrateDoc {
    MigrateDoc {
        schema: SCHEMA,
        command: "migrate-guids",
        ok: report.report.ok,
        updated: report.updated.clone(),
        unresolved: report.unresolved.clone(),
        report: report.report.clone(),
    }
}

fn move_doc(plan: &MovePlan, report: &Report) -> MoveDoc {
    MoveDoc {
        schema: SCHEMA,
        command: "move",
        ok: true,
        dry_run: plan.dry_run,
        src: plan.src.clone(),
        dst: plan.dst.clone(),
        edits: plan.edits.clone(),
        report: report.clone(),
    }
}

#[derive(Serialize)]
struct GraphDoc {
    schema: &'static str,
    command: &'static str,
    ok: bool,
    assets: Vec<AssetOut>,
    edges: Vec<EdgeOut>,
    cycles: Vec<Vec<String>>,
    missing: Vec<MissingOut>,
    orphans: Vec<IdPath>,
    report: Report,
}

#[derive(Serialize)]
struct AssetOut {
    id: String,
    path: String,
    kind: String,
    sources: Vec<String>,
    content_id: Option<String>,
}

#[derive(Serialize)]
struct EdgeOut {
    from: String,
    to: String,
    kind: String,
    via: String,
}

#[derive(Serialize)]
struct MissingOut {
    from: String,
    path: String,
    kind: String,
}

#[derive(Serialize)]
struct IdPath {
    id: String,
    path: String,
}

#[derive(Serialize)]
struct ListDoc {
    schema: &'static str,
    command: &'static str,
    ok: bool,
    rows: serde_json::Value,
    report: Report,
}

#[derive(Serialize)]
struct WhoDoc {
    schema: &'static str,
    command: &'static str,
    ok: bool,
    query: String,
    asset_id: Option<String>,
    path: Option<String>,
    dependents: Vec<IdPath>,
    report: Report,
}

#[derive(Serialize)]
struct MigrateDoc {
    schema: &'static str,
    command: &'static str,
    ok: bool,
    updated: Vec<String>,
    unresolved: Vec<String>,
    report: Report,
}

#[derive(Serialize)]
struct MoveDoc {
    schema: &'static str,
    command: &'static str,
    ok: bool,
    dry_run: bool,
    src: String,
    dst: String,
    edits: Vec<crate::relocate::MoveEdit>,
    report: Report,
}

#[derive(Serialize)]
struct ErrorDoc<'a> {
    schema: &'static str,
    command: &'a str,
    ok: bool,
    error: String,
    report: Report,
}

const HELP: &str = "\
aether-assetgraph graph <project> [--json]
aether-assetgraph who-uses <project> <id-or-path> [--json]
aether-assetgraph missing <project> [--json]
aether-assetgraph orphans <project> [--json]
aether-assetgraph migrate-guids <project> [--json]
aether-assetgraph move <project> <src> <dst> [--dry-run] [--json]

Exit 0 ok, 1 error diagnostics, 2 usage or IO. --json prints aether.assetgraph.v1.
The report field is aether.diag.v1. Direct dependents only.
";
