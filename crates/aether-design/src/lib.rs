//! Level brief (`aether.levelbrief.v1`) → greybox scene → metric report.
//!
//! The scene JSON is an engine [`scene`](crate::scene) document (`version: 1`)
//! plus [`aether_core::GreyboxBrush`] blocks. Diagnostics use the `AE-LVL` block
//! in `aether-diag`.

pub mod brief;
pub mod build;
pub mod load;
pub mod measure;
pub mod report;
pub mod revise;
pub mod scene;

pub use brief::{brief_from_str, brief_from_value, LevelBrief, BRIEF_SCHEMA};
pub use build::{generate, Keep};
pub use load::load_scene_json;
pub use report::{report_for, LevelReport, REPORT_SCHEMA};
pub use revise::revise;
pub use scene::{GreyboxScene, SCENE_SCHEMA};

/// Bad argv, unreadable input, or JSON that is not a document. Exit code 2.
#[derive(Clone, Debug)]
pub struct UsageError {
    pub message: String,
}

impl UsageError {
    pub fn new(message: impl Into<String>) -> Self {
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

/// Run the CLI. Returns the process exit code and the stdout document.
pub fn dispatch(args: &[String]) -> (i32, String) {
    match dispatch_inner(args) {
        Ok((code, out)) => (code, out),
        Err(err) => (2, format!("{err}\n")),
    }
}

fn dispatch_inner(args: &[String]) -> Result<(i32, String), UsageError> {
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        return Ok((0, HELP.to_string()));
    }
    let cmd = args[0].as_str();
    if !matches!(cmd, "greybox" | "validate" | "revise" | "report") {
        return Err(UsageError::new(format!("unknown command {cmd}. {USAGE}")));
    }
    let flags = Flags::parse(&args[1..])?;
    let brief_text = read_required(flags.brief.as_deref(), "--brief")?;
    let brief_json: serde_json::Value = serde_json::from_str(&brief_text)
        .map_err(|e| UsageError::new(format!("brief json: {e}")))?;

    let (brief, scene) = if cmd == "revise" {
        let patch_text = read_required(flags.patch.as_deref(), "--patch")?;
        let patch: serde_json::Value = serde_json::from_str(&patch_text)
            .map_err(|e| UsageError::new(format!("patch json: {e}")))?;
        let previous = match &flags.scene {
            Some(path) => Some(read_scene(path)?),
            None => None,
        };
        match revise(&brief_json, &patch, previous.as_ref()) {
            Ok(pair) => pair,
            Err(revise::ReviseError::Usage(message)) => return Err(UsageError::new(message)),
            Err(revise::ReviseError::Brief(diags)) => {
                let rep = LevelReport::from_diagnostics(diags);
                return Ok((1, flags.render(&rep)));
            }
        }
    } else {
        let brief = match brief_from_value(&brief_json) {
            Ok(b) => b,
            Err(brief::BriefError::Usage(message)) => return Err(UsageError::new(message)),
            Err(brief::BriefError::Invalid(diags)) => {
                let rep = LevelReport::from_diagnostics(diags);
                return Ok((1, flags.render(&rep)));
            }
        };
        let scene = if cmd == "greybox" || flags.scene.is_none() {
            generate(&brief, &Keep::default())
        } else {
            read_scene(flags.scene.as_deref().unwrap())?
        };
        (brief, scene)
    };

    if let Some(path) = flags.out.as_deref() {
        if matches!(cmd, "greybox" | "revise") {
            let body = serde_json::to_string_pretty(&scene)
                .map_err(|e| UsageError::new(format!("scene json: {e}")))?;
            std::fs::write(path, body + "\n")
                .map_err(|e| UsageError::new(format!("write {path}: {e}")))?;
        }
    }

    let rep = report_for(&brief, &scene);
    let code = if rep.ok { 0 } else { 1 };
    Ok((code, flags.render(&rep)))
}

struct Flags {
    brief: Option<String>,
    scene: Option<String>,
    patch: Option<String>,
    out: Option<String>,
    json: bool,
}

impl Flags {
    fn parse(args: &[String]) -> Result<Self, UsageError> {
        let mut flags = Flags {
            brief: None,
            scene: None,
            patch: None,
            out: None,
            json: false,
        };
        let mut i = 0;
        while i < args.len() {
            let a = args[i].as_str();
            let next = || {
                args.get(i + 1)
                    .cloned()
                    .ok_or_else(|| UsageError::new(format!("{a} needs a value")))
            };
            match a {
                "--json" => flags.json = true,
                "--brief" => {
                    flags.brief = Some(next()?);
                    i += 1;
                }
                "--scene" => {
                    flags.scene = Some(next()?);
                    i += 1;
                }
                "--patch" => {
                    flags.patch = Some(next()?);
                    i += 1;
                }
                "--out" => {
                    flags.out = Some(next()?);
                    i += 1;
                }
                other => return Err(UsageError::new(format!("unknown argument {other}"))),
            }
            i += 1;
        }
        Ok(flags)
    }

    fn render(&self, rep: &LevelReport) -> String {
        if self.json {
            let mut text = serde_json::to_string_pretty(rep).unwrap_or_else(|_| "{}".to_string());
            text.push('\n');
            text
        } else {
            rep.markdown.clone()
        }
    }
}

fn read_required(path: Option<&str>, flag: &str) -> Result<String, UsageError> {
    let path = path.ok_or_else(|| UsageError::new(format!("{flag} is required. {USAGE}")))?;
    std::fs::read_to_string(path).map_err(|e| UsageError::new(format!("read {path}: {e}")))
}

fn read_scene(path: &str) -> Result<GreyboxScene, UsageError> {
    let text =
        std::fs::read_to_string(path).map_err(|e| UsageError::new(format!("read {path}: {e}")))?;
    serde_json::from_str(&text).map_err(|e| UsageError::new(format!("scene json: {e}")))
}

const USAGE: &str =
    "usage: aether-design greybox|validate|revise|report --brief FILE [--scene FILE] [--patch FILE] [--out FILE] [--json]";

const HELP: &str = "\
aether-design greybox|validate|revise|report --brief FILE [--scene FILE] [--patch FILE] [--out FILE] [--json]

greybox   brief → scene JSON (--out) and a report
validate  check a scene (or the generated one) against the brief
revise    JSON Patch the brief, regenerate, keep ids and hand edits
report    markdown, or JSON with --json (includes the SVG map)

exit 0  report has no errors
exit 1  AE-LVL errors
exit 2  usage, IO, or JSON syntax
";
