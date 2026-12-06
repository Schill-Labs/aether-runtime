#![warn(missing_docs)]
//! Project validation rules for the Aether asset pipeline.
//!
//! `aether-validate` reads `aether.rules.json` ([`RULES_SCHEMA`]) and checks a
//! project's assets. Findings are [`aether_diag::Diagnostic`] values on an
//! [`aether_diag::Report`]. The `aether-asset validate` CLI (C3) should call
//! [`validate_project`] or [`evaluate`]; this crate's binary is the same library
//! behind a thin argv parser.
//!
//! Geometry and pixel rules run on OBJ and PPM. PNG contributes dimensions only.
//! glTF and FBX are naming-checked until a caller fills [`ProjectAsset`] from
//! the host importer. The crate does not link `aether-host` or `aether-core`.

mod check;
mod project;
mod rules;

pub use check::evaluate;
pub use project::{load_assets, AssetKind, ProjectAsset, TextureRole};
pub use rules::{load_rules, Axis, ClassFrom, Gate, NamePattern, Rules, Scope, RULES_SCHEMA};

use aether_diag::Report;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The rules file did not load, or the command line is wrong. Exit code 2.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageError {
    /// One line, safe to print.
    pub message: String,
}

impl UsageError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for UsageError {}

/// What [`validate_project`] reads.
#[derive(Clone, Debug)]
pub struct ValidateOptions {
    /// Project directory, or one asset file inside a project.
    pub project: PathBuf,
    /// Rules file. When absent, `<project>/aether.rules.json` or the built-in defaults.
    pub rules: Option<PathBuf>,
    /// Git revision. Only assets changed since that rev are reported.
    pub changed_since: Option<String>,
}

/// Successful [`run`]. Usage failures are the `Err` side.
#[derive(Clone, Debug)]
pub enum Output {
    /// `--help`.
    Help(String),
    /// A validation report.
    Report {
        /// Findings for this run.
        report: Report,
        /// Print one JSON document instead of the text report.
        json: bool,
    },
}

/// 0 when the report has no errors, 1 when it does. Warnings still return 0.
pub fn report_exit(report: &Report) -> i32 {
    if report.ok {
        0
    } else {
        1
    }
}

/// Exit code for a [`run`] result. `Err` is 2.
pub fn exit_code(result: &Result<Output, UsageError>) -> i32 {
    match result {
        Ok(Output::Help(_)) => 0,
        Ok(Output::Report { report, .. }) => report_exit(report),
        Err(_) => 2,
    }
}

/// Parse argv (without the program name) and validate.
pub fn run(args: &[String]) -> Result<Output, UsageError> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        return Ok(Output::Help(HELP.into()));
    }
    let mut json = false;
    let mut rules = None;
    let mut changed_since = None;
    let mut positionals = Vec::new();
    let mut it = args.iter().peekable();
    if it.peek().is_some_and(|a| a.as_str() == "validate") {
        it.next();
    }
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--rules" => {
                rules = Some(PathBuf::from(need_value(arg, it.next())?));
            }
            "--changed-since" => changed_since = Some(need_value(arg, it.next())?),
            other if other.starts_with('-') => {
                return Err(UsageError::new(format!("unknown flag {other}")));
            }
            other => positionals.push(other.to_string()),
        }
    }
    if positionals.len() != 1 {
        return Err(UsageError::new(
            "usage: aether-validate validate <project|asset> [--rules <file>] [--json] [--changed-since <git-rev>]",
        ));
    }
    let report = validate_project(&ValidateOptions {
        project: PathBuf::from(&positionals[0]),
        rules,
        changed_since,
    })?;
    Ok(Output::Report { report, json })
}

/// Load rules, read the project, and return a deterministic report.
pub fn validate_project(opts: &ValidateOptions) -> Result<Report, UsageError> {
    if !opts.project.exists() {
        return Err(UsageError::new(format!(
            "path does not exist: {}",
            opts.project.display()
        )));
    }
    let (root, only) = locate(&opts.project)?;
    let rules_path = opts.rules.as_deref();
    let rules = load_rules(&root, rules_path)?;
    let mut assets = load_assets(&root, &rules)?;
    if let Some(one) = &only {
        if !assets.iter().any(|asset| &asset.path == one) {
            return Err(UsageError::new(format!(
                "not a known asset (obj, mtl, ppm, png): {one}"
            )));
        }
        if let Some(rev) = &opts.changed_since {
            let changed = changed_paths(&root, rev)?;
            if !changed.contains(one) {
                return Ok(Report::empty());
            }
        }
        // Other assets stay in the graph so a referenced file is not "unused".
        let report = evaluate(&rules, &assets);
        return Ok(filter_asset(&report, one));
    }
    if let Some(rev) = &opts.changed_since {
        let changed = changed_paths(&root, rev)?;
        assets.retain(|asset| changed.contains(&asset.path));
    }
    Ok(evaluate(&rules, &assets))
}

fn filter_asset(report: &Report, path: &str) -> Report {
    let diagnostics = report
        .diagnostics
        .iter()
        .filter(|d| d.asset.as_deref() == Some(path))
        .cloned()
        .collect();
    Report::from_diagnostics(diagnostics)
}

fn locate(path: &Path) -> Result<(PathBuf, Option<String>), UsageError> {
    if path.is_dir() {
        return Ok((path.to_path_buf(), None));
    }
    if !path.is_file() {
        return Err(UsageError::new(format!(
            "path does not exist: {}",
            path.display()
        )));
    }
    let root = find_root(path);
    let rel = path.strip_prefix(&root).map_err(|_| {
        UsageError::new(format!("asset is outside its project: {}", path.display()))
    })?;
    let rel = rel.to_string_lossy().replace('\\', "/");
    Ok((root, Some(rel)))
}

fn find_root(file: &Path) -> PathBuf {
    let mut dir = file.parent().unwrap_or(file).to_path_buf();
    for _ in 0..8 {
        if dir.join("aether.rules.json").is_file() {
            return dir;
        }
        if !dir.pop() {
            break;
        }
    }
    file.parent().unwrap_or(file).to_path_buf()
}

fn changed_paths(root: &Path, rev: &str) -> Result<std::collections::BTreeSet<String>, UsageError> {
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

fn git_names(root: &Path, args: &[&str]) -> Result<std::collections::BTreeSet<String>, UsageError> {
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
    let mut set = std::collections::BTreeSet::new();
    for line in text.lines() {
        let path = line.trim().replace('\\', "/");
        if !path.is_empty() {
            set.insert(path);
        }
    }
    Ok(set)
}

fn need_value(flag: &str, value: Option<&String>) -> Result<String, UsageError> {
    match value {
        Some(value) if !value.starts_with('-') => Ok(value.clone()),
        _ => Err(UsageError::new(format!("missing value for {flag}"))),
    }
}

const HELP: &str = "\
aether-validate validate <project|asset> [--rules <file>] [--json] [--changed-since <git-rev>]

Exit 0 when the report has no errors, 1 when it has any error, 2 on usage.
Warnings do not fail the run. --json prints one aether.diag.v1 document.
";

/// Binary entry. Prints the report or a usage line and returns the exit code.
pub fn cli() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(Output::Help(text)) => {
            println!("{text}");
            0
        }
        Ok(Output::Report { report, json }) => {
            if json {
                match report.to_json_string() {
                    Ok(text) => println!("{text}"),
                    Err(err) => {
                        eprintln!("report json: {err}");
                        return 2;
                    }
                }
            } else {
                print!("{report}");
            }
            report_exit(&report)
        }
        Err(err) => {
            eprintln!("{err}");
            2
        }
    }
}
