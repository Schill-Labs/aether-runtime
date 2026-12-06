#![warn(missing_docs)]
//! Typed diagnostics for the Aether asset pipeline (`aether.diag.v1`).
//!
//! Import, cook, and validate used to fail with a free-form `String`. A [`Diagnostic`]
//! carries a stable `AE-*` code, a severity, the asset it refers to, an optional location,
//! and a machine-readable [`Fix`]. [`CODES`](codes::CODES) is the only source of codes.
//! `docs/diag/codes.json` is generated from that table.
//!
//! JSON objects produced by `serde_json::json!` sort keys alphabetically. Structs in this
//! crate serialize fields in declaration order. Both are stable. Every key is required;
//! absent values are `null`.
//!
//! Later packages add rows to [`codes::CODES`] and call [`Diagnostic::new`]. They should
//! not invent ids. C1 wires this into import only (`import_asset_diag`).

pub mod codes;

pub use codes::{
    catalog_pretty, code_info, fix_kind, iter_codes, require_code, CodeInfo, UnknownCode,
    CATALOG_SCHEMA, CODES, GAMEREADY_CODES, IMPORT_PRESET_CODES, SOUNDBANK_CODES,
};

use serde::de::Error as DeError;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Wire schema for [`Report`] and [`Diagnostic`].
pub const SCHEMA: &str = "aether.diag.v1";

/// How serious a diagnostic is. Serialized as `error`, `warning`, or `info`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Severity {
    /// The step failed. Agents should not treat the asset as imported.
    Error,
    /// The step finished, but the asset needs attention.
    Warning,
    /// Context that does not change the result.
    Info,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        })
    }
}

/// A change an agent can apply, or show to a person when `auto` is false.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Fix {
    /// Registered kind, for example `recompute_normals`.
    #[serde(serialize_with = "ser_str")]
    pub kind: &'static str,
    /// Kind-specific arguments. An object, possibly empty.
    pub args: serde_json::Value,
    /// True when a later fixer may apply this without asking.
    pub auto: bool,
}

impl Fix {
    /// A hint with no arguments.
    pub fn new(
        kind: &'static str,
        args: serde_json::Value,
        auto: bool,
    ) -> Result<Self, UnknownCode> {
        let kind = fix_kind(kind).ok_or_else(|| UnknownCode {
            code: kind.to_string(),
        })?;
        Ok(Self { kind, args, auto })
    }
}

/// One coded finding.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Diagnostic {
    /// Registered code. See [`codes::CODES`].
    #[serde(serialize_with = "ser_str")]
    pub code: &'static str,
    /// Copied from the code's registered severity.
    pub severity: Severity,
    /// One line, for a person.
    pub message: String,
    /// Project-relative path or asset id. The caller-supplied path, not a canonicalized one.
    pub asset: Option<String>,
    /// Scene entity id when the finding is about one entity.
    pub entity: Option<u64>,
    /// Location inside the asset, such as `mesh[3].primitive[0]` or `part[0].normal`.
    pub span: Option<String>,
    /// Machine-readable hint. `None` when the code has no fix.
    pub fix: Option<Fix>,
    /// Catalog anchor for this code.
    #[serde(serialize_with = "ser_opt_str")]
    pub docs: Option<&'static str>,
}

impl Diagnostic {
    /// Build a diagnostic from a registered code. Severity, docs, and the default fix come from the table.
    pub fn new(info: &CodeInfo, message: impl Into<String>) -> Self {
        let fix = info.fix_kind.map(|kind| Fix {
            kind,
            args: serde_json::Value::Object(serde_json::Map::new()),
            auto: info.fix_auto,
        });
        Self {
            code: info.code,
            severity: info.severity,
            message: one_line(message),
            asset: None,
            entity: None,
            span: None,
            fix,
            docs: Some(info.docs),
        }
    }

    /// Set the asset path or id. An empty string clears it.
    pub fn with_asset(mut self, asset: impl Into<String>) -> Self {
        self.asset = nonempty(asset.into());
        self
    }

    /// Set the entity id.
    pub fn with_entity(mut self, entity: u64) -> Self {
        self.entity = Some(entity);
        self
    }

    /// Set the in-asset location. An empty string clears it.
    pub fn with_span(mut self, span: impl Into<String>) -> Self {
        self.span = nonempty(span.into());
        self
    }

    /// Replace the fix. `kind` must be registered on some code.
    pub fn with_fix(mut self, fix: Fix) -> Self {
        self.fix = Some(fix);
        self
    }

    /// Replace the current fix's arguments. No change when the code has no fix.
    pub fn with_fix_args(mut self, args: serde_json::Value) -> Self {
        if let Some(fix) = self.fix.as_mut() {
            fix.args = args;
        }
        self
    }

    /// The table row for [`Self::code`].
    pub fn code_info(&self) -> Option<&'static CodeInfo> {
        code_info(self.code)
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

/// A step result: coded findings plus free-form counts.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Report {
    /// Always [`SCHEMA`].
    pub schema: &'static str,
    /// False when any diagnostic is [`Severity::Error`].
    pub ok: bool,
    /// Findings in the order they were recorded.
    pub diagnostics: Vec<Diagnostic>,
    /// Counts under `errors`, `warnings`, and `infos`, plus any caller extras.
    pub stats: serde_json::Value,
}

impl Report {
    /// `ok` and `stats` are derived from `diagnostics`.
    pub fn from_diagnostics(diagnostics: Vec<Diagnostic>) -> Self {
        let ok = !diagnostics.iter().any(|d| d.severity == Severity::Error);
        Self {
            schema: SCHEMA,
            ok,
            stats: count_stats(&diagnostics),
            diagnostics,
        }
    }

    /// A report with one finding.
    pub fn single(diagnostic: Diagnostic) -> Self {
        Self::from_diagnostics(vec![diagnostic])
    }

    /// No findings.
    pub fn empty() -> Self {
        Self::from_diagnostics(Vec::new())
    }

    /// Append a finding and recompute `ok` and the count stats.
    ///
    /// This replaces `stats`. Callers that stored extra keys should write them after the last push.
    pub fn push(&mut self, diagnostic: Diagnostic) {
        self.diagnostics.push(diagnostic);
        self.ok = !self
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error);
        self.stats = count_stats(&self.diagnostics);
    }

    /// True when any diagnostic is an error.
    pub fn has_error(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
    }

    /// Error-severity findings, in record order.
    pub fn errors(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
    }

    /// Compact JSON, one document, no trailing newline.
    pub fn to_json_string(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{} ok={}", self.schema, self.ok)?;
        for diagnostic in &self.diagnostics {
            writeln!(f, "{diagnostic}")?;
        }
        Ok(())
    }
}

fn count_stats(diagnostics: &[Diagnostic]) -> serde_json::Value {
    let errors = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let warnings = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .count();
    let infos = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Info)
        .count();
    serde_json::json!({
        "errors": errors,
        "infos": infos,
        "warnings": warnings,
    })
}

fn one_line(message: impl Into<String>) -> String {
    let collapsed = message
        .into()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.is_empty() {
        "unspecified failure".to_string()
    } else {
        collapsed
    }
}

fn nonempty(value: String) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

fn ser_str<S: Serializer>(value: &&str, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(value)
}

fn ser_opt_str<S: Serializer>(
    value: &Option<&'static str>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match value {
        Some(text) => serializer.serialize_str(text),
        None => serializer.serialize_none(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FixDe {
    kind: String,
    args: serde_json::Value,
    auto: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DiagnosticDe {
    code: String,
    severity: Severity,
    message: String,
    asset: Option<String>,
    entity: Option<u64>,
    span: Option<String>,
    fix: Option<FixDe>,
    docs: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportDe {
    schema: String,
    ok: bool,
    diagnostics: Vec<Diagnostic>,
    stats: serde_json::Value,
}

impl<'de> Deserialize<'de> for Fix {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        fix_from_parts(FixDe::deserialize(deserializer)?).map_err(DeError::custom)
    }
}

impl<'de> Deserialize<'de> for Diagnostic {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = DiagnosticDe::deserialize(deserializer)?;
        let info = code_info(&raw.code)
            .ok_or_else(|| DeError::custom(format!("unregistered diagnostic code {}", raw.code)))?;
        if raw.severity != info.severity {
            return Err(DeError::custom(format!(
                "severity for {} must be {}",
                info.code, info.severity
            )));
        }
        if raw.message.is_empty() || raw.message.contains('\n') || raw.message.contains('\r') {
            return Err(DeError::custom(
                "diagnostic message must be one non-empty line",
            ));
        }
        if let Some(docs) = raw.docs.as_deref() {
            if docs != info.docs {
                return Err(DeError::custom(format!(
                    "docs for {} must be {}",
                    info.code, info.docs
                )));
            }
        }
        let fix = match raw.fix {
            None => None,
            Some(raw_fix) => Some(fix_from_parts(raw_fix).map_err(DeError::custom)?),
        };
        Ok(Self {
            code: info.code,
            severity: info.severity,
            message: raw.message,
            asset: raw.asset,
            entity: raw.entity,
            span: raw.span,
            fix,
            docs: Some(info.docs),
        })
    }
}

fn fix_from_parts(raw: FixDe) -> Result<Fix, String> {
    let kind = fix_kind(&raw.kind).ok_or_else(|| format!("unregistered fix kind {}", raw.kind))?;
    if !raw.args.is_object() && !raw.args.is_null() {
        return Err("fix.args must be an object or null".to_string());
    }
    Ok(Fix {
        kind,
        args: raw.args,
        auto: raw.auto,
    })
}

impl<'de> Deserialize<'de> for Report {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = ReportDe::deserialize(deserializer)?;
        if raw.schema != SCHEMA {
            return Err(DeError::custom(format!(
                "unsupported diagnostic schema {}",
                raw.schema
            )));
        }
        if !raw.stats.is_object() {
            return Err(DeError::custom("stats must be an object"));
        }
        let ok = !raw
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error);
        if raw.ok != ok {
            return Err(DeError::custom("ok does not match diagnostic severities"));
        }
        Ok(Self {
            schema: SCHEMA,
            ok,
            diagnostics: raw.diagnostics,
            stats: raw.stats,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes;
    use std::collections::HashSet;
    use std::path::PathBuf;

    #[test]
    fn round_trip_diagnostic_and_report() {
        let diagnostic = Diagnostic::new(&codes::BAD_ACCESSOR, "accessor 5\nis out of range")
            .with_asset("models/hero.gltf")
            .with_entity(7)
            .with_span("mesh[0].primitive[0]");
        assert_eq!(diagnostic.message, "accessor 5 is out of range");
        assert_eq!(diagnostic.severity, Severity::Error);
        assert_eq!(diagnostic.docs, Some(codes::BAD_ACCESSOR.docs));
        assert_eq!(
            diagnostic.fix.as_ref().map(|fix| fix.kind),
            Some("reexport_gltf")
        );
        assert!(!diagnostic.fix.as_ref().unwrap().auto);

        let encoded = serde_json::to_string(&diagnostic).unwrap();
        let back: Diagnostic = serde_json::from_str(&encoded).unwrap();
        assert_eq!(back, diagnostic);

        let report = Report::single(diagnostic.clone());
        assert!(!report.ok);
        assert_eq!(report.schema, SCHEMA);
        assert_eq!(report.stats["errors"], 1);
        assert_eq!(report.stats["warnings"], 0);
        let report_back: Report = serde_json::from_str(&report.to_json_string().unwrap()).unwrap();
        assert_eq!(report_back, report);

        let warning = Diagnostic::new(&codes::IMPORT_OVERRIDE, "sidecar scale hid the file scale");
        let clean = Report::single(warning);
        assert!(clean.ok);
        let clean_back: Report =
            serde_json::from_str(&serde_json::to_string(&clean).unwrap()).unwrap();
        assert_eq!(clean_back, clean);
    }

    #[test]
    fn rejects_unregistered_code_severity_docs_and_fix() {
        let ok = Diagnostic::new(&codes::DRM, "nope").with_asset("a.uasset");
        let mut value = serde_json::to_value(&ok).unwrap();
        value["code"] = serde_json::json!("AE-IMP-9999");
        assert!(serde_json::from_value::<Diagnostic>(value.clone()).is_err());

        let mut bad_sev = serde_json::to_value(&ok).unwrap();
        bad_sev["severity"] = serde_json::json!("warning");
        assert!(serde_json::from_value::<Diagnostic>(bad_sev).is_err());

        let mut bad_docs = serde_json::to_value(&ok).unwrap();
        bad_docs["docs"] = serde_json::json!("docs/nope.md");
        assert!(serde_json::from_value::<Diagnostic>(bad_docs).is_err());

        let mut bad_fix = serde_json::to_value(&ok).unwrap();
        bad_fix["fix"]["kind"] = serde_json::json!("delete_the_repo");
        assert!(serde_json::from_value::<Diagnostic>(bad_fix).is_err());

        assert!(Fix::new("delete_the_repo", serde_json::json!({}), false).is_err());
        assert!(require_code("AE-NOPE").is_err());
    }

    #[test]
    fn report_rejects_a_lying_ok_flag() {
        let report = Report::single(Diagnostic::new(&codes::UNKNOWN_EXT, "nope"));
        let mut value = serde_json::to_value(&report).unwrap();
        value["ok"] = serde_json::json!(true);
        assert!(serde_json::from_value::<Report>(value).is_err());
    }

    #[test]
    fn codes_are_unique_and_well_formed() {
        let mut seen = HashSet::new();
        for info in iter_codes() {
            assert!(seen.insert(info.code), "duplicate {}", info.code);
            let mut parts = info.code.split('-');
            assert_eq!(parts.next(), Some("AE"));
            assert!(matches!(
                parts.next(),
                Some("IMP" | "VAL" | "COOK" | "GEN" | "REF" | "LVL" | "SND")
            ));
            let number = parts.next().unwrap();
            assert_eq!(number.len(), 4);
            assert!(number.chars().all(|c| c.is_ascii_digit()));
            assert!(parts.next().is_none());
            assert_eq!(info.docs, format!("docs/diag/codes.json#{}", info.code));
            assert_ne!(info.area(), "UNK");
            assert!(!info.summary.is_empty());
            if let Some(kind) = info.fix_kind {
                assert_eq!(fix_kind(kind), Some(kind));
            }
        }
    }

    #[test]
    fn catalog_file_matches_registry() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/diag/codes.json");
        let pretty = catalog_pretty();
        if std::env::var_os("AETHER_DIAG_WRITE_CATALOG").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &pretty).unwrap();
        }
        // A Windows checkout may hold the catalog with CRLF line endings.
        let on_disk = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert_eq!(
            on_disk, pretty,
            "docs/diag/codes.json drifted; regenerate with AETHER_DIAG_WRITE_CATALOG=1"
        );
    }
}
