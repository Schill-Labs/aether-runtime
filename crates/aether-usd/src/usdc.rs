//! Pure-Rust OpenUSD Crate (`.usdc` binary) reader for versions 0.4.0 through 0.10.x.
//!
//! Reads the bootstrap header, table of contents, `TOKENS`, `STRINGS`, `FIELDS`, `FIELDSETS`,
//! `PATHS`, and `SPECS` sections, including `TfFastCompression` LZ4 blocks,
//! `Usd_IntegerCompression` (32-bit and 64-bit delta + 2-bit code streams), and compressed
//! floating-point arrays (`'i'` integral and `'t'` lookup-table encodings).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use crate::layer::{
    AssetRef, AttrSpec, Interpolation, Layer, ListOp, PrimSpec, PropertySpec, RelSpec, Specifier,
    SubLayer, UpAxis, Value,
};
use crate::UsdError;

pub(crate) const USDC_MAGIC: &[u8; 8] = b"PXR-USDC";
const MAX_SECTIONS: usize = 64;
const MAX_ELEMENTS: usize = 32 * 1024 * 1024;
const MAX_DECOMPRESSED_BYTES: usize = 256 * 1024 * 1024;

// ValueRep bit layout (64-bit).
const IS_ARRAY_BIT: u64 = 1u64 << 63;
const IS_INLINED_BIT: u64 = 1u64 << 62;
const IS_COMPRESSED_BIT: u64 = 1u64 << 61;
const PAYLOAD_MASK: u64 = (1u64 << 48) - 1;

// OpenUSD crateDataTypes.h TypeEnum discriminants.
const TY_BOOL: u8 = 1;
const TY_UCHAR: u8 = 2;
const TY_INT: u8 = 3;
const TY_UINT: u8 = 4;
const TY_INT64: u8 = 5;
const TY_UINT64: u8 = 6;
const TY_HALF: u8 = 7;
const TY_FLOAT: u8 = 8;
const TY_DOUBLE: u8 = 9;
const TY_STRING: u8 = 10;
const TY_TOKEN: u8 = 11;
const TY_ASSET: u8 = 12;
const TY_MATRIX2D: u8 = 13;
const TY_MATRIX3D: u8 = 14;
const TY_MATRIX4D: u8 = 15;
const TY_QUATD: u8 = 16;
const TY_QUATF: u8 = 17;
const TY_QUATH: u8 = 18;
const TY_VEC2D: u8 = 19;
const TY_VEC2F: u8 = 20;
const TY_VEC2H: u8 = 21;
const TY_VEC2I: u8 = 22;
const TY_VEC3D: u8 = 23;
const TY_VEC3F: u8 = 24;
const TY_VEC3H: u8 = 25;
const TY_VEC3I: u8 = 26;
const TY_VEC4D: u8 = 27;
const TY_VEC4F: u8 = 28;
const TY_VEC4H: u8 = 29;
const TY_VEC4I: u8 = 30;
const TY_DICTIONARY: u8 = 31;
const TY_TOKEN_LIST_OP: u8 = 32;
const TY_STRING_LIST_OP: u8 = 33;
const TY_PATH_LIST_OP: u8 = 34;
const TY_REFERENCE_LIST_OP: u8 = 35;
const TY_INT_LIST_OP: u8 = 36;
const TY_INT64_LIST_OP: u8 = 37;
const TY_UINT_LIST_OP: u8 = 38;
const TY_UINT64_LIST_OP: u8 = 39;
const TY_PATH_VECTOR: u8 = 40;
const TY_TOKEN_VECTOR: u8 = 41;
const TY_SPECIFIER: u8 = 42;
const TY_PERMISSION: u8 = 43;
const TY_VARIABILITY: u8 = 44;
const TY_VARIANT_SELECTION_MAP: u8 = 45;
const TY_TIME_SAMPLES: u8 = 46;
const TY_PAYLOAD: u8 = 47;
const TY_DOUBLE_VECTOR: u8 = 48;
const TY_LAYER_OFFSET_VECTOR: u8 = 49;
const TY_STRING_VECTOR: u8 = 50;
const TY_VALUE_BLOCK: u8 = 51;
const TY_PAYLOAD_LIST_OP: u8 = 57;

// SdfSpecType enum values.
const SPEC_ATTRIBUTE: u32 = 1;
const SPEC_PRIM: u32 = 6;
const SPEC_PSEUDO_ROOT: u32 = 7;
const SPEC_RELATIONSHIP: u32 = 8;

/// Parse a binary USDC crate byte buffer into a [`Layer`].
pub fn parse_usdc(bytes: &[u8], source_path: Option<PathBuf>) -> Result<Layer, UsdError> {
    if bytes.len() < 88 || &bytes[0..8] != USDC_MAGIC {
        return Err(UsdError::NotUsd(
            "not a binary USDC crate file (missing PXR-USDC magic)".into(),
        ));
    }

    let version = (bytes[8], bytes[9], bytes[10]);
    if version.0 != 0 || version.1 > 12 {
        return Err(UsdError::Unsupported(format!(
            "unsupported USDC crate version {}.{}.{}",
            version.0, version.1, version.2
        )));
    }
    let toc_offset = read_i64_at(bytes, 16)?;
    if toc_offset < 88 || (toc_offset as usize) >= bytes.len() {
        return Err(UsdError::Corrupt(format!(
            "invalid USDC TOC offset {toc_offset}"
        )));
    }

    let mut cur = Cursor::new(bytes, toc_offset as usize);
    let num_sections = cur.read_u64()? as usize;
    if num_sections > MAX_SECTIONS {
        return Err(UsdError::Corrupt(format!(
            "USDC section count {num_sections} exceeds limit"
        )));
    }
    let mut sections: HashMap<String, (usize, usize)> = HashMap::with_capacity(num_sections);
    for _ in 0..num_sections {
        let name_raw = cur.read_bytes(16)?;
        let nul = name_raw.iter().position(|&b| b == 0).unwrap_or(16);
        let name = String::from_utf8_lossy(&name_raw[..nul]).into_owned();
        let start = cur.read_i64()?;
        let size = cur.read_i64()?;
        if start < 0 || size < 0 {
            return Err(UsdError::Corrupt(format!(
                "negative section bounds for '{name}'"
            )));
        }
        let start_u = start as usize;
        let size_u = size as usize;
        let end_u = start_u
            .checked_add(size_u)
            .ok_or_else(|| UsdError::Corrupt(format!("section '{name}' range overflow")))?;
        if end_u > bytes.len() {
            return Err(UsdError::Truncated(format!(
                "USDC section '{name}' extends past EOF ({end_u} > {})",
                bytes.len()
            )));
        }
        sections.insert(name, (start_u, size_u));
    }

    let compressed_tables = version >= (0, 4, 0);
    let tokens = read_tokens(bytes, &sections, compressed_tables)?;
    let strings = read_strings(bytes, &sections, &tokens)?;
    let fields = read_fields(bytes, &sections, compressed_tables)?;
    let fieldsets = read_fieldsets(bytes, &sections, compressed_tables)?;
    let paths = read_paths(bytes, &sections, &tokens, compressed_tables)?;
    let specs = read_specs(bytes, &sections, compressed_tables)?;

    let source_dir = source_path
        .as_ref()
        .and_then(|p| p.parent())
        .map(PathBuf::from);
    let reader = CrateReader {
        bytes,
        version,
        tokens,
        strings,
        fields,
        fieldsets,
        paths,
        source_dir,
    };

    reader.build_layer(source_path, &specs)
}

#[derive(Clone, Copy, Debug)]
struct Field {
    token_index: u32,
    rep: u64,
}

#[derive(Clone, Copy, Debug)]
struct Spec {
    path_index: u32,
    fieldset_index: u32,
    spec_type: u32,
}

struct CrateReader<'a> {
    bytes: &'a [u8],
    version: (u8, u8, u8),
    tokens: Vec<String>,
    strings: Vec<String>,
    fields: Vec<Field>,
    fieldsets: Vec<u32>,
    paths: Vec<String>,
    source_dir: Option<PathBuf>,
}

#[derive(Clone, Debug)]
enum DecodedField {
    Value(Value),
    Specifier(Specifier),
    Variability(bool),
    PathListOp(ListOp<String>),
    RefListOp(ListOp<AssetRef>),
    VariantSelections(BTreeMap<String, String>),
    TimeSamples(Vec<(f64, Value)>),
    Payload(AssetRef),
    Unsupported,
}

impl<'a> CrateReader<'a> {
    fn token(&self, idx: u32) -> Option<&str> {
        self.tokens.get(idx as usize).map(String::as_str)
    }

    fn string(&self, idx: u32) -> Option<&str> {
        self.strings.get(idx as usize).map(String::as_str)
    }

    fn path(&self, idx: u32) -> Option<&str> {
        self.paths.get(idx as usize).map(String::as_str)
    }

    fn iter_fieldset(&self, start_idx: u32) -> Vec<Field> {
        let mut out = Vec::new();
        let mut i = start_idx as usize;
        while i < self.fieldsets.len() {
            let fi = self.fieldsets[i];
            if fi == u32::MAX {
                break;
            }
            if let Some(&f) = self.fields.get(fi as usize) {
                out.push(f);
            }
            i += 1;
        }
        out
    }

    fn build_layer(&self, source_path: Option<PathBuf>, specs: &[Spec]) -> Result<Layer, UsdError> {
        let mut layer = Layer {
            source_path,
            ..Layer::default()
        };
        let mut child_orders: HashMap<String, Vec<String>> = HashMap::new();

        // First pass: pseudo-root and prim specs.
        for spec in specs {
            let Some(path) = self.path(spec.path_index) else {
                continue;
            };
            let fields = self.iter_fieldset(spec.fieldset_index);
            match spec.spec_type {
                SPEC_PSEUDO_ROOT => {
                    for f in fields {
                        let Some(key) = self.token(f.token_index) else {
                            continue;
                        };
                        let decoded = self.decode_rep(f.rep, 0)?;
                        match key {
                            "upAxis" => {
                                if let DecodedField::Value(v) = decoded {
                                    if let Some(s) = v.as_str() {
                                        layer.up_axis = UpAxis::parse(s);
                                    }
                                }
                            }
                            "metersPerUnit" => {
                                if let DecodedField::Value(v) = decoded {
                                    if let Some(m) = v.as_f64() {
                                        if m.is_finite() && m > 0.0 {
                                            layer.meters_per_unit = Some(m);
                                        }
                                    }
                                }
                            }
                            "defaultPrim" => {
                                if let DecodedField::Value(v) = decoded {
                                    layer.default_prim = v.as_str().map(str::to_string);
                                }
                            }
                            "startTimeCode" => {
                                if let DecodedField::Value(v) = decoded {
                                    layer.start_time_code = v.as_f64();
                                }
                            }
                            "endTimeCode" => {
                                if let DecodedField::Value(v) = decoded {
                                    layer.end_time_code = v.as_f64();
                                }
                            }
                            "timeCodesPerSecond" => {
                                if let DecodedField::Value(v) = decoded {
                                    layer.time_codes_per_second = v.as_f64();
                                }
                            }
                            "framesPerSecond" => {
                                if let DecodedField::Value(v) = decoded {
                                    layer.frames_per_second = v.as_f64();
                                }
                            }
                            "subLayers" => {
                                if let DecodedField::Value(v) = decoded {
                                    if let Some(list) = v.to_string_vec() {
                                        layer.sub_layers = list
                                            .into_iter()
                                            .map(|asset_path| SubLayer {
                                                asset_path,
                                                offset: 0.0,
                                                scale: 1.0,
                                            })
                                            .collect();
                                    }
                                }
                            }
                            "primChildren" => {
                                if let DecodedField::Value(v) = decoded {
                                    if let Some(list) = v.to_string_vec() {
                                        child_orders.insert("/".to_string(), list);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                SPEC_PRIM => {
                    // Skip variant-path prim specs `{set=val}` in the basic path map.
                    if path.contains('{') {
                        continue;
                    }
                    let Some(prim) = layer.ensure_prim_mut(path) else {
                        continue;
                    };
                    prim.source_dir = self.source_dir.clone();
                    for f in fields {
                        let Some(key) = self.token(f.token_index) else {
                            continue;
                        };
                        let decoded = self.decode_rep(f.rep, 0)?;
                        match key {
                            "specifier" => {
                                if let DecodedField::Specifier(s) = decoded {
                                    prim.specifier = s;
                                }
                            }
                            "typeName" => {
                                if let DecodedField::Value(v) = decoded {
                                    prim.type_name =
                                        v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
                                }
                            }
                            "active" => {
                                if let DecodedField::Value(v) = decoded {
                                    prim.active = v.as_bool();
                                }
                            }
                            "kind" => {
                                if let DecodedField::Value(v) = decoded {
                                    prim.kind = v.as_str().map(str::to_string);
                                }
                            }
                            "references" => {
                                if let DecodedField::RefListOp(op) = decoded {
                                    prim.references = op;
                                }
                            }
                            "payload" => match decoded {
                                DecodedField::RefListOp(op) => prim.payloads = op,
                                DecodedField::Payload(r) => {
                                    prim.payloads = ListOp::from_explicit(vec![r]);
                                }
                                _ => {}
                            },
                            "inheritPaths" => {
                                if let DecodedField::PathListOp(op) = decoded {
                                    prim.inherits = op;
                                }
                            }
                            "specializes" => {
                                if let DecodedField::PathListOp(op) = decoded {
                                    prim.specializes = op;
                                }
                            }
                            "variantSelection" => {
                                if let DecodedField::VariantSelections(map) = decoded {
                                    prim.variant_selections.extend(map);
                                }
                            }
                            "primChildren" => {
                                if let DecodedField::Value(v) = decoded {
                                    if let Some(list) = v.to_string_vec() {
                                        child_orders.insert(path.to_string(), list);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }

        // Second pass: attributes and relationships.
        for spec in specs {
            if spec.spec_type != SPEC_ATTRIBUTE && spec.spec_type != SPEC_RELATIONSHIP {
                continue;
            }
            let Some(path) = self.path(spec.path_index) else {
                continue;
            };
            if path.contains('{') {
                continue;
            }
            let Some((prim_path, prop_name)) = path.split_once('.') else {
                continue;
            };
            let Some(prim) = layer.ensure_prim_mut(prim_path) else {
                continue;
            };
            let fields = self.iter_fieldset(spec.fieldset_index);
            if spec.spec_type == SPEC_ATTRIBUTE {
                let mut attr = AttrSpec {
                    name: prop_name.to_string(),
                    source_dir: self.source_dir.clone(),
                    ..AttrSpec::default()
                };
                for f in fields {
                    let Some(key) = self.token(f.token_index) else {
                        continue;
                    };
                    let decoded = self.decode_rep(f.rep, 0)?;
                    match key {
                        "typeName" => {
                            if let DecodedField::Value(v) = decoded {
                                if let Some(s) = v.as_str() {
                                    attr.type_name = s.to_string();
                                }
                            }
                        }
                        "default" => {
                            if let DecodedField::Value(v) = decoded {
                                if matches!(v, Value::Block) {
                                    attr.value_blocked = true;
                                } else {
                                    attr.default_value = Some(v);
                                }
                            }
                        }
                        "timeSamples" => {
                            if let DecodedField::TimeSamples(mut samples) = decoded {
                                samples.sort_by(|a, b| a.0.total_cmp(&b.0));
                                attr.time_samples = samples;
                            }
                        }
                        "connectionPaths" => {
                            if let DecodedField::PathListOp(op) = decoded {
                                attr.connections = op;
                            }
                        }
                        "variability" => {
                            if let DecodedField::Variability(uniform) = decoded {
                                attr.uniform = uniform;
                            }
                        }
                        "custom" => {
                            if let DecodedField::Value(v) = decoded {
                                attr.custom = v.as_bool().unwrap_or(false);
                            }
                        }
                        "interpolation" => {
                            if let DecodedField::Value(v) = decoded {
                                attr.interpolation = v.as_str().and_then(Interpolation::parse);
                            }
                        }
                        "elementSize" => {
                            if let DecodedField::Value(v) = decoded {
                                if let Some(n) = v.as_i64() {
                                    if n > 0 {
                                        attr.element_size = Some(n as usize);
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                prim.properties.insert(
                    prop_name.to_string(),
                    PropertySpec::Attribute(Box::new(attr)),
                );
            } else if spec.spec_type == SPEC_RELATIONSHIP {
                let mut rel = RelSpec {
                    name: prop_name.to_string(),
                    ..RelSpec::default()
                };
                for f in fields {
                    let Some(key) = self.token(f.token_index) else {
                        continue;
                    };
                    let decoded = self.decode_rep(f.rep, 0)?;
                    match key {
                        "targetPaths" => {
                            if let DecodedField::PathListOp(op) = decoded {
                                rel.targets = op;
                            }
                        }
                        "custom" => {
                            if let DecodedField::Value(v) = decoded {
                                rel.custom = v.as_bool().unwrap_or(false);
                            }
                        }
                        _ => {}
                    }
                }
                prim.properties
                    .insert(prop_name.to_string(), PropertySpec::Relationship(rel));
            }
        }

        // Reorder prim children to match authored `primChildren` order where available.
        if let Some(root_order) = child_orders.get("/") {
            reorder_prims(&mut layer.root_prims, root_order);
        }
        for root in &mut layer.root_prims {
            let p = format!("/{}", root.name);
            apply_child_orders(root, &p, &child_orders);
        }

        Ok(layer)
    }

    fn decode_rep(&self, rep: u64, depth: usize) -> Result<DecodedField, UsdError> {
        if depth > 8 {
            return Err(UsdError::Corrupt(
                "USDC ValueRep nesting depth exceeded".into(),
            ));
        }
        let is_array = (rep & IS_ARRAY_BIT) != 0;
        let is_inlined = (rep & IS_INLINED_BIT) != 0;
        let is_compressed = (rep & IS_COMPRESSED_BIT) != 0;
        let type_id = ((rep >> 48) & 0xFF) as u8;
        let payload = rep & PAYLOAD_MASK;

        if is_array {
            return self
                .decode_array(type_id, payload, is_compressed)
                .map(DecodedField::Value);
        }

        match type_id {
            0 => Ok(DecodedField::Unsupported),
            TY_BOOL => {
                let b = if is_inlined {
                    (payload & 1) != 0
                } else {
                    self.cursor_at(payload)?.read_u8()? != 0
                };
                Ok(DecodedField::Value(Value::Bool(b)))
            }
            TY_UCHAR => {
                let v = if is_inlined {
                    (payload & 0xFF) as i64
                } else {
                    self.cursor_at(payload)?.read_u8()? as i64
                };
                Ok(DecodedField::Value(Value::Int(v)))
            }
            TY_INT => {
                let v = if is_inlined {
                    (payload as u32 as i32) as i64
                } else {
                    self.cursor_at(payload)?.read_i32()? as i64
                };
                Ok(DecodedField::Value(Value::Int(v)))
            }
            TY_UINT => {
                let v = if is_inlined {
                    (payload as u32) as i64
                } else {
                    self.cursor_at(payload)?.read_u32()? as i64
                };
                Ok(DecodedField::Value(Value::Int(v)))
            }
            TY_INT64 => {
                let v = if is_inlined {
                    (payload as u32 as i32) as i64
                } else {
                    self.cursor_at(payload)?.read_i64()?
                };
                Ok(DecodedField::Value(Value::Int(v)))
            }
            TY_UINT64 => {
                let v = if is_inlined {
                    (payload as u32) as i64
                } else {
                    self.cursor_at(payload)?.read_u64()? as i64
                };
                Ok(DecodedField::Value(Value::Int(v)))
            }
            TY_HALF => {
                let bits = if is_inlined {
                    payload as u16
                } else {
                    self.cursor_at(payload)?.read_u16()?
                };
                Ok(DecodedField::Value(Value::Float(f16_to_f32(bits) as f64)))
            }
            TY_FLOAT => {
                let v = if is_inlined {
                    f32::from_bits(payload as u32) as f64
                } else {
                    self.cursor_at(payload)?.read_f32()? as f64
                };
                Ok(DecodedField::Value(Value::Float(v)))
            }
            TY_DOUBLE => {
                let v = if is_inlined {
                    f32::from_bits(payload as u32) as f64
                } else {
                    self.cursor_at(payload)?.read_f64()?
                };
                Ok(DecodedField::Value(Value::Float(v)))
            }
            TY_STRING => {
                let idx = if is_inlined {
                    payload as u32
                } else {
                    self.cursor_at(payload)?.read_u32()?
                };
                let s = self.string(idx).unwrap_or_default().to_string();
                Ok(DecodedField::Value(Value::String(s)))
            }
            TY_TOKEN => {
                let idx = if is_inlined {
                    payload as u32
                } else {
                    self.cursor_at(payload)?.read_u32()?
                };
                let s = self.token(idx).unwrap_or_default().to_string();
                Ok(DecodedField::Value(Value::String(s)))
            }
            TY_ASSET => {
                let idx = if is_inlined {
                    payload as u32
                } else {
                    self.cursor_at(payload)?.read_u32()?
                };
                let s = self.token(idx).unwrap_or_default().to_string();
                Ok(DecodedField::Value(Value::AssetPath(s)))
            }
            TY_MATRIX4D => {
                let m = if is_inlined {
                    let mut m = [[0.0f64; 4]; 4];
                    for (k, row) in m.iter_mut().enumerate() {
                        row[k] = ((payload >> (k * 8)) & 0xFF) as u8 as i8 as f64;
                    }
                    m
                } else {
                    let mut c = self.cursor_at(payload)?;
                    let mut m = [[0.0f64; 4]; 4];
                    for row in &mut m {
                        for cell in row.iter_mut() {
                            *cell = c.read_f64()?;
                        }
                    }
                    m
                };
                Ok(DecodedField::Value(Value::Matrix4(m)))
            }
            TY_QUATD => {
                let mut c = self.cursor_at(payload)?;
                Ok(DecodedField::Value(Value::Quat([
                    c.read_f64()?,
                    c.read_f64()?,
                    c.read_f64()?,
                    c.read_f64()?,
                ])))
            }
            TY_QUATF => {
                let mut c = self.cursor_at(payload)?;
                Ok(DecodedField::Value(Value::Quat([
                    c.read_f32()? as f64,
                    c.read_f32()? as f64,
                    c.read_f32()? as f64,
                    c.read_f32()? as f64,
                ])))
            }
            TY_QUATH => {
                let mut c = self.cursor_at(payload)?;
                Ok(DecodedField::Value(Value::Quat([
                    f16_to_f32(c.read_u16()?) as f64,
                    f16_to_f32(c.read_u16()?) as f64,
                    f16_to_f32(c.read_u16()?) as f64,
                    f16_to_f32(c.read_u16()?) as f64,
                ])))
            }
            TY_VEC2D | TY_VEC2F | TY_VEC2H | TY_VEC2I => {
                let v = if is_inlined {
                    [
                        (payload & 0xFF) as u8 as i8 as f64,
                        ((payload >> 8) & 0xFF) as u8 as i8 as f64,
                    ]
                } else {
                    let mut c = self.cursor_at(payload)?;
                    match type_id {
                        TY_VEC2D => [c.read_f64()?, c.read_f64()?],
                        TY_VEC2F => [c.read_f32()? as f64, c.read_f32()? as f64],
                        TY_VEC2H => [
                            f16_to_f32(c.read_u16()?) as f64,
                            f16_to_f32(c.read_u16()?) as f64,
                        ],
                        _ => [c.read_i32()? as f64, c.read_i32()? as f64],
                    }
                };
                Ok(DecodedField::Value(Value::Vec2(v)))
            }
            TY_VEC3D | TY_VEC3F | TY_VEC3H | TY_VEC3I => {
                let v = if is_inlined {
                    [
                        (payload & 0xFF) as u8 as i8 as f64,
                        ((payload >> 8) & 0xFF) as u8 as i8 as f64,
                        ((payload >> 16) & 0xFF) as u8 as i8 as f64,
                    ]
                } else {
                    let mut c = self.cursor_at(payload)?;
                    match type_id {
                        TY_VEC3D => [c.read_f64()?, c.read_f64()?, c.read_f64()?],
                        TY_VEC3F => [
                            c.read_f32()? as f64,
                            c.read_f32()? as f64,
                            c.read_f32()? as f64,
                        ],
                        TY_VEC3H => [
                            f16_to_f32(c.read_u16()?) as f64,
                            f16_to_f32(c.read_u16()?) as f64,
                            f16_to_f32(c.read_u16()?) as f64,
                        ],
                        _ => [
                            c.read_i32()? as f64,
                            c.read_i32()? as f64,
                            c.read_i32()? as f64,
                        ],
                    }
                };
                Ok(DecodedField::Value(Value::Vec3(v)))
            }
            TY_VEC4D | TY_VEC4F | TY_VEC4H | TY_VEC4I => {
                let v = if is_inlined {
                    [
                        (payload & 0xFF) as u8 as i8 as f64,
                        ((payload >> 8) & 0xFF) as u8 as i8 as f64,
                        ((payload >> 16) & 0xFF) as u8 as i8 as f64,
                        ((payload >> 24) & 0xFF) as u8 as i8 as f64,
                    ]
                } else {
                    let mut c = self.cursor_at(payload)?;
                    match type_id {
                        TY_VEC4D => [c.read_f64()?, c.read_f64()?, c.read_f64()?, c.read_f64()?],
                        TY_VEC4F => [
                            c.read_f32()? as f64,
                            c.read_f32()? as f64,
                            c.read_f32()? as f64,
                            c.read_f32()? as f64,
                        ],
                        TY_VEC4H => [
                            f16_to_f32(c.read_u16()?) as f64,
                            f16_to_f32(c.read_u16()?) as f64,
                            f16_to_f32(c.read_u16()?) as f64,
                            f16_to_f32(c.read_u16()?) as f64,
                        ],
                        _ => [
                            c.read_i32()? as f64,
                            c.read_i32()? as f64,
                            c.read_i32()? as f64,
                            c.read_i32()? as f64,
                        ],
                    }
                };
                Ok(DecodedField::Value(Value::Vec4(v)))
            }
            TY_DICTIONARY => {
                let mut c = self.cursor_at(payload)?;
                let dict = self.read_dictionary(&mut c, depth + 1)?;
                Ok(DecodedField::Value(Value::Dict(dict)))
            }
            TY_TOKEN_LIST_OP => {
                let mut c = self.cursor_at(payload)?;
                let op = self.read_list_op(&mut c, |this, cur| {
                    let idx = cur.read_u32()?;
                    Ok(this.token(idx).unwrap_or_default().to_string())
                })?;
                Ok(DecodedField::Value(Value::StringArray(op.resolve())))
            }
            TY_STRING_LIST_OP => {
                let mut c = self.cursor_at(payload)?;
                let op = self.read_list_op(&mut c, |this, cur| {
                    let idx = cur.read_u32()?;
                    Ok(this.string(idx).unwrap_or_default().to_string())
                })?;
                Ok(DecodedField::Value(Value::StringArray(op.resolve())))
            }
            TY_PATH_LIST_OP => {
                let mut c = self.cursor_at(payload)?;
                let op = self.read_list_op(&mut c, |this, cur| {
                    let idx = cur.read_u32()?;
                    Ok(this.path(idx).unwrap_or_default().to_string())
                })?;
                Ok(DecodedField::PathListOp(op))
            }
            TY_REFERENCE_LIST_OP => {
                let mut c = self.cursor_at(payload)?;
                let op = self.read_list_op(&mut c, |this, cur| {
                    let asset_idx = cur.read_u32()?;
                    let path_idx = cur.read_u32()?;
                    let _offset = cur.read_f64()?;
                    let _scale = cur.read_f64()?;
                    let _custom = this.read_dictionary(cur, depth + 1)?;
                    let asset_path = this.string(asset_idx).unwrap_or_default().to_string();
                    let prim_path = this
                        .path(path_idx)
                        .filter(|p| !p.is_empty())
                        .map(str::to_string);
                    Ok(AssetRef {
                        asset_path,
                        prim_path,
                        source_dir: this.source_dir.clone(),
                    })
                })?;
                Ok(DecodedField::RefListOp(op))
            }
            TY_PAYLOAD_LIST_OP => {
                let mut c = self.cursor_at(payload)?;
                let op = self.read_list_op(&mut c, |this, cur| {
                    let asset_idx = cur.read_u32()?;
                    let path_idx = cur.read_u32()?;
                    let _offset = cur.read_f64()?;
                    let _scale = cur.read_f64()?;
                    let asset_path = this.string(asset_idx).unwrap_or_default().to_string();
                    let prim_path = this
                        .path(path_idx)
                        .filter(|p| !p.is_empty())
                        .map(str::to_string);
                    Ok(AssetRef {
                        asset_path,
                        prim_path,
                        source_dir: this.source_dir.clone(),
                    })
                })?;
                Ok(DecodedField::RefListOp(op))
            }
            TY_PAYLOAD => {
                let mut c = self.cursor_at(payload)?;
                let asset_idx = c.read_u32()?;
                let path_idx = c.read_u32()?;
                if self.version >= (0, 8, 0) {
                    let _offset = c.read_f64()?;
                    let _scale = c.read_f64()?;
                }
                let asset_path = self.string(asset_idx).unwrap_or_default().to_string();
                let prim_path = self
                    .path(path_idx)
                    .filter(|p| !p.is_empty())
                    .map(str::to_string);
                Ok(DecodedField::Payload(AssetRef {
                    asset_path,
                    prim_path,
                    source_dir: self.source_dir.clone(),
                }))
            }
            TY_PATH_VECTOR => {
                let mut c = self.cursor_at(payload)?;
                let n = checked_count(c.read_u64()?)?;
                let mut out = Vec::with_capacity(n);
                for _ in 0..n {
                    let idx = c.read_u32()?;
                    out.push(self.path(idx).unwrap_or_default().to_string());
                }
                Ok(DecodedField::Value(Value::StringArray(out)))
            }
            TY_TOKEN_VECTOR => {
                let mut c = self.cursor_at(payload)?;
                let n = checked_count(c.read_u64()?)?;
                let mut out = Vec::with_capacity(n);
                for _ in 0..n {
                    let idx = c.read_u32()?;
                    out.push(self.token(idx).unwrap_or_default().to_string());
                }
                Ok(DecodedField::Value(Value::StringArray(out)))
            }
            TY_STRING_VECTOR => {
                let mut c = self.cursor_at(payload)?;
                let n = checked_count(c.read_u64()?)?;
                let mut out = Vec::with_capacity(n);
                for _ in 0..n {
                    let idx = c.read_u32()?;
                    out.push(self.string(idx).unwrap_or_default().to_string());
                }
                Ok(DecodedField::Value(Value::StringArray(out)))
            }
            TY_DOUBLE_VECTOR => {
                let mut c = self.cursor_at(payload)?;
                let n = checked_count(c.read_u64()?)?;
                let mut out = Vec::with_capacity(n);
                for _ in 0..n {
                    out.push(c.read_f64()?);
                }
                Ok(DecodedField::Value(Value::DoubleArray(out)))
            }
            TY_SPECIFIER => {
                let code = if is_inlined {
                    payload as u32
                } else {
                    self.cursor_at(payload)?.read_u32()?
                };
                let spec = match code {
                    0 => Specifier::Def,
                    1 => Specifier::Over,
                    2 => Specifier::Class,
                    _ => Specifier::Def,
                };
                Ok(DecodedField::Specifier(spec))
            }
            TY_VARIABILITY => {
                let code = if is_inlined {
                    payload as u32
                } else {
                    self.cursor_at(payload)?.read_u32()?
                };
                Ok(DecodedField::Variability(code == 1))
            }
            TY_VARIANT_SELECTION_MAP => {
                let mut c = self.cursor_at(payload)?;
                let n = checked_count(c.read_u64()?)?;
                let mut map = BTreeMap::new();
                for _ in 0..n {
                    let k = self.string(c.read_u32()?).unwrap_or_default().to_string();
                    let v = self.string(c.read_u32()?).unwrap_or_default().to_string();
                    map.insert(k, v);
                }
                Ok(DecodedField::VariantSelections(map))
            }
            TY_TIME_SAMPLES => {
                let mut c = self.cursor_at(payload)?;
                let times_pos = c.pos;
                let times_rel = c.read_i64()?;
                let times_abs = checked_rel_offset(times_pos, times_rel, self.bytes.len())?;
                let times_rep = Cursor::new(self.bytes, times_abs).read_u64()?;
                let times = match self.decode_rep(times_rep, depth + 1)? {
                    DecodedField::Value(Value::DoubleArray(v)) => v,
                    DecodedField::Value(Value::FloatArray(v)) => {
                        v.into_iter().map(f64::from).collect()
                    }
                    _ => Vec::new(),
                };
                let vals_pos = c.pos;
                let vals_rel = c.read_i64()?;
                let vals_abs = checked_rel_offset(vals_pos, vals_rel, self.bytes.len())?;
                let mut vc = Cursor::new(self.bytes, vals_abs);
                let num_vals = checked_count(vc.read_u64()?)?;
                let count = times.len().min(num_vals);
                let mut samples = Vec::with_capacity(count);
                for &t in times.iter().take(count) {
                    let vrep = vc.read_u64()?;
                    if let DecodedField::Value(val) = self.decode_rep(vrep, depth + 1)? {
                        if !matches!(val, Value::Block) {
                            samples.push((t, val));
                        }
                    }
                }
                Ok(DecodedField::TimeSamples(samples))
            }
            TY_VALUE_BLOCK => Ok(DecodedField::Value(Value::Block)),
            TY_MATRIX2D
            | TY_MATRIX3D
            | TY_INT_LIST_OP
            | TY_INT64_LIST_OP
            | TY_UINT_LIST_OP
            | TY_UINT64_LIST_OP
            | TY_PERMISSION
            | TY_LAYER_OFFSET_VECTOR => Ok(DecodedField::Unsupported),
            _ => Ok(DecodedField::Unsupported),
        }
    }

    fn decode_array(
        &self,
        type_id: u8,
        payload: u64,
        is_compressed: bool,
    ) -> Result<Value, UsdError> {
        if payload == 0 {
            return Ok(empty_array_for_type(type_id));
        }
        let mut c = self.cursor_at(payload)?;
        let count = if self.version >= (0, 7, 0) {
            checked_count(c.read_u64()?)?
        } else {
            checked_count(c.read_u32()? as u64)?
        };
        if count == 0 {
            return Ok(empty_array_for_type(type_id));
        }

        if is_compressed {
            return self.decode_compressed_array(&mut c, type_id, count);
        }

        match type_id {
            TY_BOOL => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push(c.read_u8()? != 0);
                }
                Ok(Value::BoolArray(out))
            }
            TY_UCHAR => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push(c.read_u8()? as i32);
                }
                Ok(Value::IntArray(out))
            }
            TY_INT => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push(c.read_i32()?);
                }
                Ok(Value::IntArray(out))
            }
            TY_UINT => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push(c.read_u32()? as i32);
                }
                Ok(Value::IntArray(out))
            }
            TY_INT64 => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push(c.read_i64()?);
                }
                Ok(Value::Int64Array(out))
            }
            TY_UINT64 => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push(c.read_u64()? as i64);
                }
                Ok(Value::Int64Array(out))
            }
            TY_HALF => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push(f16_to_f32(c.read_u16()?));
                }
                Ok(Value::FloatArray(out))
            }
            TY_FLOAT => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push(c.read_f32()?);
                }
                Ok(Value::FloatArray(out))
            }
            TY_DOUBLE => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push(c.read_f64()?);
                }
                Ok(Value::DoubleArray(out))
            }
            TY_STRING => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    let idx = c.read_u32()?;
                    out.push(self.string(idx).unwrap_or_default().to_string());
                }
                Ok(Value::StringArray(out))
            }
            TY_TOKEN => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    let idx = c.read_u32()?;
                    out.push(self.token(idx).unwrap_or_default().to_string());
                }
                Ok(Value::StringArray(out))
            }
            TY_ASSET => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    let idx = c.read_u32()?;
                    out.push(self.token(idx).unwrap_or_default().to_string());
                }
                Ok(Value::AssetPathArray(out))
            }
            TY_VEC2D => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push([c.read_f64()? as f32, c.read_f64()? as f32]);
                }
                Ok(Value::Vec2Array(out))
            }
            TY_VEC2F => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push([c.read_f32()?, c.read_f32()?]);
                }
                Ok(Value::Vec2Array(out))
            }
            TY_VEC2H => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push([f16_to_f32(c.read_u16()?), f16_to_f32(c.read_u16()?)]);
                }
                Ok(Value::Vec2Array(out))
            }
            TY_VEC2I => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push([c.read_i32()? as f32, c.read_i32()? as f32]);
                }
                Ok(Value::Vec2Array(out))
            }
            TY_VEC3D => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push([
                        c.read_f64()? as f32,
                        c.read_f64()? as f32,
                        c.read_f64()? as f32,
                    ]);
                }
                Ok(Value::Vec3Array(out))
            }
            TY_VEC3F => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push([c.read_f32()?, c.read_f32()?, c.read_f32()?]);
                }
                Ok(Value::Vec3Array(out))
            }
            TY_VEC3H => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push([
                        f16_to_f32(c.read_u16()?),
                        f16_to_f32(c.read_u16()?),
                        f16_to_f32(c.read_u16()?),
                    ]);
                }
                Ok(Value::Vec3Array(out))
            }
            TY_VEC3I => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push([
                        c.read_i32()? as f32,
                        c.read_i32()? as f32,
                        c.read_i32()? as f32,
                    ]);
                }
                Ok(Value::Vec3Array(out))
            }
            TY_VEC4D => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push([
                        c.read_f64()? as f32,
                        c.read_f64()? as f32,
                        c.read_f64()? as f32,
                        c.read_f64()? as f32,
                    ]);
                }
                Ok(Value::Vec4Array(out))
            }
            TY_VEC4F => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push([c.read_f32()?, c.read_f32()?, c.read_f32()?, c.read_f32()?]);
                }
                Ok(Value::Vec4Array(out))
            }
            TY_VEC4H => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push([
                        f16_to_f32(c.read_u16()?),
                        f16_to_f32(c.read_u16()?),
                        f16_to_f32(c.read_u16()?),
                        f16_to_f32(c.read_u16()?),
                    ]);
                }
                Ok(Value::Vec4Array(out))
            }
            TY_QUATD => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push([
                        c.read_f64()? as f32,
                        c.read_f64()? as f32,
                        c.read_f64()? as f32,
                        c.read_f64()? as f32,
                    ]);
                }
                Ok(Value::QuatArray(out))
            }
            TY_QUATF => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push([c.read_f32()?, c.read_f32()?, c.read_f32()?, c.read_f32()?]);
                }
                Ok(Value::QuatArray(out))
            }
            TY_QUATH => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push([
                        f16_to_f32(c.read_u16()?),
                        f16_to_f32(c.read_u16()?),
                        f16_to_f32(c.read_u16()?),
                        f16_to_f32(c.read_u16()?),
                    ]);
                }
                Ok(Value::QuatArray(out))
            }
            TY_MATRIX4D => {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    let mut m = [[0.0f64; 4]; 4];
                    for row in &mut m {
                        for cell in row.iter_mut() {
                            *cell = c.read_f64()?;
                        }
                    }
                    out.push(m);
                }
                Ok(Value::Matrix4Array(out))
            }
            _ => Ok(Value::Block),
        }
    }

    fn decode_compressed_array(
        &self,
        c: &mut Cursor<'_>,
        type_id: u8,
        count: usize,
    ) -> Result<Value, UsdError> {
        match type_id {
            TY_INT => Ok(Value::IntArray(read_compressed_i32s(c, count)?)),
            TY_UINT => {
                let vals = read_compressed_u32s(c, count)?;
                Ok(Value::IntArray(
                    vals.into_iter().map(|v| v as i32).collect(),
                ))
            }
            TY_INT64 => Ok(Value::Int64Array(read_compressed_i64s(c, count)?)),
            TY_UINT64 => {
                let vals = read_compressed_u64s(c, count)?;
                Ok(Value::Int64Array(
                    vals.into_iter().map(|v| v as i64).collect(),
                ))
            }
            TY_HALF => {
                let mode = c.read_u8()?;
                match mode {
                    b'i' => {
                        let ints = read_compressed_i32s(c, count)?;
                        Ok(Value::FloatArray(
                            ints.into_iter().map(|v| v as f32).collect(),
                        ))
                    }
                    b't' => {
                        let lut_len = checked_count(c.read_u32()? as u64)?;
                        let mut lut = Vec::with_capacity(lut_len);
                        for _ in 0..lut_len {
                            lut.push(f16_to_f32(c.read_u16()?));
                        }
                        let indices = read_compressed_u32s(c, count)?;
                        let mut out = Vec::with_capacity(count);
                        for idx in indices {
                            let v = *lut.get(idx as usize).ok_or_else(|| {
                                UsdError::Corrupt("USDC half LUT index out of bounds".into())
                            })?;
                            out.push(v);
                        }
                        Ok(Value::FloatArray(out))
                    }
                    other => Err(UsdError::Unsupported(format!(
                        "unsupported compressed half array mode {other:#x}"
                    ))),
                }
            }
            TY_FLOAT => {
                let mode = c.read_u8()?;
                match mode {
                    b'i' => {
                        let ints = read_compressed_i32s(c, count)?;
                        Ok(Value::FloatArray(
                            ints.into_iter().map(|v| v as f32).collect(),
                        ))
                    }
                    b't' => {
                        let lut_len = checked_count(c.read_u32()? as u64)?;
                        let mut lut = Vec::with_capacity(lut_len);
                        for _ in 0..lut_len {
                            lut.push(c.read_f32()?);
                        }
                        let indices = read_compressed_u32s(c, count)?;
                        let mut out = Vec::with_capacity(count);
                        for idx in indices {
                            let v = *lut.get(idx as usize).ok_or_else(|| {
                                UsdError::Corrupt("USDC float LUT index out of bounds".into())
                            })?;
                            out.push(v);
                        }
                        Ok(Value::FloatArray(out))
                    }
                    other => Err(UsdError::Unsupported(format!(
                        "unsupported compressed float array mode {other:#x}"
                    ))),
                }
            }
            TY_DOUBLE => {
                let mode = c.read_u8()?;
                match mode {
                    b'i' => {
                        let ints = read_compressed_i32s(c, count)?;
                        Ok(Value::DoubleArray(
                            ints.into_iter().map(|v| v as f64).collect(),
                        ))
                    }
                    b't' => {
                        let lut_len = checked_count(c.read_u32()? as u64)?;
                        let mut lut = Vec::with_capacity(lut_len);
                        for _ in 0..lut_len {
                            lut.push(c.read_f64()?);
                        }
                        let indices = read_compressed_u32s(c, count)?;
                        let mut out = Vec::with_capacity(count);
                        for idx in indices {
                            let v = *lut.get(idx as usize).ok_or_else(|| {
                                UsdError::Corrupt("USDC double LUT index out of bounds".into())
                            })?;
                            out.push(v);
                        }
                        Ok(Value::DoubleArray(out))
                    }
                    other => Err(UsdError::Unsupported(format!(
                        "unsupported compressed double array mode {other:#x}"
                    ))),
                }
            }
            other => Err(UsdError::Unsupported(format!(
                "unsupported compressed USDC array type id {other}"
            ))),
        }
    }

    fn read_dictionary(
        &self,
        c: &mut Cursor<'_>,
        depth: usize,
    ) -> Result<BTreeMap<String, Value>, UsdError> {
        let count = checked_count(c.read_u64()?)?;
        let mut dict = BTreeMap::new();
        for _ in 0..count {
            let key_idx = c.read_u32()?;
            let key = self.string(key_idx).unwrap_or_default().to_string();
            // Relative offset to ValueRep (`ValueRep` sits at `pos + rel_offset`).
            let pos = c.pos;
            let rel = c.read_i64()?;
            let abs = checked_rel_offset(pos, rel, self.bytes.len())?;
            let val_rep = Cursor::new(self.bytes, abs).read_u64()?;
            if let DecodedField::Value(val) = self.decode_rep(val_rep, depth + 1)? {
                dict.insert(key, val);
            }
        }
        Ok(dict)
    }

    fn read_list_op<T, F>(
        &self,
        c: &mut Cursor<'_>,
        mut read_item: F,
    ) -> Result<ListOp<T>, UsdError>
    where
        F: FnMut(&Self, &mut Cursor<'_>) -> Result<T, UsdError>,
    {
        let h = c.read_u8()?;
        let is_explicit = (h & (1 << 0)) != 0;
        let has_explicit = (h & (1 << 1)) != 0;
        let has_added = (h & (1 << 2)) != 0;
        let has_deleted = (h & (1 << 3)) != 0;
        let has_ordered = (h & (1 << 4)) != 0;
        let has_prepended = (h & (1 << 5)) != 0;
        let has_appended = (h & (1 << 6)) != 0;

        let mut op = ListOp::default();
        let mut read_vec = |cur: &mut Cursor<'_>| -> Result<Vec<T>, UsdError> {
            let n = checked_count(cur.read_u64()?)?;
            let mut out = Vec::with_capacity(n);
            for _ in 0..n {
                out.push(read_item(self, cur)?);
            }
            Ok(out)
        };

        if has_explicit {
            op.explicit = Some(read_vec(c)?);
        } else if is_explicit {
            op.explicit = Some(Vec::new());
        }
        if has_added {
            op.added = read_vec(c)?;
        }
        if has_prepended {
            op.prepended = read_vec(c)?;
        }
        if has_appended {
            op.appended = read_vec(c)?;
        }
        if has_deleted {
            op.deleted = read_vec(c)?;
        }
        if has_ordered {
            op.ordered = read_vec(c)?;
        }
        Ok(op)
    }

    fn cursor_at(&self, offset: u64) -> Result<Cursor<'a>, UsdError> {
        let pos = usize::try_from(offset)
            .map_err(|_| UsdError::Corrupt("USDC offset overflows usize".into()))?;
        if pos > self.bytes.len() {
            return Err(UsdError::Truncated(format!(
                "USDC offset {pos} past EOF ({})",
                self.bytes.len()
            )));
        }
        Ok(Cursor::new(self.bytes, pos))
    }
}

fn empty_array_for_type(type_id: u8) -> Value {
    match type_id {
        TY_BOOL => Value::BoolArray(Vec::new()),
        TY_UCHAR | TY_INT | TY_UINT => Value::IntArray(Vec::new()),
        TY_INT64 | TY_UINT64 => Value::Int64Array(Vec::new()),
        TY_HALF | TY_FLOAT => Value::FloatArray(Vec::new()),
        TY_DOUBLE => Value::DoubleArray(Vec::new()),
        TY_STRING | TY_TOKEN => Value::StringArray(Vec::new()),
        TY_ASSET => Value::AssetPathArray(Vec::new()),
        TY_VEC2D | TY_VEC2F | TY_VEC2H | TY_VEC2I => Value::Vec2Array(Vec::new()),
        TY_VEC3D | TY_VEC3F | TY_VEC3H | TY_VEC3I => Value::Vec3Array(Vec::new()),
        TY_VEC4D | TY_VEC4F | TY_VEC4H | TY_VEC4I => Value::Vec4Array(Vec::new()),
        TY_QUATD | TY_QUATF | TY_QUATH => Value::QuatArray(Vec::new()),
        TY_MATRIX4D => Value::Matrix4Array(Vec::new()),
        _ => Value::Block,
    }
}

fn reorder_prims(prims: &mut [PrimSpec], order: &[String]) {
    if order.is_empty() || prims.len() <= 1 {
        return;
    }
    let rank = |name: &str| order.iter().position(|o| o == name).unwrap_or(usize::MAX);
    prims.sort_by_key(|p| rank(&p.name));
}

fn apply_child_orders(prim: &mut PrimSpec, path: &str, orders: &HashMap<String, Vec<String>>) {
    if let Some(order) = orders.get(path) {
        reorder_prims(&mut prim.children, order);
    }
    for child in &mut prim.children {
        let child_path = format!("{path}/{}", child.name);
        apply_child_orders(child, &child_path, orders);
    }
}

// ---------------------------------------------------------------------------
// Section readers
// ---------------------------------------------------------------------------

fn read_tokens(
    bytes: &[u8],
    sections: &HashMap<String, (usize, usize)>,
    compressed: bool,
) -> Result<Vec<String>, UsdError> {
    let Some(&(start, size)) = sections.get("TOKENS") else {
        return Ok(Vec::new());
    };
    let mut c = Cursor::new(&bytes[start..start + size], 0);
    let num_tokens = checked_count(c.read_u64()?)?;
    let uncompressed_size = checked_bytes(c.read_u64()?)?;
    let raw = if compressed {
        let compressed_size = checked_bytes(c.read_u64()?)?;
        let comp = c.read_bytes(compressed_size)?;
        tf_lz4_decompress(comp, uncompressed_size)?
    } else {
        c.read_bytes(uncompressed_size)?.to_vec()
    };

    let mut tokens = Vec::with_capacity(num_tokens);
    let mut off = 0usize;
    for _ in 0..num_tokens {
        let end = raw[off..]
            .iter()
            .position(|&b| b == 0)
            .map(|p| off + p)
            .unwrap_or(raw.len());
        tokens.push(String::from_utf8_lossy(&raw[off..end]).into_owned());
        off = (end + 1).min(raw.len());
    }
    Ok(tokens)
}

fn read_strings(
    bytes: &[u8],
    sections: &HashMap<String, (usize, usize)>,
    tokens: &[String],
) -> Result<Vec<String>, UsdError> {
    let Some(&(start, size)) = sections.get("STRINGS") else {
        return Ok(Vec::new());
    };
    let mut c = Cursor::new(&bytes[start..start + size], 0);
    let num_strings = checked_count(c.read_u64()?)?;
    let mut strings = Vec::with_capacity(num_strings);
    for _ in 0..num_strings {
        let tok_idx = c.read_u32()? as usize;
        let s = tokens.get(tok_idx).cloned().unwrap_or_default();
        strings.push(s);
    }
    Ok(strings)
}

fn read_fields(
    bytes: &[u8],
    sections: &HashMap<String, (usize, usize)>,
    compressed: bool,
) -> Result<Vec<Field>, UsdError> {
    let Some(&(start, size)) = sections.get("FIELDS") else {
        return Ok(Vec::new());
    };
    let mut c = Cursor::new(&bytes[start..start + size], 0);
    let num_fields = checked_count(c.read_u64()?)?;
    if num_fields == 0 {
        return Ok(Vec::new());
    }
    if compressed {
        let token_indices = read_compressed_u32s(&mut c, num_fields)?;
        let reps_comp_size = checked_bytes(c.read_u64()?)?;
        let reps_comp = c.read_bytes(reps_comp_size)?;
        let reps_raw = tf_lz4_decompress(reps_comp, num_fields * 8)?;
        if reps_raw.len() < num_fields * 8 {
            return Err(UsdError::Corrupt(
                "USDC FIELDS decompressed reps shorter than num_fields * 8".into(),
            ));
        }
        let mut out = Vec::with_capacity(num_fields);
        for (i, &tok) in token_indices.iter().enumerate() {
            let off = i * 8;
            let rep = u64::from_le_bytes(reps_raw[off..off + 8].try_into().unwrap());
            out.push(Field {
                token_index: tok,
                rep,
            });
        }
        Ok(out)
    } else {
        let mut out = Vec::with_capacity(num_fields);
        for _ in 0..num_fields {
            let token_index = c.read_u32()?;
            let rep = c.read_u64()?;
            out.push(Field { token_index, rep });
        }
        Ok(out)
    }
}

fn read_fieldsets(
    bytes: &[u8],
    sections: &HashMap<String, (usize, usize)>,
    compressed: bool,
) -> Result<Vec<u32>, UsdError> {
    let Some(&(start, size)) = sections.get("FIELDSETS") else {
        return Ok(Vec::new());
    };
    let mut c = Cursor::new(&bytes[start..start + size], 0);
    let num_indices = checked_count(c.read_u64()?)?;
    if num_indices == 0 {
        return Ok(Vec::new());
    }
    if compressed {
        read_compressed_u32s(&mut c, num_indices)
    } else {
        let mut out = Vec::with_capacity(num_indices);
        for _ in 0..num_indices {
            out.push(c.read_u32()?);
        }
        Ok(out)
    }
}

fn read_paths(
    bytes: &[u8],
    sections: &HashMap<String, (usize, usize)>,
    tokens: &[String],
    compressed: bool,
) -> Result<Vec<String>, UsdError> {
    let Some(&(start, size)) = sections.get("PATHS") else {
        return Ok(Vec::new());
    };
    if !compressed {
        return Err(UsdError::Unsupported(
            "uncompressed USDC PATHS (< 0.4.0) not supported".into(),
        ));
    }
    let mut c = Cursor::new(&bytes[start..start + size], 0);
    let num_paths = checked_count(c.read_u64()?)?;
    let num_encoded = checked_count(c.read_u64()?)?;
    if num_paths == 0 || num_encoded == 0 {
        return Ok(vec![String::new(); num_paths]);
    }
    let path_indexes = read_compressed_u32s(&mut c, num_encoded)?;
    let elem_token_indexes = read_compressed_i32s(&mut c, num_encoded)?;
    let jumps = read_compressed_i32s(&mut c, num_encoded)?;

    let mut paths = vec![String::new(); num_paths];
    let mut stack: Vec<(usize, String)> = vec![(0, String::new())];
    let mut visited = 0usize;

    while let Some((idx, parent)) = stack.pop() {
        if idx >= num_encoded {
            return Err(UsdError::Corrupt(format!(
                "USDC PATHS node index {idx} out of bounds ({num_encoded})"
            )));
        }
        visited += 1;
        if visited > num_encoded * 2 {
            return Err(UsdError::Corrupt(
                "cycle detected in USDC PATHS tree".into(),
            ));
        }
        let path_slot = path_indexes[idx] as usize;
        if path_slot >= num_paths {
            return Err(UsdError::Corrupt(format!(
                "USDC PATHS slot {path_slot} out of bounds ({num_paths})"
            )));
        }
        let raw_tok = elem_token_indexes[idx];
        let is_prop = raw_tok < 0;
        let tok_idx = raw_tok.unsigned_abs() as usize;
        let elem = tokens.get(tok_idx).map(String::as_str).unwrap_or("");

        let this_path = if parent.is_empty() && elem.is_empty() {
            "/".to_string()
        } else if is_prop {
            if parent.is_empty() || parent == "/" {
                format!("/.{elem}")
            } else {
                format!("{parent}.{elem}")
            }
        } else if parent.is_empty() || parent == "/" {
            format!("/{elem}")
        } else {
            format!("{parent}/{elem}")
        };
        paths[path_slot] = this_path.clone();

        let jump = jumps[idx];
        let has_child = jump >= 0;
        let has_sibling = jump > 0 || jump == -2;
        if has_sibling {
            let sib_idx = if jump > 0 {
                idx.checked_add(jump as usize)
            } else {
                idx.checked_add(1)
            }
            .ok_or_else(|| UsdError::Corrupt("USDC PATHS sibling jump overflow".into()))?;
            stack.push((sib_idx, parent));
        }
        if has_child {
            let child_idx = idx
                .checked_add(1)
                .ok_or_else(|| UsdError::Corrupt("USDC PATHS child index overflow".into()))?;
            stack.push((child_idx, this_path));
        }
    }

    Ok(paths)
}

fn read_specs(
    bytes: &[u8],
    sections: &HashMap<String, (usize, usize)>,
    compressed: bool,
) -> Result<Vec<Spec>, UsdError> {
    let Some(&(start, size)) = sections.get("SPECS") else {
        return Ok(Vec::new());
    };
    let mut c = Cursor::new(&bytes[start..start + size], 0);
    let num_specs = checked_count(c.read_u64()?)?;
    if num_specs == 0 {
        return Ok(Vec::new());
    }
    if compressed {
        let path_indexes = read_compressed_u32s(&mut c, num_specs)?;
        let fieldset_indexes = read_compressed_u32s(&mut c, num_specs)?;
        let spec_types = read_compressed_u32s(&mut c, num_specs)?;
        Ok((0..num_specs)
            .map(|i| Spec {
                path_index: path_indexes[i],
                fieldset_index: fieldset_indexes[i],
                spec_type: spec_types[i],
            })
            .collect())
    } else {
        let mut out = Vec::with_capacity(num_specs);
        for _ in 0..num_specs {
            let path_index = c.read_u32()?;
            let fieldset_index = c.read_u32()?;
            let spec_type = c.read_u32()?;
            out.push(Spec {
                path_index,
                fieldset_index,
                spec_type,
            });
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// TfFastCompression (LZ4) & Usd_IntegerCompression
// ---------------------------------------------------------------------------

/// Decompress a `TfFastCompression` LZ4 buffer (`nChunks` leading byte).
pub(crate) fn tf_lz4_decompress(src: &[u8], max_uncompressed: usize) -> Result<Vec<u8>, UsdError> {
    if max_uncompressed == 0 {
        return Ok(Vec::new());
    }
    if max_uncompressed > MAX_DECOMPRESSED_BYTES {
        return Err(UsdError::Corrupt(format!(
            "USDC LZ4 uncompressed size {max_uncompressed} exceeds cap {MAX_DECOMPRESSED_BYTES}"
        )));
    }
    if src.is_empty() {
        return Err(UsdError::Truncated("empty USDC LZ4 buffer".into()));
    }
    let n_chunks = src[0];
    let mut out = vec![0u8; max_uncompressed];
    if n_chunks == 0 {
        let written = lz4_flex::block::decompress_into(&src[1..], &mut out)
            .map_err(|e| UsdError::Corrupt(format!("USDC LZ4 decompress failed: {e}")))?;
        out.truncate(written);
        return Ok(out);
    }

    let mut in_pos = 1usize;
    let mut out_pos = 0usize;
    for _ in 0..n_chunks {
        if in_pos + 4 > src.len() {
            return Err(UsdError::Truncated(
                "truncated USDC chunked LZ4 chunk size".into(),
            ));
        }
        let chunk_comp_len = i32::from_le_bytes(src[in_pos..in_pos + 4].try_into().unwrap());
        in_pos += 4;
        if chunk_comp_len < 0 {
            return Err(UsdError::Corrupt("negative USDC LZ4 chunk size".into()));
        }
        let clen = chunk_comp_len as usize;
        let end = in_pos
            .checked_add(clen)
            .ok_or_else(|| UsdError::Corrupt("USDC LZ4 chunk size overflow".into()))?;
        if end > src.len() {
            return Err(UsdError::Truncated("truncated USDC LZ4 chunk data".into()));
        }
        let written = lz4_flex::block::decompress_into(&src[in_pos..end], &mut out[out_pos..])
            .map_err(|e| UsdError::Corrupt(format!("USDC chunked LZ4 decompress failed: {e}")))?;
        in_pos = end;
        out_pos += written;
    }
    out.truncate(out_pos);
    Ok(out)
}

fn read_compressed_i32s(c: &mut Cursor<'_>, count: usize) -> Result<Vec<i32>, UsdError> {
    if count == 0 {
        return Ok(Vec::new());
    }
    let comp_size = checked_bytes(c.read_u64()?)?;
    let comp = c.read_bytes(comp_size)?;
    let code_bytes = (count * 2).div_ceil(8);
    let max_encoded = 4usize
        .checked_add(code_bytes)
        .and_then(|v| v.checked_add(count.checked_mul(4)?))
        .ok_or_else(|| UsdError::Corrupt("USDC int32 encoded buffer size overflow".into()))?;
    let encoded = tf_lz4_decompress(comp, max_encoded)?;
    decode_i32s(&encoded, count)
}

fn read_compressed_u32s(c: &mut Cursor<'_>, count: usize) -> Result<Vec<u32>, UsdError> {
    let signed = read_compressed_i32s(c, count)?;
    Ok(signed.into_iter().map(|v| v as u32).collect())
}

fn read_compressed_i64s(c: &mut Cursor<'_>, count: usize) -> Result<Vec<i64>, UsdError> {
    if count == 0 {
        return Ok(Vec::new());
    }
    let comp_size = checked_bytes(c.read_u64()?)?;
    let comp = c.read_bytes(comp_size)?;
    let code_bytes = (count * 2).div_ceil(8);
    let max_encoded = 8usize
        .checked_add(code_bytes)
        .and_then(|v| v.checked_add(count.checked_mul(8)?))
        .ok_or_else(|| UsdError::Corrupt("USDC int64 encoded buffer size overflow".into()))?;
    let encoded = tf_lz4_decompress(comp, max_encoded)?;
    decode_i64s(&encoded, count)
}

fn read_compressed_u64s(c: &mut Cursor<'_>, count: usize) -> Result<Vec<u64>, UsdError> {
    let signed = read_compressed_i64s(c, count)?;
    Ok(signed.into_iter().map(|v| v as u64).collect())
}

fn decode_i32s(encoded: &[u8], count: usize) -> Result<Vec<i32>, UsdError> {
    let code_bytes = (count * 2).div_ceil(8);
    if encoded.len() < 4 + code_bytes {
        return Err(UsdError::Truncated(
            "truncated USDC int32 compressed payload".into(),
        ));
    }
    let common_value = i32::from_le_bytes(encoded[0..4].try_into().unwrap());
    let codes = &encoded[4..4 + code_bytes];
    let mut vcur = Cursor::new(encoded, 4 + code_bytes);
    let mut out = Vec::with_capacity(count);
    let mut prev: i32 = 0;
    for i in 0..count {
        let code = (codes[i / 4] >> ((i % 4) * 2)) & 0x03;
        let delta = match code {
            0 => common_value,
            1 => vcur.read_u8()? as i8 as i32,
            2 => vcur.read_i16()? as i32,
            3 => vcur.read_i32()?,
            _ => unreachable!(),
        };
        prev = prev.wrapping_add(delta);
        out.push(prev);
    }
    Ok(out)
}

fn decode_i64s(encoded: &[u8], count: usize) -> Result<Vec<i64>, UsdError> {
    let code_bytes = (count * 2).div_ceil(8);
    if encoded.len() < 8 + code_bytes {
        return Err(UsdError::Truncated(
            "truncated USDC int64 compressed payload".into(),
        ));
    }
    let common_value = i64::from_le_bytes(encoded[0..8].try_into().unwrap());
    let codes = &encoded[8..8 + code_bytes];
    let mut vcur = Cursor::new(encoded, 8 + code_bytes);
    let mut out = Vec::with_capacity(count);
    let mut prev: i64 = 0;
    for i in 0..count {
        let code = (codes[i / 4] >> ((i % 4) * 2)) & 0x03;
        let delta = match code {
            0 => common_value,
            1 => vcur.read_i16()? as i64,
            2 => vcur.read_i32()? as i64,
            3 => vcur.read_i64()?,
            _ => unreachable!(),
        };
        prev = prev.wrapping_add(delta);
        out.push(prev);
    }
    Ok(out)
}

/// Convert IEEE-754 binary16 (`GfHalf`) bits to `f32`.
fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits >> 15) as u32) << 31;
    let exp = ((bits >> 10) & 0x1F) as u32;
    let frac = (bits & 0x03FF) as u32;
    if exp == 0 {
        if frac == 0 {
            return f32::from_bits(sign);
        }
        // Subnormal half -> normal f32.
        let mut f = frac;
        let mut e = 127i32 - 14;
        while (f & 0x0400) == 0 {
            f <<= 1;
            e -= 1;
        }
        f &= 0x03FF;
        return f32::from_bits(sign | ((e as u32) << 23) | (f << 13));
    }
    if exp == 31 {
        let f_bits = if frac == 0 {
            0x7F80_0000
        } else {
            0x7FC0_0000 | (frac << 13)
        };
        return f32::from_bits(sign | f_bits);
    }
    let f_exp = (exp + (127 - 15)) << 23;
    f32::from_bits(sign | f_exp | (frac << 13))
}

// ---------------------------------------------------------------------------
// Checked little-endian cursor helpers
// ---------------------------------------------------------------------------

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self { data, pos }
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], UsdError> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| UsdError::Corrupt("USDC cursor overflow".into()))?;
        if end > self.data.len() {
            return Err(UsdError::Truncated(format!(
                "USDC unexpected EOF at {} (need {len}, len {})",
                self.pos,
                self.data.len()
            )));
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, UsdError> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, UsdError> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn read_i16(&mut self) -> Result<i16, UsdError> {
        let b = self.read_bytes(2)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }

    fn read_u32(&mut self) -> Result<u32, UsdError> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_i32(&mut self) -> Result<i32, UsdError> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_u64(&mut self) -> Result<u64, UsdError> {
        let b = self.read_bytes(8)?;
        Ok(u64::from_le_bytes(b.try_into().unwrap()))
    }

    fn read_i64(&mut self) -> Result<i64, UsdError> {
        let b = self.read_bytes(8)?;
        Ok(i64::from_le_bytes(b.try_into().unwrap()))
    }

    fn read_f32(&mut self) -> Result<f32, UsdError> {
        let b = self.read_bytes(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_f64(&mut self) -> Result<f64, UsdError> {
        let b = self.read_bytes(8)?;
        Ok(f64::from_le_bytes(b.try_into().unwrap()))
    }
}

fn read_i64_at(bytes: &[u8], off: usize) -> Result<i64, UsdError> {
    let slice = bytes
        .get(off..off + 8)
        .ok_or_else(|| UsdError::Truncated("truncated USDC header".into()))?;
    Ok(i64::from_le_bytes(slice.try_into().unwrap()))
}

fn checked_count(n: u64) -> Result<usize, UsdError> {
    let u = usize::try_from(n)
        .map_err(|_| UsdError::Corrupt("USDC element count overflows usize".into()))?;
    if u > MAX_ELEMENTS {
        return Err(UsdError::Corrupt(format!(
            "USDC element count {u} exceeds cap {MAX_ELEMENTS}"
        )));
    }
    Ok(u)
}

fn checked_bytes(n: u64) -> Result<usize, UsdError> {
    let u = usize::try_from(n)
        .map_err(|_| UsdError::Corrupt("USDC byte size overflows usize".into()))?;
    if u > MAX_DECOMPRESSED_BYTES {
        return Err(UsdError::Corrupt(format!(
            "USDC byte size {u} exceeds cap {MAX_DECOMPRESSED_BYTES}"
        )));
    }
    Ok(u)
}

fn checked_rel_offset(base: usize, rel: i64, limit: usize) -> Result<usize, UsdError> {
    let sum = (base as i128) + (rel as i128);
    if sum < 0 || sum as usize >= limit {
        return Err(UsdError::Corrupt(format!(
            "USDC relative offset {rel} from {base} out of bounds ({limit})"
        )));
    }
    Ok(sum as usize)
}
