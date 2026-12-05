//! Plugin capabilities and the per-plugin permission set the host enforces on every call.
//!
//! A plugin declares capabilities in its manifest; the project grants a subset (default: all
//! declared). Every host function checks the calling plugin's effective set and returns
//! [`HOST_ERR_DENIED`](super::abi::HOST_ERR_DENIED) when the capability is missing. Logging is
//! the only baseline operation that needs no capability.

use std::collections::BTreeSet;
use std::fmt;

/// One permission a plugin may hold.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    WorldRead,
    WorldWrite,
    SystemsRegister,
    ToolsRegister,
    AssetsImport,
    EditorUi,
    RenderPass,
    AudioDsp,
    /// Outbound HTTP to one host (enforced by the HTTP interface, X6).
    NetHttp(String),
}

impl Capability {
    pub fn parse(text: &str) -> Result<Self, String> {
        let t = text.trim();
        if let Some(host) = t.strip_prefix("net.http:") {
            if host.is_empty() || host.contains('/') {
                return Err(format!("capability '{t}' needs a bare host name after 'net.http:'"));
            }
            return Ok(Self::NetHttp(host.to_ascii_lowercase()));
        }
        Ok(match t {
            "world.read" => Self::WorldRead,
            "world.write" => Self::WorldWrite,
            "systems.register" => Self::SystemsRegister,
            "tools.register" => Self::ToolsRegister,
            "assets.import" => Self::AssetsImport,
            "editor.ui" => Self::EditorUi,
            "render.pass" => Self::RenderPass,
            "audio.dsp" => Self::AudioDsp,
            other => {
                return Err(format!(
                    "unknown capability '{other}' (known: world.read, world.write, systems.register, \
                     tools.register, assets.import, editor.ui, render.pass, audio.dsp, net.http:<host>)"
                ))
            }
        })
    }

    pub fn as_string(&self) -> String {
        match self {
            Self::WorldRead => "world.read".into(),
            Self::WorldWrite => "world.write".into(),
            Self::SystemsRegister => "systems.register".into(),
            Self::ToolsRegister => "tools.register".into(),
            Self::AssetsImport => "assets.import".into(),
            Self::EditorUi => "editor.ui".into(),
            Self::RenderPass => "render.pass".into(),
            Self::AudioDsp => "audio.dsp".into(),
            Self::NetHttp(h) => format!("net.http:{h}"),
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_string())
    }
}

/// Legacy v1 capability bit flags (kept so ABI v1 plugins keep working).
pub mod plugin_caps {
    pub const SCENE_READ: u64 = 1 << 0;
    pub const SCENE_WRITE: u64 = 1 << 1;
    pub const RENDER_PASS: u64 = 1 << 2;
    pub const EDITOR_PANEL: u64 = 1 << 3;
    pub const MCP_TOOL: u64 = 1 << 4;
    pub const AUDIO_DSP: u64 = 1 << 5;
}

/// The set of capabilities a plugin currently holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PermissionSet(BTreeSet<Capability>);

impl PermissionSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_strings<S: AsRef<str>>(items: &[S]) -> Result<Self, String> {
        let mut set = BTreeSet::new();
        for i in items {
            set.insert(Capability::parse(i.as_ref())?);
        }
        Ok(Self(set))
    }

    /// Map the legacy v1 bitmask to capabilities.
    pub fn from_legacy_mask(mask: u64) -> Self {
        let mut set = BTreeSet::new();
        for (bit, cap) in [
            (plugin_caps::SCENE_READ, Capability::WorldRead),
            (plugin_caps::SCENE_WRITE, Capability::WorldWrite),
            (plugin_caps::RENDER_PASS, Capability::RenderPass),
            (plugin_caps::EDITOR_PANEL, Capability::EditorUi),
            (plugin_caps::MCP_TOOL, Capability::ToolsRegister),
            (plugin_caps::AUDIO_DSP, Capability::AudioDsp),
        ] {
            if mask & bit != 0 {
                set.insert(cap);
            }
        }
        Self(set)
    }

    pub fn to_legacy_mask(&self) -> u64 {
        let mut mask = 0;
        for c in &self.0 {
            mask |= match c {
                Capability::WorldRead => plugin_caps::SCENE_READ,
                Capability::WorldWrite => plugin_caps::SCENE_WRITE,
                Capability::RenderPass => plugin_caps::RENDER_PASS,
                Capability::EditorUi => plugin_caps::EDITOR_PANEL,
                Capability::ToolsRegister => plugin_caps::MCP_TOOL,
                Capability::AudioDsp => plugin_caps::AUDIO_DSP,
                _ => 0,
            };
        }
        mask
    }

    pub fn allows(&self, cap: &Capability) -> bool {
        self.0.contains(cap)
    }

    pub fn insert(&mut self, cap: Capability) {
        self.0.insert(cap);
    }

    /// Capabilities present in both sets (declared AND granted).
    pub fn intersect(&self, other: &Self) -> Self {
        Self(self.0.intersection(&other.0).cloned().collect())
    }

    pub fn to_strings(&self) -> Vec<String> {
        self.0.iter().map(Capability::as_string).collect()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_round_trip_and_unknown_rejected() {
        let set = PermissionSet::from_strings(&["world.read", "net.http:Tiles.Example.org"]).unwrap();
        assert!(set.allows(&Capability::WorldRead));
        assert!(!set.allows(&Capability::WorldWrite));
        assert_eq!(set.to_strings(), vec!["world.read", "net.http:tiles.example.org"]);
        assert!(Capability::parse("world.destroy").unwrap_err().contains("unknown capability"));
        assert!(Capability::parse("net.http:a/b").is_err());
    }

    #[test]
    fn legacy_mask_round_trip() {
        let set = PermissionSet::from_legacy_mask(plugin_caps::SCENE_READ | plugin_caps::MCP_TOOL);
        assert!(set.allows(&Capability::WorldRead) && set.allows(&Capability::ToolsRegister));
        assert_eq!(set.to_legacy_mask(), plugin_caps::SCENE_READ | plugin_caps::MCP_TOOL);
    }

    #[test]
    fn intersect_is_declared_and_granted() {
        let declared = PermissionSet::from_strings(&["world.read", "world.write"]).unwrap();
        let granted = PermissionSet::from_strings(&["world.read"]).unwrap();
        let eff = declared.intersect(&granted);
        assert!(eff.allows(&Capability::WorldRead) && !eff.allows(&Capability::WorldWrite));
    }
}
