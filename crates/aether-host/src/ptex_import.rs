//! Material Maker `.ptex` procedural PBR material graph importer.
//!
//! Parses Material Maker's open JSON `.ptex` graph format (`nodes`, `connections`,
//! `Material` master node parameters) and maps it cleanly into Aether Engine's
//! [`aether_core::world_doc::MaterialGraphDef`].

use aether_core::world_doc::{
    MaterialEdgeDef, MaterialGraphDef, MaterialId, MaterialNodeDef, MaterialShaderModel,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

const MAX_PTEX_BYTES: u64 = 16 * 1024 * 1024; // 16 MiB safety cap
const MAX_PTEX_NODES: usize = 4096;
const MAX_PTEX_CONNECTIONS: usize = 16384;

/// Extracted PBR scalar defaults from a Material Maker master `Material` node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PtexPbrDefaults {
    pub albedo_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emission_energy: f32,
    pub depth_scale: f32,
    pub normal_strength: f32,
}

impl Default for PtexPbrDefaults {
    fn default() -> Self {
        Self {
            albedo_color: [0.8, 0.8, 0.8, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            emission_energy: 0.0,
            depth_scale: 0.05,
            normal_strength: 1.0,
        }
    }
}

/// Parsed Material Maker `.ptex` material ready for `UnifiedScene.materials`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportedPtexMaterial {
    pub name: String,
    pub graph: MaterialGraphDef,
    pub pbr_defaults: PtexPbrDefaults,
    pub node_count: usize,
    pub connection_count: usize,
    pub warnings: Vec<String>,
}

fn parse_color_param(val: &Value) -> Option<[f32; 4]> {
    if let Some(obj) = val.as_object() {
        let r = obj.get("r").and_then(Value::as_f64)? as f32;
        let g = obj.get("g").and_then(Value::as_f64)? as f32;
        let b = obj.get("b").and_then(Value::as_f64)? as f32;
        let a = obj.get("a").and_then(Value::as_f64).unwrap_or(1.0) as f32;
        if r.is_finite() && g.is_finite() && b.is_finite() && a.is_finite() {
            return Some([
                r.clamp(0.0, 1.0),
                g.clamp(0.0, 1.0),
                b.clamp(0.0, 1.0),
                a.clamp(0.0, 1.0),
            ]);
        }
    } else if let Some(arr) = val.as_array() {
        if arr.len() >= 3 {
            let r = arr[0].as_f64()? as f32;
            let g = arr[1].as_f64()? as f32;
            let b = arr[2].as_f64()? as f32;
            let a = arr.get(3).and_then(Value::as_f64).unwrap_or(1.0) as f32;
            if r.is_finite() && g.is_finite() && b.is_finite() && a.is_finite() {
                return Some([
                    r.clamp(0.0, 1.0),
                    g.clamp(0.0, 1.0),
                    b.clamp(0.0, 1.0),
                    a.clamp(0.0, 1.0),
                ]);
            }
        }
    }
    None
}

fn parse_f32_param(obj: &serde_json::Map<String, Value>, key: &str, lo: f32, hi: f32) -> Option<f32> {
    let v = obj.get(key)?.as_f64()? as f32;
    if v.is_finite() {
        Some(v.clamp(lo, hi))
    } else {
        None
    }
}

/// Parse a Material Maker `.ptex` JSON string into an [`ImportedPtexMaterial`].
pub fn parse_ptex_str(name: &str, json_text: &str) -> Result<ImportedPtexMaterial, String> {
    if json_text.len() as u64 > MAX_PTEX_BYTES {
        return Err(format!(
            "ptex input exceeds {MAX_PTEX_BYTES} byte safety cap"
        ));
    }
    let root: Value = serde_json::from_str(json_text)
        .map_err(|e| format!("invalid Material Maker .ptex JSON: {e}"))?;
    let Some(root_obj) = root.as_object() else {
        return Err("invalid .ptex document: root must be a JSON object".to_string());
    };

    let nodes_arr = root_obj
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalid .ptex document: missing 'nodes' array".to_string())?;
    if nodes_arr.is_empty() {
        return Err("invalid .ptex document: 'nodes' array is empty".to_string());
    }
    if nodes_arr.len() > MAX_PTEX_NODES {
        return Err(format!(
            ".ptex node count {} exceeds safety cap {MAX_PTEX_NODES}",
            nodes_arr.len()
        ));
    }

    let conns_arr = root_obj
        .get("connections")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if conns_arr.len() > MAX_PTEX_CONNECTIONS {
        return Err(format!(
            ".ptex connection count {} exceeds safety cap {MAX_PTEX_CONNECTIONS}",
            conns_arr.len()
        ));
    }

    let mut warnings = Vec::new();
    let mut name_to_id: HashMap<String, u32> = HashMap::with_capacity(nodes_arr.len());
    let mut graph_nodes = Vec::with_capacity(nodes_arr.len());
    let mut pbr = PtexPbrDefaults::default();
    let mut found_master = false;

    for (idx, nval) in nodes_arr.iter().enumerate() {
        let Some(nobj) = nval.as_object() else {
            warnings.push(format!("skipped non-object node at index {idx}"));
            continue;
        };
        let node_id = (idx as u32) + 1;
        let node_name = nobj
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("node")
            .to_string();
        let node_type = nobj
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("generic")
            .to_string();

        name_to_id.insert(node_name.clone(), node_id);

        let mut params_map = BTreeMap::new();
        if let Some(pobj) = nobj.get("parameters").and_then(Value::as_object) {
            for (k, v) in pobj {
                if let Some(num) = v.as_f64() {
                    if num.is_finite() {
                        params_map.insert(k.clone(), num as f32);
                    }
                } else if let Some(b) = v.as_bool() {
                    params_map.insert(k.clone(), if b { 1.0 } else { 0.0 });
                }
            }
            if node_name.eq_ignore_ascii_case("material")
                || node_type.eq_ignore_ascii_case("material")
                || node_type.eq_ignore_ascii_case("material_export")
            {
                found_master = true;
                if let Some(c) = pobj.get("albedo_color").and_then(parse_color_param) {
                    pbr.albedo_color = c;
                }
                if let Some(m) = parse_f32_param(pobj, "metallic", 0.0, 1.0) {
                    pbr.metallic = m;
                }
                if let Some(r) = parse_f32_param(pobj, "roughness", 0.0, 1.0) {
                    pbr.roughness = r;
                }
                if let Some(e) = parse_f32_param(pobj, "emission_energy", 0.0, 100.0) {
                    pbr.emission_energy = e;
                }
                if let Some(d) = parse_f32_param(pobj, "depth_scale", 0.0, 2.0) {
                    pbr.depth_scale = d;
                }
                if let Some(ns) = parse_f32_param(pobj, "normal_strength", 0.0, 4.0) {
                    pbr.normal_strength = ns;
                }
            }
        }

        graph_nodes.push(MaterialNodeDef {
            id: node_id,
            kind: format!("ptex:{node_type}"),
            params: params_map,
        });
    }

    if !found_master {
        warnings.push("no Material Maker master 'Material' node found; using PBR defaults".to_string());
    }

    let mut graph_edges = Vec::with_capacity(conns_arr.len());
    for (idx, cval) in conns_arr.iter().enumerate() {
        let Some(cobj) = cval.as_object() else {
            warnings.push(format!("skipped non-object connection at index {idx}"));
            continue;
        };
        let from_name = cobj.get("from").and_then(Value::as_str).unwrap_or("");
        let to_name = cobj.get("to").and_then(Value::as_str).unwrap_or("");
        let (Some(&from_id), Some(&to_id)) = (name_to_id.get(from_name), name_to_id.get(to_name))
        else {
            warnings.push(format!(
                "connection #{idx} references unknown node '{from_name}' -> '{to_name}'"
            ));
            continue;
        };
        let from_slot = cobj
            .get("from_port")
            .map(|v| {
                v.as_str()
                    .map(String::from)
                    .or_else(|| v.as_u64().map(|n| format!("out_{n}")))
                    .unwrap_or_else(|| "out_0".to_string())
            })
            .unwrap_or_else(|| "out_0".to_string());
        let to_slot = cobj
            .get("to_port")
            .map(|v| {
                v.as_str()
                    .map(String::from)
                    .or_else(|| v.as_u64().map(|n| format!("in_{n}")))
                    .unwrap_or_else(|| "in_0".to_string())
            })
            .unwrap_or_else(|| "in_0".to_string());

        graph_edges.push(MaterialEdgeDef {
            from_node: from_id,
            from_slot,
            to_node: to_id,
            to_slot,
        });
    }

    let safe_name = if name.trim().is_empty() {
        "ptex_material".to_string()
    } else {
        name.trim().to_string()
    };

    let graph = MaterialGraphDef {
        id: MaterialId(1),
        name: safe_name.clone(),
        preset: format!("ptex:{safe_name}"),
        shader_model: MaterialShaderModel::StandardPbr,
        base_color: pbr.albedo_color,
        metallic: pbr.metallic,
        roughness: pbr.roughness,
        emissive: [
            pbr.albedo_color[0] * pbr.emission_energy,
            pbr.albedo_color[1] * pbr.emission_energy,
            pbr.albedo_color[2] * pbr.emission_energy,
        ],
        detail_bump: pbr.normal_strength * 0.25,
        graph_nodes,
        graph_edges,
        ..MaterialGraphDef::default()
    };

    let node_count = graph.graph_nodes.len();
    let connection_count = graph.graph_edges.len();
    Ok(ImportedPtexMaterial {
        name: safe_name,
        graph,
        pbr_defaults: pbr,
        node_count,
        connection_count,
        warnings,
    })
}

/// Read and parse a Material Maker `.ptex` file from disk.
pub fn import_ptex_file(path: &Path) -> Result<ImportedPtexMaterial, String> {
    let meta = fs::metadata(path)
        .map_err(|e| format!("failed to stat .ptex '{}': {e}", path.display()))?;
    if meta.len() > MAX_PTEX_BYTES {
        return Err(format!(
            ".ptex '{}' ({} bytes) exceeds {MAX_PTEX_BYTES} byte safety cap",
            path.display(),
            meta.len()
        ));
    }
    let text = fs::read_to_string(path)
        .map_err(|e| format!("failed to read .ptex '{}': {e}", path.display()))?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ptex_material");
    parse_ptex_str(stem, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_material_maker_ptex_graph_and_extracts_pbr_defaults() {
        let ptex = r#"{
            "name": "brushed_copper",
            "nodes": [
                {
                    "name": "fbm2",
                    "type": "fbm2",
                    "parameters": { "scale_x": 8.0, "scale_y": 2.0, "folds": 1 }
                },
                {
                    "name": "Material",
                    "type": "material",
                    "parameters": {
                        "albedo_color": { "r": 0.85, "g": 0.45, "b": 0.25, "a": 1.0 },
                        "metallic": 0.92,
                        "roughness": 0.28,
                        "emission_energy": 0.0,
                        "normal_strength": 1.2
                    }
                }
            ],
            "connections": [
                { "from": "fbm2", "from_port": 0, "to": "Material", "to_port": 2 }
            ]
        }"#;
        let imported = parse_ptex_str("brushed_copper", ptex).expect("parse ptex");
        assert_eq!(imported.node_count, 2);
        assert_eq!(imported.connection_count, 1);
        assert!((imported.graph.metallic - 0.92).abs() < 1e-5);
        assert!((imported.graph.roughness - 0.28).abs() < 1e-5);
        assert!((imported.graph.base_color[0] - 0.85).abs() < 1e-5);
        assert!(imported.warnings.is_empty());
    }

    #[test]
    fn rejects_corrupt_or_empty_ptex() {
        assert!(parse_ptex_str("bad", "{not json").is_err());
        assert!(parse_ptex_str("empty", r#"{"nodes":[]}"#).is_err());
    }
}
