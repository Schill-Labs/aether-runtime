//! Agent tools for the asset pipeline: `asset_inspect`, `asset_validate`, `asset_fix`,
//! `asset_plan`, `asset_gameready`, and `asset_cook`.
//!
//! Each tool is a thin wrapper over the code the `aether-asset` CLI runs ([`crate::assetkit`]),
//! so a tool reply is the same `aether.asset.v1` document the CLI prints with `--json`. The
//! cook tool runs the real `aether-cook` executable (incremental, content-addressed, pak
//! verification) and wraps its summary the same way.
//!
//! Paths in arguments are project-relative. Paths in replies are project-relative with forward
//! slashes, so one project gives the same reply on every OS.
//!
//! This module also owns the failure contract: [`wrap_result`] turns the `String` error of any
//! asset, cook, import, or generation tool into a JSON envelope whose first fields are
//! `{code, severity, message, asset, fix}`.

use std::path::{Component, Path, PathBuf};
use std::process::Command;

use aether_diag::{codes, Diagnostic, Report};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::assetkit::{self, EXIT_USAGE, SCHEMA};

/// Every tool name this module serves.
pub const TOOLS: &[&str] = &[
    "asset_inspect",
    "asset_validate",
    "asset_fix",
    "asset_plan",
    "asset_gameready",
    "asset_cook",
];

/// Tools that are not in [`TOOLS`] but whose failures also leave through [`wrap_result`].
const OTHER_PIPELINE_TOOLS: &[&str] = &[
    "native_import_asset",
    "native_import_pack",
    "native_import_ptex",
    "native_asset_meta",
    "native_asset_registry",
    "native_cook_and_package",
    "native_ai_orchestrate_asset",
    "native_ai_generate_asset",
    "native_ai_poll_asset",
    "native_pack_atlas",
    "native_greybox",
    "import_asset",
    "list_imported",
    "convert_unity_pack",
    "convert_unreal_export",
    "import_paid_pack",
];

/// True for every tool whose failures carry a diagnostic envelope.
pub fn is_pipeline_tool(tool: &str) -> bool {
    TOOLS.contains(&tool) || OTHER_PIPELINE_TOOLS.contains(&tool)
}

/// Marker field that tells a parsed error string it is already an envelope.
const ENVELOPE_KEY: &str = "diagnostic_envelope";

// ---------------------------------------------------------------------------------------------
// Argument types (strict JSON schemas are derived from these)
// ---------------------------------------------------------------------------------------------

/// `asset_inspect`: stats and import settings of one asset.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AssetInspectArgs {
    /// Asset file, relative to the project folder.
    pub path: String,
}

/// `asset_validate`: run the project rules over a project, a folder, or one asset.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AssetValidateArgs {
    /// Project folder or asset, relative to the project folder. Default: the whole project.
    #[serde(default)]
    pub path: Option<String>,
    /// Rules file, relative to the project folder. Default: `aether.rules.json` or the built-in rules.
    #[serde(default)]
    pub rules: Option<String>,
    /// Only assets changed since this git revision.
    #[serde(default)]
    pub changed_since: Option<String>,
}

/// `asset_fix`: apply the auto fixes a validation names.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AssetFixArgs {
    /// Project folder or asset, relative to the project folder.
    pub path: String,
    /// Only fix these diagnostic codes, for example `AE-VAL-0402`. Default: every auto fix.
    #[serde(default)]
    pub codes: Option<Vec<String>>,
    /// Show what would change and write nothing. Default false.
    #[serde(default)]
    pub dry_run: Option<bool>,
}

/// `asset_plan`: what import, validate, and cook would do, with hashes.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AssetPlanArgs {
    /// Project folder, relative to the project folder. Default: the whole project.
    #[serde(default)]
    pub path: Option<String>,
    /// Rules file, relative to the project folder.
    #[serde(default)]
    pub rules: Option<String>,
}

/// `asset_gameready`: normalize, topology, LOD, collision, lightmap UVs, delight and rig checks.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AssetGameReadyArgs {
    /// Mesh file, relative to the project folder.
    pub path: String,
    /// Asset class, for example `prop`, `hero`, `character`. Default `prop`.
    #[serde(default)]
    pub class: Option<String>,
    /// Write the prepared mesh and its collision next to the source. Default false.
    #[serde(default)]
    pub apply: Option<bool>,
}

/// `asset_cook`: incremental cook into a verified pak.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AssetCookArgs {
    /// Folder or asset to cook, relative to the project folder. Default: the whole project.
    #[serde(default)]
    pub input: Option<String>,
    /// Output folder, relative to the project folder. Default `cooked`.
    #[serde(default)]
    pub output: Option<String>,
    /// Platform target, for example `windows` or `server`. Default `windows`.
    #[serde(default)]
    pub target: Option<String>,
    /// `debug`, `development`, `test`, or `shipping`. Default `development`.
    #[serde(default)]
    pub config: Option<String>,
    /// Texture size cap in pixels.
    #[serde(default)]
    pub texture_dim: Option<u32>,
    /// Ignore the derived-data cache and cook every asset again.
    #[serde(default)]
    pub no_cache: Option<bool>,
    /// Rewrite the pak even when nothing changed.
    #[serde(default)]
    pub force: Option<bool>,
    /// Verify every entry of the pak after the cook. Default true.
    #[serde(default)]
    pub verify: Option<bool>,
}

// ---------------------------------------------------------------------------------------------
// Entry
// ---------------------------------------------------------------------------------------------

/// Run one pipeline tool. Replies are `aether.asset.v1` documents. An asset that fails its
/// checks is a successful call with `ok:false` and coded diagnostics; a call that could not run
/// (bad path, missing cooker) is an `Err` carrying a diagnostic envelope.
pub fn call(tool: &str, args: &Value) -> Result<Value, String> {
    let root = crate::agent_eyes::project_root().map_err(|e| envelope_for(tool, args, &e))?;
    let result = match tool {
        "asset_inspect" => {
            let a: AssetInspectArgs = parse(args)?;
            let path = confine(&root, &a.path)?;
            asset_cli(&root, "inspect", &path, &[])
        }
        "asset_validate" => {
            let a: AssetValidateArgs = parse(args)?;
            let path = confine(&root, a.path.as_deref().unwrap_or("."))?;
            let mut extra = Vec::new();
            if let Some(rules) = &a.rules {
                extra.push("--rules".to_string());
                extra.push(confine(&root, rules)?.display().to_string());
            }
            if let Some(rev) = &a.changed_since {
                extra.push("--changed-since".to_string());
                extra.push(rev.clone());
            }
            asset_cli(&root, "validate", &path, &extra)
        }
        "asset_fix" => {
            let a: AssetFixArgs = parse(args)?;
            let path = confine(&root, &a.path)?;
            let mut extra = Vec::new();
            if let Some(codes) = &a.codes {
                if !codes.is_empty() {
                    extra.push("--codes".to_string());
                    extra.push(codes.join(","));
                }
            }
            if a.dry_run.unwrap_or(false) {
                extra.push("--dry-run".to_string());
            }
            asset_cli(&root, "fix", &path, &extra)
        }
        "asset_plan" => {
            let a: AssetPlanArgs = parse(args)?;
            let path = confine(&root, a.path.as_deref().unwrap_or("."))?;
            let mut extra = Vec::new();
            if let Some(rules) = &a.rules {
                extra.push("--rules".to_string());
                extra.push(confine(&root, rules)?.display().to_string());
            }
            asset_cli(&root, "plan", &path, &extra)
        }
        "asset_gameready" => {
            let a: AssetGameReadyArgs = parse(args)?;
            let path = confine(&root, &a.path)?;
            let mut extra = Vec::new();
            if let Some(class) = &a.class {
                extra.push("--class".to_string());
                extra.push(class.clone());
            }
            if a.apply.unwrap_or(false) {
                extra.push("--apply".to_string());
            }
            asset_cli(&root, "gameready", &path, &extra)
        }
        "asset_cook" => {
            let a: AssetCookArgs = parse(args)?;
            cook(&root, &a)
        }
        other => Err(Box::new(Diagnostic::new(&codes::TOOL_FAILED, format!("unknown pipeline tool {other}")))),
    };
    result.map_err(|diag| envelope_from(tool, Report::single(*diag)))
}

fn parse<T: for<'de> Deserialize<'de>>(args: &Value) -> Result<T, String> {
    serde_json::from_value(args.clone()).map_err(|e| {
        envelope_from(
            "asset",
            Report::single(Diagnostic::new(&codes::TOOL_ARGS, format!("invalid arguments: {e}"))),
        )
    })
}

/// A tool path is project-relative, stays inside the project (also through links).
fn confine(root: &Path, raw: &str) -> Result<PathBuf, String> {
    let refuse = |why: &str| {
        Err(envelope_from(
            "asset",
            Report::single(
                Diagnostic::new(
                    &codes::TOOL_PATH_ESCAPES,
                    format!("path '{raw}' refused: {why}"),
                )
                .with_asset(raw.replace('\\', "/")),
            ),
        ))
    };
    if raw.trim().is_empty() || raw.contains('\0') {
        return refuse("empty path");
    }
    let plain = Path::new(raw).components().all(|c| match c {
        Component::Normal(part) => !part.to_string_lossy().contains(':'),
        Component::CurDir => true,
        Component::ParentDir | Component::RootDir | Component::Prefix(_) => false,
    });
    if !plain {
        return refuse("use a path relative to the project folder, without '..'");
    }
    let full = root.join(raw);
    if let (Ok(real), Ok(real_root)) = (full.canonicalize(), root.canonicalize()) {
        if !real.starts_with(&real_root) {
            return refuse("it resolves outside the project folder");
        }
    }
    Ok(full)
}

/// Run a CLI command in-process and return its JSON document.
fn asset_cli(
    root: &Path,
    command: &str,
    path: &Path,
    extra: &[String],
) -> Result<Value, Box<Diagnostic>> {
    let mut argv = vec![command.to_string(), path.display().to_string(), "--json".to_string()];
    argv.extend(extra.iter().cloned());
    let output = assetkit::run_in(root, &argv);
    let doc: Value = serde_json::from_str(&output.body).map_err(|e| {
        Box::new(Diagnostic::new(&codes::TOOL_FAILED, format!("{command} produced no JSON: {e}")))
    })?;
    if output.code == EXIT_USAGE {
        let message = doc["error"].as_str().unwrap_or("usage error").to_string();
        let info = if message.contains("does not exist") {
            codes::MISSING_PATH
        } else {
            codes::TOOL_ARGS
        };
        return Err(Box::new(Diagnostic::new(&info, message).with_asset(rel_of(root, path))));
    }
    Ok(doc)
}

// ---------------------------------------------------------------------------------------------
// Cook
// ---------------------------------------------------------------------------------------------

fn cook_binary() -> Result<PathBuf, Box<Diagnostic>> {
    let exe_name = if cfg!(windows) { "aether-cook.exe" } else { "aether-cook" };
    if let Some(explicit) = std::env::var_os("AETHER_COOK_BIN") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Ok(path);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        // `target/<profile>/aether-host` or `target/<profile>/deps/<test>`.
        for dir in exe.ancestors().skip(1).take(2) {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(Box::new(Diagnostic::new(
        &codes::COOK_BINARY_MISSING,
        format!("{exe_name} was not found next to the host; build it with `cargo build -p aether-host --bin aether-cook` or set AETHER_COOK_BIN"),
    )))
}

/// Map the cooker's own error line onto a registered code.
pub fn classify_cook_error(message: &str) -> aether_diag::CodeInfo {
    let m = message.to_ascii_lowercase();
    if m.contains("does not exist") || m.contains("no supported mesh") {
        codes::COOK_INPUT_MISSING
    } else if m.contains("target") || m.contains("astc") || m.contains("--texture-dim") || m.contains("unsupported input file extension") {
        codes::COOK_TARGET
    } else if m.contains("verify") || m.contains("hash mismatch") || m.contains("checksum") {
        codes::COOK_VERIFY_FAILED
    } else if m.contains("package") {
        codes::COOK_PACKAGE_FAILED
    } else {
        codes::COOK_FAILED
    }
}

fn rel_of(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.to_string_lossy().replace('\\', "/")
}

fn run_cooker(bin: &Path, args: &[String]) -> Result<Value, String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("could not start {}: {e}", bin.display()))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let line = stderr
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("aether-cook failed")
            .trim()
            .trim_start_matches("aether-cook error:")
            .trim()
            .to_string();
        return Err(line);
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("aether-cook printed no JSON: {e}"))
}

fn cook(root: &Path, a: &AssetCookArgs) -> Result<Value, Box<Diagnostic>> {
    let input_raw = a.input.as_deref().unwrap_or(".");
    let output_raw = a.output.as_deref().unwrap_or("cooked");
    let input = confine(root, input_raw).map_err(|e| Box::new(diag_from_envelope(e)))?;
    let output = confine(root, output_raw).map_err(|e| Box::new(diag_from_envelope(e)))?;
    let input_rel = rel_of(root, &input);
    if !input.exists() {
        return Err(Box::new(
            Diagnostic::new(
                &codes::COOK_INPUT_MISSING,
                format!("cook input '{input_raw}' does not exist"),
            )
            .with_asset(input_raw),
        ));
    }
    let bin = cook_binary()?;
    let target = a.target.clone().unwrap_or_else(|| "windows".to_string());
    let mut argv = vec![
        "--input".to_string(),
        input.display().to_string(),
        "--output".to_string(),
        output.display().to_string(),
        "--target".to_string(),
        target.clone(),
    ];
    if let Some(config) = &a.config {
        argv.push("--config".to_string());
        argv.push(config.clone());
    }
    if let Some(dim) = a.texture_dim {
        argv.push("--texture-dim".to_string());
        argv.push(dim.to_string());
    }
    if a.no_cache.unwrap_or(false) {
        argv.push("--no-cache".to_string());
    }
    if a.force.unwrap_or(false) {
        argv.push("--force".to_string());
    }
    let summary = run_cooker(&bin, &argv).map_err(|msg| {
        let info = classify_cook_error(&msg);
        Box::new(Diagnostic::new(&info, msg).with_asset(input_rel.clone()))
    })?;
    let apak = summary["apak_path"].as_str().unwrap_or_default().to_string();
    let verified = if a.verify.unwrap_or(true) {
        let v = run_cooker(&bin, &["verify".to_string(), apak.clone()]).map_err(|msg| {
            Box::new(
                Diagnostic::new(&codes::COOK_VERIFY_FAILED, msg)
                    .with_asset(rel_of(root, Path::new(&apak))),
            )
        })?;
        Some(json!({ "ok": v["ok"], "entries": v["entries"], "layers": v["layers"] }))
    } else {
        None
    };
    let manifest = summary["manifest_path"].as_str().map(|p| rel_of(root, Path::new(p)));
    Ok(json!({
        "schema": SCHEMA,
        "command": "cook",
        "ok": true,
        "input": input_rel,
        "output": rel_of(root, &output),
        "target": summary["target"],
        "apak": rel_of(root, Path::new(&apak)),
        "apak_id": summary["apak_id"],
        "apak_entries": summary["apak_entries"],
        "apak_bytes": summary["apak_bytes"],
        "manifest": manifest,
        "meshes_cooked": summary["meshes_cooked"],
        "textures_cooked": summary["textures_cooked"],
        "audio_cooked": summary["audio_cooked"],
        "warm_skip": summary["warm_skip"],
        "cache": {
            "enabled": summary["cache"]["enabled"],
            "assets": summary["cache"]["assets"],
            "assets_from_cache": summary["cache"]["assets_from_cache"],
            "assets_cooked": summary["cache"]["assets_cooked"],
        },
        "timings_ms": { "total": summary["timings_ms"]["total"] },
        "verified": verified,
        "report": Report::empty(),
    }))
}

// ---------------------------------------------------------------------------------------------
// Failure envelope
// ---------------------------------------------------------------------------------------------

/// The envelope of one report: the first error as top-level `code`, `severity`, `message`,
/// `asset`, `fix`, and every diagnostic under `diagnostics`.
pub fn envelope_from(tool: &str, report: Report) -> String {
    let first = report
        .diagnostics
        .iter()
        .find(|d| d.severity == aether_diag::Severity::Error)
        .or_else(|| report.diagnostics.first());
    let mut doc = json!({
        ENVELOPE_KEY: true,
        "schema": SCHEMA,
        "tool": tool,
        "ok": false,
    });
    if let Some(d) = first {
        doc["code"] = json!(d.code);
        doc["severity"] = serde_json::to_value(d.severity).unwrap_or(Value::Null);
        doc["message"] = json!(d.message);
        doc["asset"] = json!(d.asset);
        doc["fix"] = serde_json::to_value(&d.fix).unwrap_or(Value::Null);
    }
    doc["diagnostics"] = serde_json::to_value(&report.diagnostics).unwrap_or(Value::Null);
    doc["report"] = serde_json::to_value(&report).unwrap_or(Value::Null);
    doc.to_string()
}

fn diag_from_envelope(envelope: String) -> Diagnostic {
    let parsed: Value = serde_json::from_str(&envelope).unwrap_or(Value::Null);
    let message = parsed["message"].as_str().unwrap_or("tool failed").to_string();
    let info = parsed["code"]
        .as_str()
        .and_then(codes::code_info)
        .unwrap_or(&codes::TOOL_FAILED);
    let diag = Diagnostic::new(info, message);
    match parsed["asset"].as_str() {
        Some(asset) => diag.with_asset(asset),
        None => diag,
    }
}

fn envelope_for(tool: &str, args: &Value, message: &str) -> String {
    let info = classify(tool, message);
    let mut diag = Diagnostic::new(&info, message);
    if let Some(asset) = asset_of(args) {
        diag = diag.with_asset(asset);
    }
    envelope_from(tool, Report::single(diag))
}

/// The asset an argument object names, project-relative when it can be told.
fn asset_of(args: &Value) -> Option<String> {
    let raw = ["path", "source_path", "input", "out_path", "name"]
        .iter()
        .find_map(|key| args[key].as_str())?;
    let normal = raw.replace('\\', "/");
    if let Ok(root) = crate::agent_eyes::project_root() {
        let root_text = root.to_string_lossy().replace('\\', "/");
        if let Some(rest) = normal.strip_prefix(&format!("{root_text}/")) {
            return Some(rest.to_string());
        }
    }
    let looks_absolute = normal.starts_with('/') || normal.chars().nth(1) == Some(':');
    if looks_absolute {
        return Path::new(raw)
            .file_name()
            .map(|n| n.to_string_lossy().to_string());
    }
    Some(normal)
}

/// Choose the registered code for a legacy error string of `tool`.
pub fn classify(tool: &str, message: &str) -> aether_diag::CodeInfo {
    let m = message.to_ascii_lowercase();
    // `McpDispatcher::validate_args` words its refusals "tool '<name>' ...".
    if m.starts_with(&format!("tool '{}'", tool.to_ascii_lowercase()))
        || m.starts_with("invalid arguments") || m.contains("schema validation") || m.contains("is a required property") || m.contains("additional properties") {
        return codes::TOOL_ARGS;
    }
    match tool {
        "native_cook_and_package" | "asset_cook" => classify_cook_error(message),
        "native_ai_orchestrate_asset" | "native_ai_generate_asset" | "native_ai_poll_asset" => {
            if m.contains("requires") || m.contains("unsupported source_kind") || m.contains("invalid greybox_shape") {
                codes::GEN_SOURCE
            } else if m.contains("did not return") || m.contains("provider") || m.contains("comfyui") || m.contains("forge3d") {
                codes::GEN_PROVIDER
            } else if m.contains("simulated orchestrator failure") || m.contains("stage") {
                codes::GEN_STAGE
            } else {
                let import = crate::asset_import::classify_import_error(message);
                if import.code == codes::OTHER.code {
                    codes::GEN_STAGE
                } else {
                    import
                }
            }
        }
        "native_greybox" | "native_pack_atlas" => codes::TOOL_FAILED,
        _ => {
            let import = crate::asset_import::classify_import_error(message);
            if import.code == codes::OTHER.code {
                codes::TOOL_FAILED
            } else {
                import
            }
        }
    }
}

/// Convert the `String` error of a pipeline tool into a diagnostic envelope. Replies that
/// already are envelopes, and every tool outside the pipeline, pass through unchanged.
pub fn wrap_result(tool: &str, args: &Value, result: Result<Value, String>) -> Result<Value, String> {
    match result {
        Err(message) if is_pipeline_tool(tool) && !is_envelope(&message) => {
            Err(envelope_for(tool, args, &message))
        }
        other => other,
    }
}

/// True when `text` is an envelope written by [`envelope_from`].
pub fn is_envelope(text: &str) -> bool {
    text.starts_with('{') && text.contains(ENVELOPE_KEY)
}

/// The parsed envelope of an error string, when it is one.
pub fn parse_envelope(text: &str) -> Option<Value> {
    if !is_envelope(text) {
        return None;
    }
    serde_json::from_str(text).ok()
}

// ---------------------------------------------------------------------------------------------
// Inventory entries for the tools above
// ---------------------------------------------------------------------------------------------

/// Where each tool of [`TOOLS`] is handled, for `docs/agent/tool_inventory.json`.
pub fn inventory_note(tool: &str) -> Option<&'static str> {
    Some(match tool {
        "asset_inspect" => "runs the aether-asset inspect library path; same document as the CLI",
        "asset_validate" => "runs aether-validate rules plus host glTF triangle counts; same document as the CLI",
        "asset_fix" => "applies auto fixes (dry_run supported) through the CLI fix library path",
        "asset_plan" => "hash-based plan of import, validate and cook work",
        "asset_gameready" => "runs the game-ready gate: normalize, topology, LOD, hulls, UV2, delight, rig",
        "asset_cook" => "runs the aether-cook executable: incremental cook, pak write, pak verify",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_leads_with_the_contract_fields() {
        let diag = Diagnostic::new(&codes::COOK_INPUT_MISSING, "cook input 'x' does not exist")
            .with_asset("assets/x");
        let text = envelope_from("asset_cook", Report::single(diag));
        let doc = parse_envelope(&text).expect("envelope");
        assert_eq!(doc["code"], "AE-COOK-0002");
        assert_eq!(doc["severity"], "error");
        assert_eq!(doc["asset"], "assets/x");
        assert_eq!(doc["fix"]["kind"], "check_path");
        assert_eq!(doc["diagnostics"].as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn legacy_strings_get_registered_codes() {
        let wrapped = wrap_result(
            "native_ai_orchestrate_asset",
            &json!({ "source_kind": "file" }),
            Err("source_kind='file' requires 'source_path'".to_string()),
        )
        .unwrap_err();
        let doc = parse_envelope(&wrapped).unwrap();
        assert_eq!(doc["code"], "AE-GEN-0001");
        let cook = wrap_result(
            "native_cook_and_package",
            &json!({}),
            Err("input path 'a' does not exist".to_string()),
        )
        .unwrap_err();
        assert_eq!(parse_envelope(&cook).unwrap()["code"], "AE-COOK-0002");
        // Not a pipeline tool: untouched.
        let other = wrap_result("ping", &json!({}), Err("boom".to_string())).unwrap_err();
        assert_eq!(other, "boom");
        // Already an envelope: untouched.
        let again = wrap_result("asset_cook", &json!({}), Err(cook.clone())).unwrap_err();
        assert_eq!(again, cook);
    }

    #[test]
    fn every_tool_has_a_note() {
        for tool in TOOLS {
            assert!(inventory_note(tool).is_some(), "{tool}");
        }
    }
}
