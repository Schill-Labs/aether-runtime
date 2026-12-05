//! The plugin manifest (`aether-plugin.json`): a text, diffable description of one plugin.
//!
//! One manifest format serves all tiers (static first-party, native C-ABI, and the later sandbox
//! tier). It carries identity, version, engine compatibility, dependencies with version
//! constraints, declared capabilities, per-target/per-OS module gating and entry points.

use super::perms::PermissionSet;
use super::semver::{Version, VersionReq};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// File name of a plugin manifest inside a plugin folder.
pub const MANIFEST_FILE: &str = "aether-plugin.json";

/// Version of the engine as seen by plugin `engine` ranges.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Implementation tier of a plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PluginKind {
    /// Compiled into the engine, implements [`super::AetherPlugin`].
    Static,
    /// Shared library behind the versioned C ABI.
    Native,
    /// Sandboxed script plugin (X2; the registry only reserves the slot).
    Luau,
    /// Content only (assets), no code.
    Content,
}

impl PluginKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::Native => "native",
            Self::Luau => "luau",
            Self::Content => "content",
        }
    }
}

/// Where a module may run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ModuleKind {
    /// Everywhere (editor, shipped client, dedicated server).
    Runtime,
    /// Editor only.
    Editor,
    /// Dedicated server (and the editor, for play-in-editor).
    Server,
    /// Client (and the editor).
    Client,
    /// Editor-side tooling (importers, exporters).
    Tool,
}

/// The program a plugin is loaded into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginTarget {
    Editor,
    Client,
    DedicatedServer,
}

impl PluginTarget {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Editor => "editor",
            Self::Client => "client",
            Self::DedicatedServer => "dedicated_server",
        }
    }
}

impl ModuleKind {
    /// Whether a module of this kind is loaded into `target`.
    pub fn loads_on(self, target: PluginTarget) -> bool {
        match self {
            Self::Runtime => true,
            Self::Editor | Self::Tool => target == PluginTarget::Editor,
            Self::Client => matches!(target, PluginTarget::Editor | PluginTarget::Client),
            Self::Server => matches!(target, PluginTarget::Editor | PluginTarget::DedicatedServer),
        }
    }
}

/// OS name used in manifests (`windows`, `linux`, `macos`, `android`, `ios`, `web`).
pub fn current_os() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "ios") {
        "ios"
    } else if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_family = "wasm") {
        "web"
    } else {
        "linux"
    }
}

/// Platform file extension of a native plugin library.
pub fn native_lib_extension(os: &str) -> &'static str {
    match os {
        "windows" => "dll",
        "macos" | "ios" => "dylib",
        _ => "so",
    }
}

const KNOWN_OS: [&str; 6] = ["windows", "linux", "macos", "android", "ios", "web"];

/// One loadable module of a plugin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ModuleDecl {
    pub name: String,
    pub kind: ModuleKind,
    /// Operating systems this module supports; empty means all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub platforms: Vec<String>,
    /// Library path relative to the plugin folder, without extension. `{platform}` is replaced by
    /// the OS name and the OS library extension is appended (`bin/{platform}/tilemap` ->
    /// `bin/windows/tilemap.dll`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
}

impl ModuleDecl {
    pub fn supports_os(&self, os: &str) -> bool {
        self.platforms.is_empty() || self.platforms.iter().any(|p| p == os)
    }

    /// Resolved library file name relative to the plugin folder for `os`.
    pub fn library_path(&self, os: &str) -> Option<String> {
        let entry = self.entry.as_ref()?;
        let base = entry.replace("{platform}", os);
        let ext = native_lib_extension(os);
        if base.rsplit('/').next().is_some_and(|f| f.contains('.')) {
            Some(base)
        } else {
            Some(format!("{base}.{ext}"))
        }
    }
}

/// A dependency: `"^1.0"` or `{ "version": "^2", "optional": true }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum DepSpec {
    Simple(String),
    Detailed {
        version: String,
        #[serde(default)]
        optional: bool,
    },
}

impl DepSpec {
    pub fn version_text(&self) -> &str {
        match self {
            Self::Simple(v) => v,
            Self::Detailed { version, .. } => version,
        }
    }

    pub fn optional(&self) -> bool {
        matches!(self, Self::Detailed { optional: true, .. })
    }
}

/// What the plugin promises to contribute (shown before it is activated).
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Contributes {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agent_tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub systems: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub importers: Vec<String>,
    /// Contribution kinds owned by the sandbox/contribution-point package (X2) are kept verbatim.
    #[serde(flatten)]
    pub other: BTreeMap<String, serde_json::Value>,
}

/// The parsed `aether-plugin.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PluginManifest {
    pub id: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// Engine version range this plugin works with.
    #[serde(default = "default_engine")]
    pub engine: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    pub kind: PluginKind,
    /// Native ABI revision the binary was built for (default 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abi: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modules: Vec<ModuleDecl>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dependencies: BTreeMap<String, DepSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub activation: Vec<String>,
    #[serde(default)]
    pub contributes: Contributes,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub content: Vec<String>,
    /// Package file list with SHA-256 digests (signed packages), relative to the plugin folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_sha256: Option<String>,
    /// Detached signature file, relative to the plugin folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
}

fn default_engine() -> String {
    "*".to_string()
}

impl PluginManifest {
    /// Minimal manifest for a static first-party plugin.
    pub fn new_static(id: &str, version: &str) -> Self {
        Self {
            id: id.to_string(),
            version: version.to_string(),
            display_name: None,
            engine: default_engine(),
            license: None,
            authors: Vec::new(),
            kind: PluginKind::Static,
            abi: None,
            modules: vec![ModuleDecl {
                name: "runtime".to_string(),
                kind: ModuleKind::Runtime,
                platforms: Vec::new(),
                entry: None,
            }],
            dependencies: BTreeMap::new(),
            capabilities: Vec::new(),
            activation: Vec::new(),
            contributes: Contributes::default(),
            content: Vec::new(),
            files_sha256: None,
            signature: None,
        }
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        let m: Self = serde_json::from_str(text).map_err(|e| format!("invalid plugin manifest: {e}"))?;
        m.validate()?;
        Ok(m)
    }

    pub fn to_json_pretty(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn parsed_version(&self) -> Result<Version, String> {
        Version::parse(&self.version).map_err(|e| format!("plugin '{}': {e}", self.id))
    }

    pub fn engine_req(&self) -> Result<VersionReq, String> {
        VersionReq::parse(&self.engine).map_err(|e| format!("plugin '{}' engine range: {e}", self.id))
    }

    /// Declared capabilities as a permission set.
    pub fn declared_permissions(&self) -> Result<PermissionSet, String> {
        PermissionSet::from_strings(&self.capabilities).map_err(|e| format!("plugin '{}': {e}", self.id))
    }

    /// Dependencies as `(id, range, optional)`.
    pub fn parsed_dependencies(&self) -> Result<Vec<(String, VersionReq, bool)>, String> {
        self.dependencies
            .iter()
            .map(|(id, spec)| {
                let req = VersionReq::parse(spec.version_text())
                    .map_err(|e| format!("plugin '{}' dependency '{id}': {e}", self.id))?;
                Ok((id.clone(), req, spec.optional()))
            })
            .collect()
    }

    /// Modules loaded for `target` on `os`.
    pub fn modules_for(&self, target: PluginTarget, os: &str) -> Vec<&ModuleDecl> {
        self.modules
            .iter()
            .filter(|m| m.kind.loads_on(target) && m.supports_os(os))
            .collect()
    }

    /// Check the manifest is self-consistent; all errors name the plugin id.
    pub fn validate(&self) -> Result<(), String> {
        let id = &self.id;
        if id.is_empty()
            || id.len() > 128
            || !id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
            || id.starts_with('.')
            || id.contains("..")
        {
            return Err(format!(
                "plugin id '{id}' must be 1-128 chars of [a-z0-9._-] and not start with '.'"
            ));
        }
        self.parsed_version()?;
        self.engine_req()?;
        self.declared_permissions()?;
        self.parsed_dependencies()?;
        if self.dependencies.contains_key(id) {
            return Err(format!("plugin '{id}' depends on itself"));
        }
        if let Some(abi) = self.abi {
            if !(1..=2).contains(&abi) {
                return Err(format!("plugin '{id}' targets unsupported native ABI v{abi} (host supports v1-v2)"));
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        for m in &self.modules {
            if m.name.is_empty() || !seen.insert(m.name.clone()) {
                return Err(format!("plugin '{id}' has an empty or duplicate module name '{}'", m.name));
            }
            if let Some(bad) = m.platforms.iter().find(|p| !KNOWN_OS.contains(&p.as_str())) {
                return Err(format!(
                    "plugin '{id}' module '{}' names unknown platform '{bad}' (known: {})",
                    m.name,
                    KNOWN_OS.join(", ")
                ));
            }
            if let Some(entry) = &m.entry {
                if entry.contains("..") || entry.starts_with('/') || entry.contains(':') || entry.starts_with('\\') {
                    return Err(format!(
                        "plugin '{id}' module '{}' entry '{entry}' must be a relative path inside the plugin folder",
                        m.name
                    ));
                }
            }
        }
        if self.kind == PluginKind::Native && !self.modules.iter().any(|m| m.entry.is_some()) {
            return Err(format!("native plugin '{id}' needs at least one module with an `entry`"));
        }
        Ok(())
    }
}

/// JSON Schema of the manifest (for editors and CI validation).
pub fn manifest_schema_json() -> String {
    serde_json::to_string_pretty(&schemars::schema_for!(PluginManifest)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "id": "com.example.tilemap-extras", "version": "1.4.0", "display_name": "Tilemap Extras",
      "engine": ">=0.1, <0.3", "kind": "native",
      "modules": [
        {"name": "runtime", "kind": "runtime", "platforms": ["windows", "linux"], "entry": "bin/{platform}/tilemap"},
        {"name": "editor", "kind": "editor", "entry": "bin/{platform}/tilemap_editor"}
      ],
      "dependencies": {"aether.2d": "^1.0", "com.example.rules": {"version": "^2", "optional": true}},
      "capabilities": ["world.read", "assets.import", "net.http:tiles.example.org"],
      "contributes": {"agent_tools": ["tilemap.paint"], "inspectors": []}
    }"#;

    #[test]
    fn parses_validates_and_round_trips() {
        let m = PluginManifest::from_json(SAMPLE).unwrap();
        assert_eq!(m.parsed_dependencies().unwrap().len(), 2);
        assert!(m.parsed_dependencies().unwrap().iter().any(|(id, _, opt)| id == "com.example.rules" && *opt));
        assert!(m.contributes.other.contains_key("inspectors"));
        let again = PluginManifest::from_json(&m.to_json_pretty()).unwrap();
        assert_eq!(m, again);
    }

    #[test]
    fn target_and_os_gating_pick_modules() {
        let m = PluginManifest::from_json(SAMPLE).unwrap();
        let editor = m.modules_for(PluginTarget::Editor, "windows");
        assert_eq!(editor.len(), 2);
        let client = m.modules_for(PluginTarget::Client, "windows");
        assert_eq!(client.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), vec!["runtime"]);
        assert!(m.modules_for(PluginTarget::DedicatedServer, "macos").is_empty());
        assert_eq!(client[0].library_path("windows").unwrap(), "bin/windows/tilemap.dll");
        assert_eq!(client[0].library_path("linux").unwrap(), "bin/linux/tilemap.so");
    }

    #[test]
    fn validation_errors_name_the_plugin() {
        let bad_id = SAMPLE.replace("com.example.tilemap-extras", "Bad Id");
        assert!(PluginManifest::from_json(&bad_id).unwrap_err().contains("Bad Id"));
        let bad_cap = SAMPLE.replace("world.read", "world.explode");
        assert!(PluginManifest::from_json(&bad_cap).unwrap_err().contains("unknown capability"));
        let bad_ver = SAMPLE.replace("1.4.0", "1.4");
        assert!(PluginManifest::from_json(&bad_ver).unwrap_err().contains("major.minor.patch"));
        let escape = SAMPLE.replace("bin/{platform}/tilemap\"", "../evil\"");
        assert!(PluginManifest::from_json(&escape).unwrap_err().contains("relative path"));
    }

    #[test]
    fn schema_is_generated() {
        let s = manifest_schema_json();
        assert!(s.contains("\"capabilities\"") && s.contains("\"dependencies\""));
    }
}
