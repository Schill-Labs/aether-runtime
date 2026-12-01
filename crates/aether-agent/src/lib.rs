//! Compact agent protocol types — parity target for `/agent/tools.json`.

use schemars::{schema_for, JsonSchema};
use serde::{Deserialize, Serialize};

pub const PROTOCOL: &str = "aether.agent.v1";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ObserveArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: u32,
    #[serde(default)]
    pub compact: bool,
}

fn default_limit() -> u32 {
    16
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SpawnArgs {
    pub kind: SpawnKind,
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default)]
    pub z: f32,
    #[serde(default = "default_scale")]
    pub scale: f32,
}

fn default_scale() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpawnKind {
    Monolith,
    Crystal,
    Orb,
    Tower,
    Knot,
    Spire,
    Arch,
    Drone,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlanStep {
    pub tool: String,
    #[serde(default)]
    pub args: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RunPlanArgs {
    pub goal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<PlanStep>>,
}

/// Emit JSON Schema for a core tool arg — smoke for schema parity.
pub fn observe_schema_json() -> String {
    let schema = schema_for!(ObserveArgs);
    serde_json::to_string_pretty(&schema).expect("schema serialize")
}

pub fn spawn_schema_json() -> String {
    let schema = schema_for!(SpawnArgs);
    serde_json::to_string_pretty(&schema).expect("schema serialize")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observe_roundtrip() {
        let a = ObserveArgs {
            tag: Some("prop".into()),
            limit: 8,
            compact: true,
        };
        let v = serde_json::to_value(&a).unwrap();
        let b: ObserveArgs = serde_json::from_value(v).unwrap();
        assert!(b.compact);
        assert_eq!(b.limit, 8);
    }

    #[test]
    fn schemas_nonempty() {
        assert!(observe_schema_json().contains("ObserveArgs"));
        assert!(spawn_schema_json().contains("SpawnKind"));
    }
}
