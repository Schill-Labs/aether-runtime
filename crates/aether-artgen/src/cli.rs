//! `aether-artgen material`.

use std::path::PathBuf;
use std::process::ExitCode;

use aether_diag::{Diagnostic, Report};
use aether_validate::{validate_project, ValidateOptions};
use serde::Serialize;

use crate::derive::NormalConvention;
use crate::image::decode_image;
use crate::style::StyleProfile;
use crate::{generate, write_material, ArtError, GenerateRequest, SCHEMA};

/// 0 ok, 1 errors found, 2 usage or IO.
pub const EXIT_OK: i32 = 0;
pub const EXIT_ERRORS: i32 = 1;
pub const EXIT_USAGE: i32 = 2;

/// What [`run`] prints and which status it returns.
pub struct Output {
    pub json: bool,
    pub body: String,
    pub code: i32,
}

/// Binary entry.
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

pub fn exit_code(code: i32) -> ExitCode {
    ExitCode::from(u8::try_from(code).unwrap_or(2))
}

/// Parse argv (no program name) and run.
pub fn run(args: &[String]) -> Output {
    match dispatch(args) {
        Ok(output) => output,
        Err(message) => usage(args, message),
    }
}

fn dispatch(args: &[String]) -> Result<Output, String> {
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        return Ok(Output {
            json: false,
            body: HELP.into(),
            code: EXIT_OK,
        });
    }
    let mut json = false;
    let mut from = None;
    let mut style = None;
    let mut out = None;
    let mut seed = 1u64;
    let mut size = None;
    let mut name = "Material".to_string();
    let mut convention = None;
    let mut provider = "procedural".to_string();
    let mut meters = 1.0f32;
    let mut density = 512.0f32;
    let mut positionals = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--from" => from = Some(need(&mut it, "--from")?),
            "--style" => style = Some(need(&mut it, "--style")?),
            "--out" => out = Some(need(&mut it, "--out")?),
            "--seed" => seed = parse_u64(&need(&mut it, "--seed")?, "--seed")?,
            "--size" => size = Some(parse_u32(&need(&mut it, "--size")?, "--size")?),
            "--name" => name = need(&mut it, "--name")?,
            "--convention" => {
                let raw = need(&mut it, "--convention")?;
                convention =
                    Some(NormalConvention::parse(&raw).ok_or_else(|| {
                        format!("--convention must be opengl or directx, got {raw}")
                    })?);
            }
            "--provider" => provider = need(&mut it, "--provider")?,
            "--meters" => meters = parse_f32(&need(&mut it, "--meters")?, "--meters")?,
            "--density" => density = parse_f32(&need(&mut it, "--density")?, "--density")?,
            other if other.starts_with('-') => return Err(format!("unknown flag {other}")),
            other => positionals.push(other.to_string()),
        }
    }
    if positionals.first().map(String::as_str) != Some("material") {
        return Err("usage: aether-artgen material --from <image|prompt> --out <dir>".into());
    }
    if positionals.len() != 1 {
        return Err("material takes no positional path; use --from and --out".into());
    }
    let from = from.ok_or("--from is required")?;
    let out = out.ok_or("--out is required")?;
    let style_profile = match style {
        None => None,
        Some(path) => {
            let text = std::fs::read_to_string(&path)
                .map_err(|err| format!("cannot read style {path}: {err}"))?;
            Some(StyleProfile::parse(&text).map_err(|err| format!("diag:AE-ART-0002:{err}"))?)
        }
    };
    let (prompt, image) = load_from(&from)?;
    let mat = generate(&GenerateRequest {
        prompt: prompt.clone(),
        image,
        name,
        size,
        world_meters: meters,
        px_per_meter: density,
        seed,
        style: style_profile,
        convention,
        provider,
        metallic: None,
        roughness: None,
        normal_strength: None,
        delight: true,
    })
    .map_err(Fail::Art)?;
    let written = write_material(PathBuf::from(&out).as_path(), &mat, &prompt).map_err(Fail::Io)?;
    let validated = validate_project(&ValidateOptions {
        project: PathBuf::from(&out),
        rules: None,
        changed_since: None,
    })
    .map_err(|err| Fail::Io(err.to_string()))?;
    let mut diagnostics = mat.diagnostics.clone();
    diagnostics.extend(validated.diagnostics);
    let report = Report::from_diagnostics(diagnostics);
    let doc = Doc {
        schema: SCHEMA,
        command: "material",
        ok: report.ok,
        name: format!("M_{}", mat.stem),
        provider: mat.provider.clone(),
        convention: mat.convention.as_str(),
        seed: mat.seed,
        width: mat.width,
        height: mat.height,
        texel_density: round6(mat.texel_density),
        tile_score: round6(mat.tile_score),
        palette_deviation_before: mat.palette_before.map(round6),
        palette_deviation_after: mat.palette_after.map(round6),
        hash: mat.hash.clone(),
        material: written.material.clone(),
        maps: Maps {
            albedo: written.albedo,
            normal: written.normal,
            orm: written.orm,
            height: written.height,
        },
        mip_levels: mat.mip_levels,
        report,
    };
    let code = if doc.ok { EXIT_OK } else { EXIT_ERRORS };
    let body = if json {
        pretty(&doc)
    } else {
        format!(
            "material {} {}x{} hash={} tile={} ok={}\n",
            doc.name, doc.width, doc.height, doc.hash, doc.tile_score, doc.ok
        )
    };
    Ok(Output { json, body, code })
}

enum Fail {
    Art(ArtError),
    Io(String),
}

impl From<Fail> for String {
    fn from(fail: Fail) -> Self {
        match fail {
            Fail::Io(message) => message,
            Fail::Art(err) => format!("diag:{}:{}", err.code.code, err.message),
        }
    }
}

fn load_from(from: &str) -> Result<(String, Option<crate::RgbaImage>), String> {
    let path = PathBuf::from(from);
    if path.is_file() {
        let bytes = std::fs::read(&path).map_err(|err| format!("cannot read {from}: {err}"))?;
        let image = decode_image(&bytes).map_err(|err| format!("diag:AE-ART-0001:{err}"))?;
        return Ok((from.to_string(), Some(image)));
    }
    let looks_like_path = from.contains('/')
        || from.contains('\\')
        || from.rsplit('.').next().is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "ppm" | "jpg" | "jpeg" | "webp"
            )
        });
    if looks_like_path {
        return Err(format!("path does not exist: {from}"));
    }
    Ok((from.to_string(), None))
}

fn usage(args: &[String], message: String) -> Output {
    let json = args.iter().any(|a| a == "--json");
    if let Some(rest) = message.strip_prefix("diag:") {
        let (code, text) = rest.split_once(':').unwrap_or(("AE-ART-0001", rest));
        let info = aether_diag::code_info(code).unwrap_or(&aether_diag::codes::ART_SOURCE);
        let report = Report::single(Diagnostic::new(info, text));
        let doc = ErrorDoc {
            schema: SCHEMA,
            command: "material".into(),
            ok: false,
            error: text.to_string(),
            report,
        };
        return Output {
            json,
            body: if json {
                pretty(&doc)
            } else {
                format!("{text}\n")
            },
            code: EXIT_ERRORS,
        };
    }
    if json {
        let doc = ErrorDoc {
            schema: SCHEMA,
            command: command_name(args).to_string(),
            ok: false,
            error: message,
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
            body: format!("{message}\n{HELP}"),
            code: EXIT_USAGE,
        }
    }
}

fn command_name(args: &[String]) -> &str {
    args.iter()
        .find(|a| !a.starts_with('-'))
        .map(String::as_str)
        .unwrap_or("usage")
}

fn need<'a>(it: &mut impl Iterator<Item = &'a String>, flag: &str) -> Result<String, String> {
    match it.next() {
        Some(value) if !value.starts_with('-') => Ok(value.clone()),
        _ => Err(format!("missing value for {flag}")),
    }
}

fn parse_u64(text: &str, flag: &str) -> Result<u64, String> {
    text.parse()
        .map_err(|_| format!("{flag} must be an integer, got {text}"))
}

fn parse_u32(text: &str, flag: &str) -> Result<u32, String> {
    text.parse()
        .map_err(|_| format!("{flag} must be an integer, got {text}"))
}

fn parse_f32(text: &str, flag: &str) -> Result<f32, String> {
    let value: f32 = text
        .parse()
        .map_err(|_| format!("{flag} must be a number, got {text}"))?;
    if !value.is_finite() || value <= 0.0 {
        return Err(format!("{flag} must be a positive number"));
    }
    Ok(value)
}

fn pretty(value: &impl Serialize) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into());
    text.push('\n');
    text
}

fn round6(v: f32) -> f64 {
    (f64::from(v) * 1_000_000.0).round() / 1_000_000.0
}

#[derive(Serialize)]
struct Doc {
    schema: &'static str,
    command: &'static str,
    ok: bool,
    name: String,
    provider: String,
    convention: &'static str,
    seed: u64,
    width: u32,
    height: u32,
    texel_density: f64,
    tile_score: f64,
    palette_deviation_before: Option<f64>,
    palette_deviation_after: Option<f64>,
    hash: String,
    material: String,
    maps: Maps,
    mip_levels: u32,
    report: Report,
}

#[derive(Serialize)]
struct Maps {
    albedo: String,
    normal: String,
    orm: String,
    height: String,
}

#[derive(Serialize)]
struct ErrorDoc {
    schema: &'static str,
    command: String,
    ok: bool,
    error: String,
    report: Report,
}

const HELP: &str = "\
aether-artgen material --from <image|prompt> [--style <profile>] --out <dir> [--json]
        [--seed <n>] [--size <px>] [--name <stem>] [--convention opengl|directx]
        [--provider procedural|grok|gemini] [--meters <m>] [--density <px/m>]

Exit 0 ok, 1 errors found, 2 usage or IO. --json prints aether.artgen.v1.
Diagnostics in that document are aether.diag.v1. grok and gemini need the http feature.
";
