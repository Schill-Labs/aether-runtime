//! Versioned JSON HUD layout documents (`aether.hud.v1`) with `aether-diag` parse errors.

use aether_diag::{codes, Diagnostic, Report};
use serde::{Deserialize, Serialize};

use crate::binding::DataStore;
use crate::interaction::InputBindingMap;
use crate::text::LocTable;
use crate::theme::ThemeSheet;
use crate::types::{AspectMode, SafeAreaConfig, ScaleMode};
use crate::widgets::{WidgetKind, WidgetNode};

/// Current wire schema identifier for HUD JSON documents.
pub const HUD_SCHEMA: &str = "aether.hud.v1";

/// Current schema integer version supported by this crate.
pub const HUD_SCHEMA_VERSION: u32 = 1;

fn default_schema() -> String {
    HUD_SCHEMA.to_string()
}

fn default_version() -> u32 {
    HUD_SCHEMA_VERSION
}

/// Top-level versioned JSON document describing an entire in-game HUD or menu screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HudDocument {
    /// Wire schema id (must be [`HUD_SCHEMA`]).
    #[serde(default = "default_schema")]
    pub schema: String,
    /// Schema integer version (`1` supported; newer versions emit `AE-HUD-0002`).
    #[serde(default = "default_version")]
    pub schema_version: u32,
    /// Human-readable HUD name (e.g. `"action_combat_hud"`, `"racing_hud"`).
    pub name: String,
    /// DPI and resolution scaling rule.
    #[serde(default)]
    pub scale_mode: ScaleMode,
    /// Aspect-ratio handling mode (`Stretch`, `ClampAspect`, `Letterbox`).
    #[serde(default)]
    pub aspect_mode: AspectMode,
    /// Safe-area overscan/cutout configuration.
    #[serde(default)]
    pub safe_area: SafeAreaConfig,
    /// Theme tokens and style classes referenced by widgets in `root`.
    #[serde(default)]
    pub theme: ThemeSheet,
    /// Optional embedded localisation table (can be overridden/extended at runtime).
    #[serde(default)]
    pub locale: LocTable,
    /// Optional initial/default data store values (doubles as binding schema for validation).
    #[serde(default)]
    pub initial_data: DataStore,
    /// Optional input bindings and per-device button prompt labels.
    #[serde(default)]
    pub input_map: InputBindingMap,
    /// Root widget container (typically a `Panel` with `FullRect` anchors).
    pub root: WidgetNode,
}

impl HudDocument {
    /// Create a minimal valid HUD document with a full-screen transparent root panel.
    pub fn new(name: impl Into<String>) -> Self {
        let mut root = WidgetNode::new("root", WidgetKind::Panel);
        root.layout.anchor_preset = Some(crate::types::AnchorPreset::FullRect);
        root.layout.respect_safe_area = false;
        Self {
            schema: HUD_SCHEMA.to_string(),
            schema_version: HUD_SCHEMA_VERSION,
            name: name.into(),
            scale_mode: ScaleMode::default(),
            aspect_mode: AspectMode::default(),
            safe_area: SafeAreaConfig::default(),
            theme: ThemeSheet::default(),
            locale: LocTable::default(),
            initial_data: DataStore::default(),
            input_map: InputBindingMap::default(),
            root,
        }
    }

    /// Deserialize a [`HudDocument`] from JSON, returning coded `aether-diag` diagnostics on error.
    pub fn from_json_str(json: &str, asset_path: Option<&str>) -> Result<Self, Report> {
        // Peek schema version before full deserialization so newer schema versions report AE-HUD-0002
        // even if they add new fields unknown to v1.
        let raw: serde_json::Value = match serde_json::from_str(json) {
            Ok(v) => v,
            Err(err) => {
                let mut diag = Diagnostic::new(
                    &codes::HUD_PARSE,
                    format!("failed to parse HUD JSON: {err}"),
                );
                if let Some(a) = asset_path {
                    diag = diag.with_asset(a);
                }
                return Err(Report::single(diag));
            }
        };

        if let Some(ver) = raw.get("schema_version").and_then(|v| v.as_u64()) {
            if ver == 0 || ver > u64::from(HUD_SCHEMA_VERSION) {
                let mut diag = Diagnostic::new(
                    &codes::HUD_UNSUPPORTED_VERSION,
                    format!(
                        "unsupported HUD schema_version {ver} (supported: 1..={HUD_SCHEMA_VERSION})"
                    ),
                );
                if let Some(a) = asset_path {
                    diag = diag.with_asset(a);
                }
                return Err(Report::single(diag));
            }
        }

        if let Some(schema) = raw.get("schema").and_then(|v| v.as_str()) {
            if schema != HUD_SCHEMA {
                let mut diag = Diagnostic::new(
                    &codes::HUD_UNSUPPORTED_VERSION,
                    format!("unsupported HUD schema '{schema}' (expected '{HUD_SCHEMA}')"),
                );
                if let Some(a) = asset_path {
                    diag = diag.with_asset(a);
                }
                return Err(Report::single(diag));
            }
        }

        match serde_json::from_value::<HudDocument>(raw) {
            Ok(doc) => Ok(doc),
            Err(err) => {
                let mut diag = Diagnostic::new(
                    &codes::HUD_PARSE,
                    format!("HUD document schema mismatch: {err}"),
                );
                if let Some(a) = asset_path {
                    diag = diag.with_asset(a);
                }
                Err(Report::single(diag))
            }
        }
    }

    /// Serialize this document to deterministic pretty JSON.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        let mut s = serde_json::to_string_pretty(self)?;
        s.push('\n');
        Ok(s)
    }
}
