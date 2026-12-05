//! `import`: host reimport through the public API, writing `.aether.meta`.
//!
//! `--dry-run` resolves settings and returns the document without calling
//! [`reimport_asset_with`], so it creates no files.

use std::fs;
use std::path::Path;

use aether_core::asset_meta::{AssetMeta, AssetRegistry};
use aether_core::import_preset::derived_key;
use aether_diag::codes;
use aether_diag::{Diagnostic, Report};
use aether_host::asset_import::{
    classify_import_error, reimport_asset_with, ImportOptions, ImportRequest,
};
use serde::Serialize;

use crate::inspect::is_importable_mesh;
use crate::settings;
use crate::{code_for, ext_of, hex32, one_line, pretty, Output, UsageError, SCHEMA};

/// Import `src` or describe the import when `dry_run` is set.
pub fn run(
    src: &Path,
    preset: Option<&str>,
    dry_run: bool,
    json: bool,
) -> Result<Output, UsageError> {
    if !src.is_file() {
        return Err(UsageError::new(format!(
            "asset path does not exist: {}",
            src.display()
        )));
    }
    let doc = if dry_run {
        dry(src, preset)?
    } else {
        commit(src, preset)?
    };
    let code = code_for(&doc.report);
    let text = format!(
        "import {} dry_run={} id={} hash={}\n",
        src.display(),
        doc.dry_run,
        doc.asset_id.as_deref().unwrap_or("-"),
        doc.source_hash.as_deref().unwrap_or("-"),
    );
    Ok(Output {
        json,
        body: if json { pretty(&doc) } else { text },
        code,
    })
}

#[derive(Serialize)]
struct ImportDoc {
    schema: &'static str,
    command: &'static str,
    ok: bool,
    asset: String,
    dry_run: bool,
    preset: Option<String>,
    asset_id: Option<String>,
    source_hash: Option<String>,
    derived_key: String,
    meta: Option<String>,
    report: Report,
}

fn host_accepts(path: &Path) -> bool {
    let ext = ext_of(path);
    is_importable_mesh(&ext) || matches!(ext.as_str(), "wav" | "flac" | "ogg" | "opus")
}

fn dry(src: &Path, preset: Option<&str>) -> Result<ImportDoc, UsageError> {
    let resolved = settings::resolve(src).map_err(UsageError::new)?;
    let mut diagnostics = resolved.diagnostics;
    if !host_accepts(src) {
        diagnostics.push(unknown_ext(src));
    }
    Ok(ImportDoc {
        schema: SCHEMA,
        command: "import",
        ok: !diagnostics
            .iter()
            .any(|d| d.severity == aether_diag::Severity::Error),
        asset: src.display().to_string(),
        dry_run: true,
        preset: preset.map(str::to_string),
        asset_id: None,
        source_hash: None,
        derived_key: resolved.derived_key,
        meta: None,
        report: Report::from_diagnostics(diagnostics),
    })
}

fn commit(src: &Path, preset: Option<&str>) -> Result<ImportDoc, UsageError> {
    if !host_accepts(src) {
        let report = Report::single(unknown_ext(src));
        let resolved = settings::resolve(src).map_err(UsageError::new)?;
        return Ok(ImportDoc {
            schema: SCHEMA,
            command: "import",
            ok: false,
            asset: src.display().to_string(),
            dry_run: false,
            preset: preset.map(str::to_string),
            asset_id: None,
            source_hash: None,
            derived_key: resolved.derived_key,
            meta: None,
            report,
        });
    }
    let mut request = ImportRequest::from_options(&ImportOptions::default());
    if let Some(name) = preset {
        request.preset = name.to_string();
    }
    match reimport_asset_with(src, &request) {
        Ok(result) => Ok(doc_from_meta(src, preset, &result.meta, result.diagnostics)),
        Err(err) => {
            if is_io(&err) {
                return Err(UsageError::new(one_line(&err)));
            }
            let info = classify_import_error(&err);
            let report = Report::single(
                Diagnostic::new(&info, one_line(&err)).with_asset(src.display().to_string()),
            );
            let key = settings::resolve(src)
                .map(|r| r.derived_key)
                .unwrap_or_default();
            Ok(ImportDoc {
                schema: SCHEMA,
                command: "import",
                ok: false,
                asset: src.display().to_string(),
                dry_run: false,
                preset: preset.map(str::to_string),
                asset_id: None,
                source_hash: None,
                derived_key: key,
                meta: sidecar_if_any(src),
                report,
            })
        }
    }
}

fn doc_from_meta(
    src: &Path,
    preset: Option<&str>,
    meta: &AssetMeta,
    diagnostics: Vec<Diagnostic>,
) -> ImportDoc {
    let bytes = fs::read(src).unwrap_or_default();
    let key = hex32(&derived_key(meta, &bytes));
    let report = Report::from_diagnostics(diagnostics);
    ImportDoc {
        schema: SCHEMA,
        command: "import",
        ok: report.ok,
        asset: src.display().to_string(),
        dry_run: false,
        preset: preset.map(str::to_string),
        asset_id: Some(meta.asset_id.to_string()),
        source_hash: Some(meta.source_hash.clone()),
        derived_key: key,
        meta: Some(AssetRegistry::sidecar_path(src).display().to_string()),
        report,
    }
}

fn unknown_ext(path: &Path) -> Diagnostic {
    Diagnostic::new(
        &codes::UNKNOWN_EXT,
        format!(
            "unsupported extension '.{}' for {}",
            ext_of(path),
            path.display()
        ),
    )
    .with_asset(path.display().to_string())
}

fn sidecar_if_any(path: &Path) -> Option<String> {
    let sidecar = AssetRegistry::sidecar_path(path);
    sidecar.is_file().then(|| sidecar.display().to_string())
}

fn is_io(message: &str) -> bool {
    message.contains("does not exist")
        || message.contains("failed to read")
        || message.contains("failed to write")
}
