//! `aether-asset` — one binary for inspect, import, validate, fix, and plan.
//!
//! `--json` prints one [`SCHEMA`] document. Diagnostics inside it are
//! [`aether_diag::SCHEMA`]. Exit 0 is ok, 1 is errors found, 2 is usage or IO.
//! There is no cook passthrough.

mod fix;
pub mod gameready;
mod import_cmd;
mod inspect;
mod plan;
mod settings;
mod validate_cmd;

use std::path::PathBuf;
use std::process::ExitCode;

use aether_diag::Report;
use serde::Serialize;

/// Wire schema for every `aether-asset --json` document.
pub const SCHEMA: &str = "aether.asset.v1";

/// 0 ok, 1 errors found, 2 usage or IO.
pub const EXIT_OK: i32 = 0;
/// The report has at least one error. Warnings still exit 0.
pub const EXIT_ERRORS: i32 = 1;
/// Bad argv, a missing path, or a failed read/write.
pub const EXIT_USAGE: i32 = 2;

/// A command line or filesystem failure. Printed on stderr. Exit [`EXIT_USAGE`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageError {
    /// One line, safe to print.
    pub message: String,
}

impl UsageError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for UsageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for UsageError {}

/// What [`run`] produced.
#[derive(Clone, Debug)]
pub struct Output {
    /// Print [`Self::body`] as JSON.
    pub json: bool,
    /// Pretty JSON when `json`, otherwise a short text summary.
    pub body: String,
    /// [`EXIT_OK`], [`EXIT_ERRORS`], or [`EXIT_USAGE`].
    pub code: i32,
}

/// Parse argv (no program name) and run one command.
pub fn run(args: &[String]) -> Output {
    match dispatch(args) {
        Ok(output) => output,
        Err(err) => usage_output(args, err),
    }
}

/// Binary entry. Prints the document and returns the exit code.
pub fn cli() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let output = run(&args);
    if output.json {
        println!("{}", output.body);
    } else if output.code == EXIT_USAGE {
        eprintln!("{}", output.body);
    } else {
        print!("{}", output.body);
    }
    output.code
}

/// [`ExitCode`] for hosts that do not want a raw `i32`.
pub fn exit_code(code: i32) -> ExitCode {
    ExitCode::from(u8::try_from(code).unwrap_or(2))
}

fn usage_output(args: &[String], err: UsageError) -> Output {
    let json = args.iter().any(|a| a == "--json");
    let command = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(|s| s.as_str())
        .unwrap_or("usage");
    if json {
        let doc = ErrorDoc {
            schema: SCHEMA,
            command,
            ok: false,
            error: err.message,
            report: Report::empty(),
        };
        Output {
            json: true,
            body: pretty(&doc),
            code: EXIT_USAGE,
        }
    } else {
        Output {
            json: false,
            body: format!("{err}\n{HELP}"),
            code: EXIT_USAGE,
        }
    }
}

fn dispatch(args: &[String]) -> Result<Output, UsageError> {
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        return Ok(Output {
            json: false,
            body: HELP.to_string(),
            code: EXIT_OK,
        });
    }
    let mut json = false;
    let mut dry_run = false;
    let mut apply = false;
    let mut class = None;
    let mut preset = None;
    let mut rules = None;
    let mut changed_since = None;
    let mut codes: Vec<String> = Vec::new();
    let mut positionals = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--dry-run" => dry_run = true,
            "--apply" => apply = true,
            "--class" => class = Some(need(&mut it, "--class")?),
            "--preset" => preset = Some(need(&mut it, "--preset")?),
            "--rules" => rules = Some(PathBuf::from(need(&mut it, "--rules")?)),
            "--changed-since" => changed_since = Some(need(&mut it, "--changed-since")?),
            "--codes" => {
                codes = need(&mut it, "--codes")?
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            other if other.starts_with('-') => {
                return Err(UsageError::new(format!("unknown flag {other}")));
            }
            other => positionals.push(other.to_string()),
        }
    }
    let Some((command, rest)) = positionals.split_first() else {
        return Err(UsageError::new("missing command"));
    };
    if rest.len() != 1 {
        return Err(UsageError::new(format!(
            "usage: aether-asset {command} <path>"
        )));
    }
    let path = PathBuf::from(&rest[0]);
    if command != "gameready" && (apply || class.is_some()) {
        return Err(UsageError::new(
            "--class and --apply are only valid for gameready",
        ));
    }
    match command.as_str() {
        "inspect" => inspect::run(&path, json),
        "import" => import_cmd::run(&path, preset.as_deref(), dry_run, json),
        "validate" => validate_cmd::run(&path, rules.as_deref(), changed_since.as_deref(), json),
        "fix" => fix::run(&path, &codes, dry_run, json),
        "plan" => plan::run(&path, rules.as_deref(), json),
        "gameready" => gameready::run(&path, class.as_deref(), apply, json),
        other => Err(UsageError::new(format!("unknown command {other}"))),
    }
}

fn need<'a>(it: &mut impl Iterator<Item = &'a String>, flag: &str) -> Result<String, UsageError> {
    match it.next() {
        Some(value) if !value.starts_with('-') => Ok(value.clone()),
        _ => Err(UsageError::new(format!("missing value for {flag}"))),
    }
}

pub(crate) fn pretty(value: &impl Serialize) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_string());
    text.push('\n');
    text
}

pub(crate) fn code_for(report: &Report) -> i32 {
    if report.ok {
        EXIT_OK
    } else {
        EXIT_ERRORS
    }
}

pub(crate) fn one_line(message: &str) -> String {
    let collapsed = message.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        "unspecified failure".to_string()
    } else {
        collapsed
    }
}

/// Project directory for a file or directory path.
pub(crate) fn project_root(path: &std::path::Path) -> PathBuf {
    if path.is_dir() {
        return path.to_path_buf();
    }
    let start = path.parent().unwrap_or(path);
    let mut dir = start.to_path_buf();
    for _ in 0..8 {
        if dir.join("aether.rules.json").is_file() || dir.join("presets/import").is_dir() {
            return dir;
        }
        if !dir.pop() {
            break;
        }
    }
    start.to_path_buf()
}

/// Project-relative, forward-slash form of `path` for every JSON field and message the
/// commands print, so the same project snapshots identically on every OS and checkout.
///
/// The root is the one [`run_in`] set, else the nearest folder with `aether.rules.json` or
/// `presets/import`, else the file's own folder. The project folder itself prints as `.`.
pub(crate) fn rel_json(path: &std::path::Path) -> String {
    let root = OUTPUT_ROOT
        .with(|r| r.borrow().clone())
        .unwrap_or_else(|| project_root(path));
    let rel = path.strip_prefix(&root).unwrap_or(path);
    let text = rel.to_string_lossy().replace('\\', "/");
    let text = text.trim_start_matches("./").to_string();
    if text.is_empty() {
        ".".to_string()
    } else {
        text
    }
}

thread_local! {
    static OUTPUT_ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// [`run`] with `root` as the folder every printed path is relative to.
pub fn run_in(root: &std::path::Path, args: &[String]) -> Output {
    let previous = OUTPUT_ROOT.with(|r| r.replace(Some(root.to_path_buf())));
    let output = run(args);
    OUTPUT_ROOT.with(|r| *r.borrow_mut() = previous);
    output
}

pub(crate) fn ext_of(path: &std::path::Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

pub(crate) fn hex32(bytes: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0xf) as usize] as char);
    }
    out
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
aether-asset inspect <asset> [--json]
aether-asset import <src> [--preset <name>] [--dry-run] [--json]
aether-asset validate <project> [--rules <file>] [--changed-since <git-rev>] [--json]
aether-asset fix <project|asset> [--codes AE-VAL-0402,...] [--dry-run] [--json]
aether-asset plan <project> [--rules <file>] [--json]
aether-asset gameready <asset> [--class <name>] [--apply] [--json]

Exit 0 ok, 1 errors found, 2 usage or IO. --json prints aether.asset.v1.
Diagnostics in that document are aether.diag.v1. No cook passthrough.
";

/// Validate one asset or folder with the project rules, for callers that want the [`Report`]
/// and not the CLI document. Paths in the report are relative to the project folder.
pub fn validate_asset(path: &std::path::Path) -> Result<Report, String> {
    validate_cmd::validate(path, None, None).map_err(|e| e.message)
}
