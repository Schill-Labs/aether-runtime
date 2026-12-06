//! Programmatic access to the canonical JSON Schema (Draft 2020-12) for `aether.vfx.v1`.

/// Raw JSON Schema text mirrored in `docs/vfx/vfx.schema.json`.
pub const VFX_SCHEMA_JSON_STR: &str = include_str!("../../../docs/vfx/vfx.schema.json");

/// Returns the parsed JSON Schema document describing `aether.vfx.v1` assets.
pub fn json_schema_v1() -> serde_json::Value {
    serde_json::from_str(VFX_SCHEMA_JSON_STR).expect("embedded docs/vfx/vfx.schema.json is valid")
}

/// Pretty-printed canonical JSON Schema string with trailing newline.
pub fn json_schema_v1_pretty() -> String {
    let mut s = serde_json::to_string_pretty(&json_schema_v1()).expect("vfx json schema");
    s.push('\n');
    s
}
